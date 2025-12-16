//! exchange trait definitions and common types
//!
//! this module defines the common interface that all exchange implementations
//! must follow, enabling strategy code to be exchange-agnostic

use async_trait::async_trait;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::fmt;

use crate::utils::error::Result;

/// Supported exchanges
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Exchange {
    Binance,
    Coinbase,
    Kraken,
}

impl fmt::Display for Exchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Exchange::Binance => write!(f, "Binance"),
            Exchange::Coinbase => write!(f, "Coinbase"),
            Exchange::Kraken => write!(f, "Kraken"),
        }
    }
}

impl Exchange {
    /// Get the default fee rate for this exchange (taker fee)
    pub fn default_fee(&self) -> Decimal {
        match self {
            Exchange::Binance => rust_decimal_macros::dec!(0.001), // 0.1%
            Exchange::Coinbase => rust_decimal_macros::dec!(0.005), // 0.5%
            Exchange::Kraken => rust_decimal_macros::dec!(0.0026), // 0.26%
        }
    }
}

/// Order side (direction)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Side {
    Buy,
    Sell,
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Side::Buy => write!(f, "BUY"),
            Side::Sell => write!(f, "SELL"),
        }
    }
}

/// Order type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum OrderType {
    /// Market order - execute immediately at best available price
    Market,
    /// Limit order - execute at specified price or better
    Limit,
    /// Limit order that must be fully filled or cancelled (Fill or Kill)
    LimitFok,
    /// Immediate or Cancel - fill what's possible, cancel the rest
    LimitIoc,
}

impl fmt::Display for OrderType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OrderType::Market => write!(f, "MARKET"),
            OrderType::Limit => write!(f, "LIMIT"),
            OrderType::LimitFok => write!(f, "LIMIT_FOK"),
            OrderType::LimitIoc => write!(f, "LIMIT_IOC"),
        }
    }
}

/// Order status
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum OrderStatus {
    /// Order created locally, not yet sent
    Pending,
    /// Order sent, waiting for acknowledgment
    Submitted,
    /// Order acknowledged by exchange
    Acknowledged,
    /// Order partially filled
    PartiallyFilled,
    /// Order fully filled
    Filled,
    /// Order cancelled
    Cancelled,
    /// Order rejected by exchange
    Rejected,
    /// Order expired
    Expired,
}

impl OrderStatus {
    /// Returns true if the order is in a final state
    pub fn is_final(&self) -> bool {
        matches!(
            self,
            OrderStatus::Filled
                | OrderStatus::Cancelled
                | OrderStatus::Rejected
                | OrderStatus::Expired
        )
    }

    /// Returns true if the order is still active
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            OrderStatus::Pending
                | OrderStatus::Submitted
                | OrderStatus::Acknowledged
                | OrderStatus::PartiallyFilled
        )
    }
}

/// An order to be placed on an exchange
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Order {
    /// Unique client-side order ID
    pub client_order_id: String,
    /// Target exchange
    pub exchange: Exchange,
    /// Trading pair symbol (e.g., "BTCUSDT")
    pub symbol: String,
    /// Buy or Sell
    pub side: Side,
    /// Order type
    pub order_type: OrderType,
    /// Limit price (None for market orders)
    pub price: Option<Decimal>,
    /// Order quantity
    pub quantity: Decimal,
    /// Time when order was created (unix timestamp ms)
    pub created_at: i64,
}

impl Order {
    /// Create a new market order
    pub fn market(
        exchange: Exchange,
        symbol: impl Into<String>,
        side: Side,
        quantity: Decimal,
    ) -> Self {
        Self {
            client_order_id: uuid::Uuid::new_v4().to_string(),
            exchange,
            symbol: symbol.into(),
            side,
            order_type: OrderType::Market,
            price: None,
            quantity,
            created_at: chrono::Utc::now().timestamp_millis(),
        }
    }

    /// Create a new limit order
    pub fn limit(
        exchange: Exchange,
        symbol: impl Into<String>,
        side: Side,
        price: Decimal,
        quantity: Decimal,
    ) -> Self {
        Self {
            client_order_id: uuid::Uuid::new_v4().to_string(),
            exchange,
            symbol: symbol.into(),
            side,
            order_type: OrderType::Limit,
            price: Some(price),
            quantity,
            created_at: chrono::Utc::now().timestamp_millis(),
        }
    }
}

/// Result of placing an order
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderResult {
    /// Exchange-assigned order ID
    pub order_id: String,
    /// Client-side order ID (matches Order.client_order_id)
    pub client_order_id: String,
    /// Current status
    pub status: OrderStatus,
    /// Filled quantity
    pub filled_quantity: Decimal,
    /// Average fill price
    pub average_price: Decimal,
    /// Total fees paid
    pub fees: Decimal,
    /// Fee asset (e.g., "USDT", "BNB")
    pub fee_asset: String,
    /// Time of last update (unix timestamp ms)
    pub updated_at: i64,
}

