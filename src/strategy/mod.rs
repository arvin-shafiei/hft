//! trading strategy modules
//!
//! contains implementations of various trading strategies:
//! - cross-exchange arbitrage detection
//! - ML-enhanced arbitrage with XGBoost predictions
//! - signal generation and management

pub mod arbitrage;
pub mod ml_enhanced;
pub mod signals;

pub use arbitrage::{ArbitrageDetector, ArbitrageOpportunity};
pub use ml_enhanced::{EnhancedOpportunity, MlArbitrageConfig, MlEnhancedArbitrage};
pub use signals::{Signal, SignalStrength};
