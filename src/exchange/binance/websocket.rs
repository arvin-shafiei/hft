//! binance websocket client for real-time market data
//!
//! handles connection management, automatic reconnection, and message parsing

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio::time::{timeout, Duration};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{debug, error, info, warn};

use super::types::{endpoints, BinanceMessage, BookTicker, DepthUpdate, Trade};

/// Default channel buffer size
const CHANNEL_BUFFER_SIZE: usize = 10000;

/// Reconnection delay
const RECONNECT_DELAY: Duration = Duration::from_secs(5);

/// Ping interval
const PING_INTERVAL: Duration = Duration::from_secs(30);

/// Binance WebSocket client
pub struct BinanceWebSocket {
    /// Symbols being tracked
    symbols: Vec<String>,
    /// Use testnet
    testnet: bool,
    /// Shutdown signal sender
    shutdown_tx: Option<tokio::sync::watch::Sender<bool>>,
}

impl BinanceWebSocket {
    /// Connect to Binance WebSocket and start receiving messages.
    ///
    /// # Arguments
    ///
    /// * `symbols` - Trading pairs to subscribe to (e.g., ["BTCUSDT", "ETHUSDT"])
    /// * `testnet` - Use testnet if true
    ///
    /// # Returns
    ///
    /// Tuple of (WebSocket handle, message receiver channel)
    pub async fn connect(
        symbols: Vec<String>,
        testnet: bool,
    ) -> anyhow::Result<(Self, mpsc::Receiver<BinanceMessage>)> {
        let (tx, rx) = mpsc::channel(CHANNEL_BUFFER_SIZE);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        let ws = Self {
            symbols: symbols.clone(),
            testnet,
            shutdown_tx: Some(shutdown_tx),
        };

        // Spawn the connection handler
        tokio::spawn(Self::connection_loop(symbols, testnet, tx, shutdown_rx));

        Ok((ws, rx))
    }

