//! error types for the hft system
//!
//! uses `thiserror` for ergonomic error definitions with automatic
//! `Display` and `Error` trait implementations

use thiserror::Error;

/// main error type for the hft system
#[derive(Error, Debug, Clone)]
pub enum HftError {
    // =========================================================================
    // exchange errors
    // =========================================================================
    /// failed to connect to exchange websocket
    #[error("WebSocket connection failed: {0}")]
    WebSocketConnection(String),

    /// websocket disconnected unexpectedly
    #[error("WebSocket disconnected: {0}")]
    WebSocketDisconnected(String),

    /// failed to parse exchange message
    #[error("Failed to parse exchange message: {0}")]
    MessageParse(String),

    /// rest api request failed
    #[error("REST API error: {status} - {message}")]
    RestApi { status: u16, message: String },

    /// authentication failed
    #[error("Authentication failed: {0}")]
    Authentication(String),

    /// rate limited by exchange
    #[error("Rate limited: retry after {retry_after_ms}ms")]
    RateLimited { retry_after_ms: u64 },

    /// order rejected by exchange
    #[error("Order rejected: {reason}")]
    OrderRejected { reason: String },

    /// unknown exchange
    #[error("Unknown exchange: {0}")]
    UnknownExchange(String),

    // =========================================================================
    // orderbook errors
    // =========================================================================
    /// orderbook is empty or has no valid levels
    #[error("Orderbook empty for {symbol}")]
    OrderbookEmpty { symbol: String },

    /// stale orderbook data
    #[error("Orderbook data stale: last update {age_ms}ms ago")]
    StaleData { age_ms: u64 },

    /// sequence gap detected in orderbook updates
    #[error("Sequence gap: expected {expected}, got {got}")]
    SequenceGap { expected: u64, got: u64 },

    // =========================================================================
    // strategy errors
    // =========================================================================
    /// no arbitrage opportunity found
    #[error("No arbitrage opportunity found")]
    NoOpportunity,

    /// insufficient liquidity for trade
    #[error("Insufficient liquidity: need {needed}, available {available}")]
    InsufficientLiquidity {
        needed: rust_decimal::Decimal,
        available: rust_decimal::Decimal,
    },

    // =========================================================================
    // risk management errors
    // =========================================================================
    /// position limit exceeded
    #[error("Position limit exceeded: current {current}, limit {limit}")]
    PositionLimitExceeded {
        current: rust_decimal::Decimal,
        limit: rust_decimal::Decimal,
    },

    /// daily loss limit exceeded
    #[error("Daily loss limit exceeded: loss {loss}, limit {limit}")]
    DailyLossLimitExceeded {
        loss: rust_decimal::Decimal,
        limit: rust_decimal::Decimal,
    },

    /// kill switch activated
    #[error("Kill switch activated: {reason}")]
    KillSwitchActivated { reason: String },

    /// order rate limit exceeded
    #[error("Order rate limit exceeded: {orders_per_second}/s, limit {limit}/s")]
    OrderRateLimitExceeded { orders_per_second: f64, limit: f64 },

    // =========================================================================
    // config errors
    // =========================================================================
    /// config file not found
    #[error("Config file not found: {path}")]
    ConfigNotFound { path: String },

    /// invalid config value
    #[error("Invalid config: {field} - {message}")]
    InvalidConfig { field: String, message: String },

    /// missing required environment variable
    #[error("Missing environment variable: {var}")]
    MissingEnvVar { var: String },

    // =========================================================================
    // execution errors
    // =========================================================================
    /// order timeout
    #[error("Order timeout after {timeout_ms}ms")]
    OrderTimeout { timeout_ms: u64 },

    /// partial fill and cannot complete
    #[error("Partial fill: filled {filled}, requested {requested}")]
    PartialFill {
        filled: rust_decimal::Decimal,
        requested: rust_decimal::Decimal,
    },

    // =========================================================================
    // internal errors
    // =========================================================================
    /// channel send error
    #[error("Channel closed")]
    ChannelClosed,

    /// internal error (bug)
    #[error("Internal error: {0}")]
    Internal(String),

    // =========================================================================
    // ML errors
    // =========================================================================
    /// ML model not loaded
    #[error("ML model error: {0}")]
    MlError(String),
}

/// result type alias using HftError
pub type Result<T> = std::result::Result<T, HftError>;

impl HftError {
    /// returns true if this error is recoverable and operation can be retried
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            HftError::WebSocketConnection(_)
                | HftError::WebSocketDisconnected(_)
                | HftError::RateLimited { .. }
                | HftError::OrderTimeout { .. }
        )
    }

    /// returns true if this error requires immediate system shutdown
    pub fn is_critical(&self) -> bool {
        matches!(
            self,
            HftError::KillSwitchActivated { .. }
                | HftError::DailyLossLimitExceeded { .. }
                | HftError::Internal(_)
        )
    }
}

// implement conversions from common error types
impl From<tokio_tungstenite::tungstenite::Error> for HftError {
    fn from(err: tokio_tungstenite::tungstenite::Error) -> Self {
        HftError::WebSocketConnection(err.to_string())
    }
}

impl From<reqwest::Error> for HftError {
    fn from(err: reqwest::Error) -> Self {
        if let Some(status) = err.status() {
            HftError::RestApi {
                status: status.as_u16(),
                message: err.to_string(),
            }
        } else {
            HftError::RestApi {
                status: 0,
                message: err.to_string(),
            }
        }
    }
}

impl From<serde_json::Error> for HftError {
    fn from(err: serde_json::Error) -> Self {
        HftError::MessageParse(err.to_string())
    }
}

impl From<config::ConfigError> for HftError {
    fn from(err: config::ConfigError) -> Self {
        HftError::InvalidConfig {
            field: "unknown".to_string(),
            message: err.to_string(),
        }
    }
}

impl<T> From<tokio::sync::mpsc::error::SendError<T>> for HftError {
    fn from(_: tokio::sync::mpsc::error::SendError<T>) -> Self {
        HftError::ChannelClosed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_retryable() {
        assert!(HftError::WebSocketConnection("test".to_string()).is_retryable());
        assert!(HftError::RateLimited {
            retry_after_ms: 1000
        }
        .is_retryable());
        assert!(!HftError::KillSwitchActivated {
            reason: "test".to_string()
        }
        .is_retryable());
    }

    #[test]
    fn test_is_critical() {
        assert!(HftError::KillSwitchActivated {
            reason: "test".to_string()
        }
        .is_critical());
        assert!(!HftError::WebSocketConnection("test".to_string()).is_critical());
    }

    #[test]
    fn test_error_display() {
        let err = HftError::PositionLimitExceeded {
            current: rust_decimal_macros::dec!(1.5),
            limit: rust_decimal_macros::dec!(1.0),
        };
        assert!(err.to_string().contains("1.5"));
        assert!(err.to_string().contains("1.0"));
    }
}
