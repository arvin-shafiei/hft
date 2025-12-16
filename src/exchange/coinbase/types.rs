//! coinbase-specific type definitions
//!
//! these types match the coinbase exchange api message formats

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Coinbase API endpoints
pub mod endpoints {
    /// Production REST API
    pub const MAINNET_REST: &str = "https://api.exchange.coinbase.com";
    /// Production WebSocket
    pub const MAINNET_WS: &str = "wss://ws-feed.exchange.coinbase.com";

    /// Sandbox REST API
    pub const SANDBOX_REST: &str = "https://api-public.sandbox.exchange.coinbase.com";
    /// Sandbox WebSocket
    pub const SANDBOX_WS: &str = "wss://ws-feed-public.sandbox.exchange.coinbase.com";
}

/// Union type for all incoming WebSocket messages
#[derive(Debug, Clone)]
pub enum CoinbaseMessage {
    /// Ticker update (best bid/ask + last trade)
    Ticker(TickerMessage),
    /// Level2 orderbook snapshot
    L2Snapshot(L2SnapshotMessage),
    /// Level2 orderbook update
    L2Update(L2UpdateMessage),
    /// Subscription confirmation
    Subscriptions(SubscriptionsMessage),
    /// Heartbeat
    Heartbeat(HeartbeatMessage),
    /// Error
    Error(ErrorMessage),
    /// Connection established
    Connected,
    /// Connection lost
    Disconnected,
}

/// Ticker channel message
#[derive(Debug, Clone, Deserialize)]
pub struct TickerMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub sequence: Option<u64>,
    pub product_id: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub price: Decimal,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub open_24h: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub volume_24h: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub low_24h: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub high_24h: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub volume_30d: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub best_bid: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub best_bid_size: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub best_ask: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub best_ask_size: Option<Decimal>,
    pub side: Option<String>,
    pub time: Option<String>,
    pub trade_id: Option<u64>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub last_size: Option<Decimal>,
}

/// Level2 snapshot message
#[derive(Debug, Clone, Deserialize)]
pub struct L2SnapshotMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub product_id: String,
    pub bids: Vec<PriceLevel>,
    pub asks: Vec<PriceLevel>,
}

/// Level2 update message
#[derive(Debug, Clone, Deserialize)]
pub struct L2UpdateMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub product_id: String,
    pub time: String,
    pub changes: Vec<L2Change>,
}

/// Price level [price, size]
#[derive(Debug, Clone)]
pub struct PriceLevel {
    pub price: Decimal,
    pub size: Decimal,
}

impl<'de> Deserialize<'de> for PriceLevel {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let arr: [String; 2] = Deserialize::deserialize(deserializer)?;
        let price = arr[0].parse().map_err(serde::de::Error::custom)?;
        let size = arr[1].parse().map_err(serde::de::Error::custom)?;
        Ok(PriceLevel { price, size })
    }
}

/// L2 change [side, price, size]
#[derive(Debug, Clone)]
pub struct L2Change {
    pub side: String,
    pub price: Decimal,
    pub size: Decimal,
}

impl<'de> Deserialize<'de> for L2Change {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let arr: [String; 3] = Deserialize::deserialize(deserializer)?;
        let price = arr[1].parse().map_err(serde::de::Error::custom)?;
        let size = arr[2].parse().map_err(serde::de::Error::custom)?;
        Ok(L2Change {
            side: arr[0].clone(),
            price,
            size,
        })
    }
}

/// Subscriptions confirmation message
#[derive(Debug, Clone, Deserialize)]
pub struct SubscriptionsMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub channels: Vec<ChannelInfo>,
}

/// Channel info in subscription response
#[derive(Debug, Clone, Deserialize)]
pub struct ChannelInfo {
    pub name: String,
    pub product_ids: Vec<String>,
}

/// Heartbeat message
#[derive(Debug, Clone, Deserialize)]
pub struct HeartbeatMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub sequence: u64,
    pub last_trade_id: u64,
    pub product_id: String,
    pub time: String,
}

