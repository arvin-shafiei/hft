//! risk management module
//!
//! provides safety controls to protect against catastrophic losses:
//! - position limits
//! - daily loss limits
//! - kill switch (emergency stop)
//! - stale data detection
//! - order rate limiting
//!
//! ## usage
//!
//! ```ignore
//! let risk_manager = RiskManager::new(config);
//!
//! // before placing an order
//! if let Err(e) = risk_manager.check_order(&order) {
//!     error!("Order rejected by risk manager: {}", e);
//!     return;
//! }
//!
//! // after a trade fills
//! risk_manager.record_trade(&trade);
//!
//! // emergency shutdown
//! risk_manager.activate_kill_switch("Manual activation");
//! ```

mod manager;

pub use manager::{
    DailyLossTracker, DataFreshnessChecker, KillSwitch, PositionManager, RateLimiter, RiskCheck,
    RiskManager, RiskStatus,
};