/// Real-time ticker data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ticker {
    /// Source exchange
    pub exchange: Exchange,
    /// Trading pair symbol
    pub symbol: String,
    /// Best bid price
    pub bid_price: Decimal,
    /// Best bid quantity
    pub bid_quantity: Decimal,
    /// Best ask price
    pub ask_price: Decimal,
    /// Best ask quantity
    pub ask_quantity: Decimal,
    /// Exchange timestamp (unix ms)
    pub timestamp: i64,
    /// Local receive timestamp (unix ms)
    pub received_at: i64,
}

impl Ticker {
    /// Calculate bid-ask spread
    pub fn spread(&self) -> Decimal {
        self.ask_price - self.bid_price
    }

    /// Calculate spread as percentage of mid price
    pub fn spread_percent(&self) -> Decimal {
        let mid = (self.bid_price + self.ask_price) / rust_decimal_macros::dec!(2);
        if mid.is_zero() {
            Decimal::ZERO
        } else {
            (self.spread() / mid) * rust_decimal_macros::dec!(100)
        }
    }

    /// Get mid price
    pub fn mid_price(&self) -> Decimal {
        (self.bid_price + self.ask_price) / rust_decimal_macros::dec!(2)
    }

    /// Check if data is stale (older than threshold)
    pub fn is_stale(&self, max_age_ms: i64) -> bool {
        let now = chrono::Utc::now().timestamp_millis();
        (now - self.received_at) > max_age_ms
    }
}

/// Balance information for an asset
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Balance {
    /// Asset symbol (e.g., "BTC", "USDT")
    pub asset: String,
    /// Total balance (free + locked)
    pub total: Decimal,
    /// Available for trading
    pub free: Decimal,
    /// Locked in open orders
    pub locked: Decimal,
}

/// Common interface for all exchange clients.
///
/// Implementations must be Send + Sync to allow use across async tasks.
#[async_trait]
pub trait ExchangeClient: Send + Sync {
    /// Get the exchange identifier
    fn exchange(&self) -> Exchange;

    /// Get current server time from exchange
    async fn server_time(&self) -> Result<i64>;

    /// Get balance for a specific asset
    async fn get_balance(&self, asset: &str) -> Result<Balance>;

    /// Get all non-zero balances
    async fn get_all_balances(&self) -> Result<Vec<Balance>>;

    /// Place an order
    async fn place_order(&self, order: Order) -> Result<OrderResult>;

    /// Cancel an order by exchange order ID
    async fn cancel_order(&self, symbol: &str, order_id: &str) -> Result<()>;

    /// Get current status of an order
    async fn get_order_status(&self, symbol: &str, order_id: &str) -> Result<OrderResult>;

    /// Get open orders for a symbol
    async fn get_open_orders(&self, symbol: &str) -> Result<Vec<OrderResult>>;

    /// Cancel all open orders for a symbol
    async fn cancel_all_orders(&self, symbol: &str) -> Result<u32>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exchange_default_fee() {
        assert_eq!(
            Exchange::Binance.default_fee(),
            rust_decimal_macros::dec!(0.001)
        );
        assert_eq!(
            Exchange::Coinbase.default_fee(),
            rust_decimal_macros::dec!(0.005)
        );
    }

    #[test]
    fn test_order_status_is_final() {
        assert!(OrderStatus::Filled.is_final());
        assert!(OrderStatus::Cancelled.is_final());
        assert!(!OrderStatus::PartiallyFilled.is_final());
        assert!(!OrderStatus::Pending.is_final());
    }

    #[test]
    fn test_ticker_spread() {
        let ticker = Ticker {
            exchange: Exchange::Binance,
            symbol: "BTCUSDT".to_string(),
            bid_price: rust_decimal_macros::dec!(50000),
            bid_quantity: rust_decimal_macros::dec!(1),
            ask_price: rust_decimal_macros::dec!(50010),
            ask_quantity: rust_decimal_macros::dec!(1),
            timestamp: 0,
            received_at: 0,
        };

        assert_eq!(ticker.spread(), rust_decimal_macros::dec!(10));
        assert_eq!(ticker.mid_price(), rust_decimal_macros::dec!(50005));
    }

    #[test]
    fn test_order_creation() {
        let order = Order::market(
            Exchange::Binance,
            "BTCUSDT",
            Side::Buy,
            rust_decimal_macros::dec!(0.1),
        );

        assert_eq!(order.exchange, Exchange::Binance);
        assert_eq!(order.symbol, "BTCUSDT");
        assert_eq!(order.side, Side::Buy);
        assert!(order.price.is_none());
        assert!(!order.client_order_id.is_empty());
    }
}
