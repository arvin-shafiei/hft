//! coinbase websocket client for real-time market data
//!
//! handles connection management, automatic reconnection, and message parsing

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio::time::{timeout, Duration};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{debug, error, info, warn};

use super::types::{
    endpoints, CoinbaseMessage, ErrorMessage, HeartbeatMessage, L2SnapshotMessage,
    L2UpdateMessage, SubscribeRequest, SubscriptionsMessage, TickerMessage,
};

/// Default channel buffer size
const CHANNEL_BUFFER_SIZE: usize = 10000;

/// Reconnection delay
const RECONNECT_DELAY: Duration = Duration::from_secs(5);

/// Coinbase WebSocket client
pub struct CoinbaseWebSocket {
    /// Symbols being tracked (Coinbase format: BTC-USD, ETH-USD)
    symbols: Vec<String>,
    /// Use sandbox
    sandbox: bool,
    /// Shutdown signal sender
    shutdown_tx: Option<tokio::sync::watch::Sender<bool>>,
}

impl CoinbaseWebSocket {
    /// Connect to Coinbase WebSocket and start receiving messages.
    ///
    /// # Arguments
    ///
    /// * `symbols` - Trading pairs in Coinbase format (e.g., ["BTC-USD", "ETH-USD"])
    /// * `sandbox` - Use sandbox if true
    ///
    /// # Returns
    ///
    /// Tuple of (WebSocket handle, message receiver channel)
    pub async fn connect(
        symbols: Vec<String>,
        sandbox: bool,
    ) -> anyhow::Result<(Self, mpsc::Receiver<CoinbaseMessage>)> {
        let (tx, rx) = mpsc::channel(CHANNEL_BUFFER_SIZE);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        let ws = Self {
            symbols: symbols.clone(),
            sandbox,
            shutdown_tx: Some(shutdown_tx),
        };

        // Spawn the connection handler
        tokio::spawn(Self::connection_loop(symbols, sandbox, tx, shutdown_rx));

        Ok((ws, rx))
    }

