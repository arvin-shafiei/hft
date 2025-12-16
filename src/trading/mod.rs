//! Trading module
//!
//! Contains trading mode implementations:
//! - Paper trading: Simulation with real market data
//! - Live trading: Real order execution
//! - Arbitrage helpers: Opportunity detection and execution

pub mod arbitrage;
pub mod live;
pub mod paper;

pub use live::run_live_trading;
pub use paper::run_paper_trading_demo;

#[cfg(feature = "ml")]
pub use arbitrage::check_and_execute_arbitrage_ml;
#[cfg(not(feature = "ml"))]
pub use arbitrage::check_and_execute_arbitrage;
