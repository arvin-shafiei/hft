//! binance-specific type definitions
//!
//! these types match the binance api message formats for deserialization

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Binance API endpoints
pub mod endpoints {
    /// Mainnet base URL
    pub const MAINNET_REST: &str = "https://api.binance.com";
    /// Mainnet WebSocket
    pub const MAINNET_WS: &str = "wss://stream.binance.com:9443/ws";
    /// Mainnet WebSocket (combined streams)
    pub const MAINNET_WS_STREAM: &str = "wss://stream.binance.com:9443/stream";

    /// Testnet base URL
    pub const TESTNET_REST: &str = "https://testnet.binance.vision";
    /// Testnet WebSocket
    pub const TESTNET_WS: &str = "wss://stream.testnet.binance.vision/ws";
    /// Testnet WebSocket (combined streams)
    pub const TESTNET_WS_STREAM: &str = "wss://stream.testnet.binance.vision/stream";
}

/// Union type for all incoming WebSocket messages
#[derive(Debug, Clone)]
pub enum BinanceMessage {
    /// Book ticker update (best bid/ask)
    BookTicker(BookTicker),
    /// Depth update (partial orderbook)
    DepthUpdate(DepthUpdate),
    /// Trade update
    Trade(Trade),
    /// Connection established
    Connected,
    /// Connection lost
    Disconnected,
    /// Error occurred
    Error(String),
}

/// Book ticker stream message - best bid and ask
///
/// Stream: `<symbol>@bookTicker`
#[derive(Debug, Clone, Deserialize)]
pub struct BookTicker {
    /// Update ID
    #[serde(rename = "u")]
    pub update_id: u64,
    /// Symbol
    #[serde(rename = "s")]
    pub symbol: String,
    /// Best bid price
    #[serde(rename = "b", with = "rust_decimal::serde::str")]
    pub best_bid: Decimal,
    /// Best bid quantity
    #[serde(rename = "B", with = "rust_decimal::serde::str")]
    pub best_bid_qty: Decimal,
    /// Best ask price
    #[serde(rename = "a", with = "rust_decimal::serde::str")]
    pub best_ask: Decimal,
    /// Best ask quantity
    #[serde(rename = "A", with = "rust_decimal::serde::str")]
    pub best_ask_qty: Decimal,
}

/// Depth update stream message
///
/// Stream: `<symbol>@depth` or `<symbol>@depth@100ms`
#[derive(Debug, Clone, Deserialize)]
pub struct DepthUpdate {
    /// Event type
    #[serde(rename = "e")]
    pub event_type: String,
    /// Event time
    #[serde(rename = "E")]
    pub event_time: i64,
    /// Symbol
    #[serde(rename = "s")]
    pub symbol: String,
    /// First update ID in event
    #[serde(rename = "U")]
    pub first_update_id: u64,
    /// Final update ID in event
    #[serde(rename = "u")]
    pub final_update_id: u64,
    /// Bids to update [price, quantity]
    #[serde(rename = "b")]
    pub bids: Vec<PriceLevel>,
    /// Asks to update [price, quantity]
    #[serde(rename = "a")]
    pub asks: Vec<PriceLevel>,
}

/// Trade stream message
///
/// Stream: `<symbol>@trade`
#[derive(Debug, Clone, Deserialize)]
pub struct Trade {
    /// Event type
    #[serde(rename = "e")]
    pub event_type: String,
    /// Event time
    #[serde(rename = "E")]
    pub event_time: i64,
    /// Symbol
    #[serde(rename = "s")]
    pub symbol: String,
    /// Trade ID
    #[serde(rename = "t")]
    pub trade_id: u64,
    /// Price
    #[serde(rename = "p", with = "rust_decimal::serde::str")]
    pub price: Decimal,
    /// Quantity
    #[serde(rename = "q", with = "rust_decimal::serde::str")]
    pub quantity: Decimal,
    /// Buyer order ID
    #[serde(rename = "b")]
    pub buyer_order_id: u64,
    /// Seller order ID
    #[serde(rename = "a")]
    pub seller_order_id: u64,
    /// Trade time
    #[serde(rename = "T")]
    pub trade_time: i64,
    /// Is buyer the market maker?
    #[serde(rename = "m")]
    pub is_buyer_maker: bool,
}

/// Price level [price, quantity] as array
#[derive(Debug, Clone)]
pub struct PriceLevel {
    pub price: Decimal,
    pub quantity: Decimal,
}

impl<'de> Deserialize<'de> for PriceLevel {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let arr: [String; 2] = Deserialize::deserialize(deserializer)?;
        let price = arr[0].parse().map_err(serde::de::Error::custom)?;
        let quantity = arr[1].parse().map_err(serde::de::Error::custom)?;
        Ok(PriceLevel { price, quantity })
    }
}

/// WebSocket subscription message
#[derive(Debug, Serialize)]
pub struct SubscribeMessage {
    pub method: String,
    pub params: Vec<String>,
    pub id: u64,
}

impl SubscribeMessage {
    pub fn subscribe(streams: Vec<String>, id: u64) -> Self {
        Self {
            method: "SUBSCRIBE".to_string(),
            params: streams,
            id,
        }
    }

    pub fn unsubscribe(streams: Vec<String>, id: u64) -> Self {
        Self {
            method: "UNSUBSCRIBE".to_string(),
            params: streams,
            id,
        }
    }
}

// =============================================================================
// REST API Types
// =============================================================================

/// Server time response
#[derive(Debug, Deserialize)]
pub struct ServerTime {
    #[serde(rename = "serverTime")]
    pub server_time: i64,
}