/// Error message
#[derive(Debug, Clone, Deserialize)]
pub struct ErrorMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub message: String,
    pub reason: Option<String>,
}

/// Subscribe request
#[derive(Debug, Serialize)]
pub struct SubscribeRequest {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub product_ids: Vec<String>,
    pub channels: Vec<String>,
}

impl SubscribeRequest {
    pub fn new(product_ids: Vec<String>, channels: Vec<String>) -> Self {
        Self {
            msg_type: "subscribe".to_string(),
            product_ids,
            channels,
        }
    }

    pub fn ticker(product_ids: Vec<String>) -> Self {
        Self::new(product_ids, vec!["ticker".to_string()])
    }

    pub fn level2(product_ids: Vec<String>) -> Self {
        Self::new(product_ids, vec!["level2".to_string()])
    }
}

// =============================================================================
// REST API Types
// =============================================================================

/// Account info
#[derive(Debug, Clone, Deserialize)]
pub struct Account {
    pub id: String,
    pub currency: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub balance: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub available: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub hold: Decimal,
    pub profile_id: String,
    pub trading_enabled: bool,
}

/// Product info
#[derive(Debug, Clone, Deserialize)]
pub struct Product {
    pub id: String,
    pub base_currency: String,
    pub quote_currency: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub base_min_size: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub base_max_size: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub quote_increment: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub base_increment: Decimal,
    pub display_name: String,
    pub status: String,
    pub trading_disabled: bool,
}

/// Order request
#[derive(Debug, Serialize)]
pub struct NewOrderRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_oid: Option<String>,
    pub product_id: String,
    pub side: String,
    #[serde(rename = "type")]
    pub order_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub funds: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_in_force: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_only: Option<bool>,
}

/// Order response
#[derive(Debug, Clone, Deserialize)]
pub struct OrderResponse {
    pub id: String,
    pub product_id: String,
    pub side: String,
    #[serde(rename = "type")]
    pub order_type: String,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub price: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub size: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub funds: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub filled_size: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub executed_value: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub fill_fees: Option<Decimal>,
    pub status: String,
    pub settled: bool,
    pub created_at: String,
    pub done_at: Option<String>,
    pub done_reason: Option<String>,
}

/// Product ticker
#[derive(Debug, Clone, Deserialize)]
pub struct ProductTicker {
    pub trade_id: u64,
    #[serde(with = "rust_decimal::serde::str")]
    pub price: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub size: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub bid: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ask: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub volume: Decimal,
    pub time: String,
}

/// API Error
#[derive(Debug, Clone, Deserialize)]
pub struct CoinbaseError {
    pub message: String,
}

impl std::fmt::Display for CoinbaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Coinbase error: {}", self.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ticker_deserialize() {
        let json = r#"{
            "type": "ticker",
            "sequence": 123456,
            "product_id": "BTC-USD",
            "price": "50000.00",
            "best_bid": "49999.00",
            "best_bid_size": "1.5",
            "best_ask": "50001.00",
            "best_ask_size": "2.0",
            "side": "buy",
            "time": "2024-01-01T00:00:00.000000Z",
            "trade_id": 12345
        }"#;

        let ticker: TickerMessage = serde_json::from_str(json).unwrap();
        assert_eq!(ticker.product_id, "BTC-USD");
        assert_eq!(ticker.price, rust_decimal_macros::dec!(50000));
    }

    #[test]
    fn test_price_level_deserialize() {
        let json = r#"["50000.00", "1.5"]"#;
        let level: PriceLevel = serde_json::from_str(json).unwrap();
        assert_eq!(level.price, rust_decimal_macros::dec!(50000));
        assert_eq!(level.size, rust_decimal_macros::dec!(1.5));
    }

    #[test]
    fn test_subscribe_request() {
        let req = SubscribeRequest::ticker(vec!["BTC-USD".to_string()]);
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("subscribe"));
        assert!(json.contains("BTC-USD"));
    }
}