    /// Main connection loop with automatic reconnection
    async fn connection_loop(
        symbols: Vec<String>,
        testnet: bool,
        tx: mpsc::Sender<BinanceMessage>,
        mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    ) {
        loop {
            // Check for shutdown
            if *shutdown_rx.borrow() {
                info!("WebSocket shutdown requested");
                break;
            }

            // Try to connect and handle messages
            match Self::run_connection(&symbols, testnet, &tx, &mut shutdown_rx).await {
                Ok(()) => {
                    info!("WebSocket connection closed normally");
                    break;
                }
                Err(e) => {
                    error!("WebSocket error: {:?}", e);
                    let _ = tx.send(BinanceMessage::Disconnected).await;

                    // Wait before reconnecting
                    info!("Reconnecting in {:?}...", RECONNECT_DELAY);
                    tokio::select! {
                        _ = tokio::time::sleep(RECONNECT_DELAY) => {}
                        _ = shutdown_rx.changed() => {
                            if *shutdown_rx.borrow() {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Run a single WebSocket connection
    async fn run_connection(
        symbols: &[String],
        testnet: bool,
        tx: &mpsc::Sender<BinanceMessage>,
        shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        // Build stream URL
        let streams: Vec<String> = symbols
            .iter()
            .flat_map(|s| {
                let s = s.to_lowercase();
                vec![
                    format!("{}@bookTicker", s),
                    // Optionally add depth stream for full orderbook
                    // format!("{}@depth@100ms", s),
                ]
            })
            .collect();

        let base_url = if testnet {
            endpoints::TESTNET_WS
        } else {
            endpoints::MAINNET_WS
        };

        let url = if streams.len() == 1 {
            format!("{}/{}", base_url, streams[0])
        } else {
            format!("{}/{}", base_url, streams.join("/"))
        };

        info!("Connecting to Binance WebSocket: {}", url);

        // Connect with timeout
        let (ws_stream, _) = timeout(Duration::from_secs(10), connect_async(&url)).await??;

        let (mut write, mut read) = ws_stream.split();

        info!("Connected to Binance WebSocket");
        tx.send(BinanceMessage::Connected).await?;

        // Set up ping interval
        let mut ping_interval = tokio::time::interval(PING_INTERVAL);
        ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                // Check for shutdown
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        info!("Shutdown signal received");
                        return Ok(());
                    }
                }

                // Send ping
                _ = ping_interval.tick() => {
                    debug!("Sending ping");
                    write.send(Message::Ping(vec![])).await?;
                }

                // Receive messages
                msg = read.next() => {
                    match msg {
                        Some(Ok(Message::Text(text))) => {
                            if let Some(parsed) = Self::parse_message(&text) {
                                if tx.send(parsed).await.is_err() {
                                    warn!("Receiver dropped, stopping WebSocket");
                                    return Ok(());
                                }
                            }
                        }
                        Some(Ok(Message::Ping(data))) => {
                            debug!("Received ping, sending pong");
                            write.send(Message::Pong(data)).await?;
                        }
                        Some(Ok(Message::Pong(_))) => {
                            debug!("Received pong");
                        }
                        Some(Ok(Message::Close(frame))) => {
                            info!("WebSocket closed by server: {:?}", frame);
                            return Err(anyhow::anyhow!("Connection closed by server"));
                        }
                        Some(Ok(Message::Binary(_))) => {
                            // Ignore binary messages
                        }
                        Some(Ok(Message::Frame(_))) => {
                            // Ignore raw frames
                        }
                        Some(Err(e)) => {
                            error!("WebSocket error: {:?}", e);
                            return Err(e.into());
                        }
                        None => {
                            info!("WebSocket stream ended");
                            return Err(anyhow::anyhow!("Stream ended"));
                        }
                    }
                }
            }
        }
    }

    /// Parse a WebSocket message into our internal type
    fn parse_message(text: &str) -> Option<BinanceMessage> {
        // Try to parse as book ticker first (most common)
        if let Ok(ticker) = serde_json::from_str::<BookTicker>(text) {
            return Some(BinanceMessage::BookTicker(ticker));
        }

        // Try depth update
        if let Ok(depth) = serde_json::from_str::<DepthUpdate>(text) {
            return Some(BinanceMessage::DepthUpdate(depth));
        }

        // Try trade
        if let Ok(trade) = serde_json::from_str::<Trade>(text) {
            return Some(BinanceMessage::Trade(trade));
        }

        // Try combined stream format
        #[derive(serde::Deserialize)]
        struct CombinedStream<T> {
            #[allow(dead_code)]
            stream: String,
            data: T,
        }

        if let Ok(combined) = serde_json::from_str::<CombinedStream<BookTicker>>(text) {
            return Some(BinanceMessage::BookTicker(combined.data));
        }

        if let Ok(combined) = serde_json::from_str::<CombinedStream<DepthUpdate>>(text) {
            return Some(BinanceMessage::DepthUpdate(combined.data));
        }

        // Check if it's a subscription response
        #[derive(serde::Deserialize)]
        struct SubscriptionResponse {
            #[allow(dead_code)]
            result: Option<serde_json::Value>,
            #[allow(dead_code)]
            id: u64,
        }

        if serde_json::from_str::<SubscriptionResponse>(text).is_ok() {
            debug!("Received subscription response");
            return None; // Don't propagate subscription responses
        }

        warn!("Unknown message format: {}", text);
        None
    }

    /// Shutdown the WebSocket connection
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(true);
        }
    }

    /// Get symbols being tracked
    pub fn symbols(&self) -> &[String] {
        &self.symbols
    }

    /// Check if using testnet
    pub fn is_testnet(&self) -> bool {
        self.testnet
    }
}

impl Drop for BinanceWebSocket {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_book_ticker() {
        let json = r#"{"u":1234,"s":"BTCUSDT","b":"50000.00","B":"1.5","a":"50001.00","A":"2.0"}"#;
        let msg = BinanceWebSocket::parse_message(json);

        match msg {
            Some(BinanceMessage::BookTicker(ticker)) => {
                assert_eq!(ticker.symbol, "BTCUSDT");
                assert_eq!(ticker.best_bid, rust_decimal_macros::dec!(50000));
            }
            _ => panic!("Expected BookTicker"),
        }
    }

    #[test]
    fn test_parse_subscription_response() {
        let json = r#"{"result":null,"id":1}"#;
        let msg = BinanceWebSocket::parse_message(json);
        assert!(msg.is_none()); // Subscription responses are filtered
    }
}
