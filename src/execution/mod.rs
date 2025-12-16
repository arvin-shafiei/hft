//! order execution engine
//!
//! handles order submission, tracking, and fill management with support for:
//! - paper trading mode (simulated execution)
//! - concurrent multi-exchange order submission
//! - order timeout handling
//! - fill tracking and reconciliation
//!
//! # example
//!
//! ```ignore
//! let engine = ExecutionEngine::new(clients, risk_manager);
//!
//! // execute an arbitrage opportunity
//! let (buy_result, sell_result) = engine.execute_arbitrage(&opportunity).await?;
//!
//! // or execute a single order
//! let result = engine.execute_order(order).await?;
//! ```

pub mod engine;

pub use engine::{
    ExecutionEngine, ExecutionMode, ExecutionResult, OrderExecutor, PaperTradingEngine,
};