    /// Main connection loop with automatic reconnection
    async fn connection_loop(
        symbols: Vec<String>,
        sandbox: bool,
        tx: mpsc::Sender<CoinbaseMessage>,
        mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    ) {
        loop {
            // Check for shutdown
            if *shutdown_rx.borrow() {
                info!("Coinbase WebSocket shutdown requested");
                break;
            }

            // Try to connect and handle messages
            match Self::run_connection(&symbols, sandbox, &tx, &mut shutdown_rx).await {
                Ok(()) => {
                    info!("Coinbase WebSocket connection closed normally");
                    break;
                }
                Err(e) => {
                    error!("Coinbase WebSocket error: {:?}", e);
                    let _ = tx.send(CoinbaseMessage::Disconnected).await;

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
        sandbox: bool,
        tx: &mpsc::Sender<CoinbaseMessage>,
        shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let url = if sandbox {
            endpoints::SANDBOX_WS
        } else {
            endpoints::MAINNET_WS
        };

        info!("Connecting to Coinbase WebSocket: {}", url);

        // Connect with timeout
        let (ws_stream, _) = timeout(Duration::from_secs(10), connect_async(url)).await??;

        let (mut write, mut read) = ws_stream.split();

        info!("Connected to Coinbase WebSocket");

        // Subscribe to ticker channel for all symbols
        let subscribe_msg = SubscribeRequest::ticker(symbols.to_vec());
        let subscribe_json = serde_json::to_string(&subscribe_msg)?;
        debug!("Sending subscribe: {}", subscribe_json);
        write.send(Message::Text(subscribe_json)).await?;

        tx.send(CoinbaseMessage::Connected).await?;

        loop {
            tokio::select! {
                // Check for shutdown
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        info!("Shutdown signal received");
                        return Ok(());
                    }
                }

                // Receive messages
                msg = read.next() => {
                    match msg {
                        Some(Ok(Message::Text(text))) => {
                            if let Some(parsed) = Self::parse_message(&text) {
                                if tx.send(parsed).await.is_err() {
                                    warn!("Receiver dropped, stopping Coinbase WebSocket");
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
                            info!("Coinbase WebSocket closed by server: {:?}", frame);
                            return Err(anyhow::anyhow!("Connection closed by server"));
                        }
                        Some(Ok(Message::Binary(_))) => {
                            // Ignore binary messages
                        }
                        Some(Ok(Message::Frame(_))) => {
                            // Ignore raw frames
                        }
                        Some(Err(e)) => {
                            error!("Coinbase WebSocket error: {:?}", e);
                            return Err(e.into());
                        }
                        None => {
                            info!("Coinbase WebSocket stream ended");
                            return Err(anyhow::anyhow!("Stream ended"));
                        }
                    }
                }
            }
        }
    }

    /// Parse a WebSocket message into our internal type
    fn parse_message(text: &str) -> Option<CoinbaseMessage> {
        // First, get the message type
        #[derive(serde::Deserialize)]
        struct TypeOnly {
            #[serde(rename = "type")]
            msg_type: String,
        }

        let type_info: TypeOnly = match serde_json::from_str(text) {
            Ok(t) => t,
            Err(e) => {
                warn!("Failed to parse message type: {} - {}", e, text);
                return None;
            }
        };

        match type_info.msg_type.as_str() {
            "ticker" => {
                if let Ok(ticker) = serde_json::from_str::<TickerMessage>(text) {
                    return Some(CoinbaseMessage::Ticker(ticker));
                }
            }
            "snapshot" => {
                if let Ok(snapshot) = serde_json::from_str::<L2SnapshotMessage>(text) {
                    return Some(CoinbaseMessage::L2Snapshot(snapshot));
                }
            }
            "l2update" => {
                if let Ok(update) = serde_json::from_str::<L2UpdateMessage>(text) {
                    return Some(CoinbaseMessage::L2Update(update));
                }
            }
            "subscriptions" => {
                if let Ok(subs) = serde_json::from_str::<SubscriptionsMessage>(text) {
                    debug!("Subscription confirmed: {:?}", subs.channels);
                    return Some(CoinbaseMessage::Subscriptions(subs));
                }
            }
            "heartbeat" => {
                if let Ok(hb) = serde_json::from_str::<HeartbeatMessage>(text) {
                    return Some(CoinbaseMessage::Heartbeat(hb));
                }
            }
            "error" => {
                if let Ok(err) = serde_json::from_str::<ErrorMessage>(text) {
                    error!("Coinbase error: {} - {:?}", err.message, err.reason);
                    return Some(CoinbaseMessage::Error(err));
                }
            }
            _ => {
                debug!("Unknown message type: {}", type_info.msg_type);
            }
        }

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

    /// Check if using sandbox
    pub fn is_sandbox(&self) -> bool {
        self.sandbox
    }

    /// Convert Binance symbol format to Coinbase format
    /// e.g., "BTCUSDT" -> "BTC-USD", "ETHUSDT" -> "ETH-USD"
    pub fn convert_symbol(binance_symbol: &str) -> String {
        // Handle common conversions
        let symbol = binance_symbol.to_uppercase();

        // If already in Coinbase format (contains dash), return as-is
        if symbol.contains('-') {
            return symbol;
        }

        if symbol.ends_with("USDT") {
            let base = &symbol[..symbol.len() - 4];
            return format!("{}-USD", base);
        }
        if symbol.ends_with("USD") {
            let base = &symbol[..symbol.len() - 3];
            return format!("{}-USD", base);
        }
        if symbol.ends_with("BTC") {
            let base = &symbol[..symbol.len() - 3];
            return format!("{}-BTC", base);
        }
        if symbol.ends_with("ETH") {
            let base = &symbol[..symbol.len() - 3];
            return format!("{}-ETH", base);
        }

        // Default: add -USD
        format!("{}-USD", symbol)
    }

    /// Convert Coinbase symbol format to Binance format
    /// e.g., "BTC-USD" -> "BTCUSDT"
    pub fn convert_to_binance_symbol(coinbase_symbol: &str) -> String {
        let parts: Vec<&str> = coinbase_symbol.split('-').collect();
        if parts.len() == 2 {
            let base = parts[0];
            let quote = parts[1];

            // Convert USD to USDT for Binance
            if quote == "USD" {
                return format!("{}USDT", base);
            }
            return format!("{}{}", base, quote);
        }
        coinbase_symbol.to_string()
    }
}

impl Drop for CoinbaseWebSocket {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_convert_symbol() {
        assert_eq!(CoinbaseWebSocket::convert_symbol("BTCUSDT"), "BTC-USD");
        assert_eq!(CoinbaseWebSocket::convert_symbol("ETHUSDT"), "ETH-USD");
        assert_eq!(CoinbaseWebSocket::convert_symbol("BTC-USD"), "BTC-USD");
    }

    #[test]
    fn test_convert_to_binance_symbol() {
        assert_eq!(
            CoinbaseWebSocket::convert_to_binance_symbol("BTC-USD"),
            "BTCUSDT"
        );
        assert_eq!(
            CoinbaseWebSocket::convert_to_binance_symbol("ETH-USD"),
            "ETHUSDT"
        );
    }

    #[test]
    fn test_parse_ticker() {
        let json = r#"{"type":"ticker","sequence":123,"product_id":"BTC-USD","price":"50000.00","best_bid":"49999.00","best_ask":"50001.00"}"#;
        let msg = CoinbaseWebSocket::parse_message(json);

        match msg {
            Some(CoinbaseMessage::Ticker(ticker)) => {
                assert_eq!(ticker.product_id, "BTC-USD");
            }
            _ => panic!("Expected Ticker"),
        }
    }
}
