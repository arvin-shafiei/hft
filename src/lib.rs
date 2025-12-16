//! # HFT Trading System
//!
//! high-frequency trading system for crypto arbitrage
//!
//! ## Architecture
//!
//! organized into these modules:
//!
//! - [`config`] - config loading and validation
//! - [`exchange`] - exchange integrations (binance, coinbase, kraken)
//! - [`orderbook`] - orderbook management and operations
//! - [`strategy`] - trading strategies (arbitrage detection)
//! - [`risk`] - risk management and safety controls
//! - [`execution`] - order execution engine
//! - [`utils`] - shared utilities (decimal handling, errors)
//!
//! ## example
//!
//! ```ignore
//! use hft::prelude::*;
//!
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     // load config
//!     let config = Settings::load()?;
//!     
//!     // initialize components
//!     let mut system = TradingSystem::new(config).await?;
//!     
//!     // run the trading loop
//!     system.run().await
//! }
//! ```

pub mod config;
pub mod exchange;
pub mod execution;
pub mod ml;
pub mod orderbook;
pub mod risk;
pub mod startup;
pub mod strategy;
pub mod trading;
pub mod utils;

/// prelude module for convenient imports
pub mod prelude {
    pub use crate::config::Settings;
    pub use crate::exchange::traits::{
        Exchange, ExchangeClient, Order, OrderResult, OrderStatus, OrderType, Side, Ticker,
    };
    pub use crate::execution::{
        ExecutionEngine, ExecutionMode, ExecutionResult, PaperTradingEngine,
    };
    pub use crate::ml::{
        FeatureExtractor, MarketFeatures, MlPredictor, OrderbookSnapshot, PredictorConfig,
    };
    pub use crate::orderbook::{Orderbook, OrderbookLevel};
    pub use crate::risk::{RiskManager, RiskStatus};
    pub use crate::strategy::arbitrage::{ArbitrageDetector, ArbitrageOpportunity};
    pub use crate::strategy::MlEnhancedArbitrage;
    pub use crate::utils::decimal::{Fee, Price, Quantity};
    pub use crate::utils::error::{HftError, Result};
}

/// re-export commonly used external types
pub use rust_decimal::Decimal;
pub use rust_decimal_macros::dec;