/// Account information response
#[derive(Debug, Deserialize)]
pub struct AccountInfo {
    #[serde(rename = "makerCommission")]
    pub maker_commission: i32,
    #[serde(rename = "takerCommission")]
    pub taker_commission: i32,
    #[serde(rename = "canTrade")]
    pub can_trade: bool,
    #[serde(rename = "canWithdraw")]
    pub can_withdraw: bool,
    #[serde(rename = "canDeposit")]
    pub can_deposit: bool,
    pub balances: Vec<AccountBalance>,
}

/// Account balance
#[derive(Debug, Deserialize)]
pub struct AccountBalance {
    pub asset: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub free: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub locked: Decimal,
}

/// Order request
#[derive(Debug, Serialize)]
pub struct NewOrderRequest {
    pub symbol: String,
    pub side: String,
    #[serde(rename = "type")]
    pub order_type: String,
    #[serde(rename = "timeInForce", skip_serializing_if = "Option::is_none")]
    pub time_in_force: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<String>,
    #[serde(rename = "newClientOrderId", skip_serializing_if = "Option::is_none")]
    pub new_client_order_id: Option<String>,
    #[serde(rename = "newOrderRespType")]
    pub new_order_resp_type: String,
    pub timestamp: i64,
    #[serde(rename = "recvWindow", skip_serializing_if = "Option::is_none")]
    pub recv_window: Option<i64>,
}

/// Order response
#[derive(Debug, Deserialize)]
pub struct OrderResponse {
    pub symbol: String,
    #[serde(rename = "orderId")]
    pub order_id: u64,
    #[serde(rename = "orderListId")]
    pub order_list_id: i64,
    #[serde(rename = "clientOrderId")]
    pub client_order_id: String,
    #[serde(rename = "transactTime")]
    pub transact_time: i64,
    #[serde(with = "rust_decimal::serde::str")]
    pub price: Decimal,
    #[serde(rename = "origQty", with = "rust_decimal::serde::str")]
    pub orig_qty: Decimal,
    #[serde(rename = "executedQty", with = "rust_decimal::serde::str")]
    pub executed_qty: Decimal,
    #[serde(rename = "cummulativeQuoteQty", with = "rust_decimal::serde::str")]
    pub cummulative_quote_qty: Decimal,
    pub status: String,
    #[serde(rename = "timeInForce")]
    pub time_in_force: String,
    #[serde(rename = "type")]
    pub order_type: String,
    pub side: String,
    #[serde(default)]
    pub fills: Vec<OrderFill>,
}

/// Fill information in order response
#[derive(Debug, Deserialize)]
pub struct OrderFill {
    #[serde(with = "rust_decimal::serde::str")]
    pub price: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub qty: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub commission: Decimal,
    #[serde(rename = "commissionAsset")]
    pub commission_asset: String,
}

/// Query order response
#[derive(Debug, Deserialize)]
pub struct QueryOrderResponse {
    pub symbol: String,
    #[serde(rename = "orderId")]
    pub order_id: u64,
    #[serde(rename = "clientOrderId")]
    pub client_order_id: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub price: Decimal,
    #[serde(rename = "origQty", with = "rust_decimal::serde::str")]
    pub orig_qty: Decimal,
    #[serde(rename = "executedQty", with = "rust_decimal::serde::str")]
    pub executed_qty: Decimal,
    #[serde(rename = "cummulativeQuoteQty", with = "rust_decimal::serde::str")]
    pub cummulative_quote_qty: Decimal,
    pub status: String,
    #[serde(rename = "timeInForce")]
    pub time_in_force: String,
    #[serde(rename = "type")]
    pub order_type: String,
    pub side: String,
    pub time: i64,
    #[serde(rename = "updateTime")]
    pub update_time: i64,
}

/// Cancel order response
#[derive(Debug, Deserialize)]
pub struct CancelOrderResponse {
    pub symbol: String,
    #[serde(rename = "orderId")]
    pub order_id: u64,
    #[serde(rename = "clientOrderId")]
    pub client_order_id: String,
    pub status: String,
}

/// Binance API error response
#[derive(Debug, Deserialize)]
pub struct BinanceError {
    pub code: i32,
    pub msg: String,
}

impl std::fmt::Display for BinanceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Binance error {}: {}", self.code, self.msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_book_ticker_deserialize() {
        let json = r#"{
            "u": 400900217,
            "s": "BTCUSDT",
            "b": "50000.00",
            "B": "1.5",
            "a": "50001.00",
            "A": "2.0"
        }"#;

        let ticker: BookTicker = serde_json::from_str(json).unwrap();
        assert_eq!(ticker.symbol, "BTCUSDT");
        assert_eq!(ticker.best_bid, rust_decimal_macros::dec!(50000));
        assert_eq!(ticker.best_ask, rust_decimal_macros::dec!(50001));
    }

    #[test]
    fn test_price_level_deserialize() {
        let json = r#"["50000.00", "1.5"]"#;
        let level: PriceLevel = serde_json::from_str(json).unwrap();
        assert_eq!(level.price, rust_decimal_macros::dec!(50000));
        assert_eq!(level.quantity, rust_decimal_macros::dec!(1.5));
    }

    #[test]
    fn test_subscribe_message() {
        let msg = SubscribeMessage::subscribe(vec!["btcusdt@bookTicker".to_string()], 1);
        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains("SUBSCRIBE"));
        assert!(json.contains("btcusdt@bookTicker"));
    }
}
