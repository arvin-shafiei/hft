//! trading strategy modules
//!
//! contains implementations of various trading strategies:
//! - cross-exchange arbitrage detection
//! - signal generation and management

pub mod arbitrage;
pub mod signals;

pub use arbitrage::{ArbitrageDetector, ArbitrageOpportunity};
pub use signals::{Signal, SignalStrength};
