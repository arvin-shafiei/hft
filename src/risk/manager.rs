//! risk management components for protecting capital
//!
//! this module provides multiple layers of risk controls:
//! - position limits to cap exposure per asset
//! - daily loss limits to prevent catastrophic drawdowns
//! - kill switch for emergency shutdown
//! - data freshness checks to avoid trading on stale data
//! - rate limiting to prevent api bans
//!
//! # example
//!
//! ```ignore
//! let mut risk_manager = RiskManager::new(config);
//!
//! // before placing an order
//! if let Err(e) = risk_manager.check_order(&order) {
//!     error!("Order rejected: {}", e);
//!     return;
//! }
//!
//! // after a trade
//! risk_manager.record_fill(&order_result);
//!
//! // check system health
//! if !risk_manager.is_healthy() {
//!     risk_manager.activate_kill_switch("System unhealthy");
//! }
//! ```

use parking_lot::{Mutex, RwLock};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

use crate::exchange::traits::{Exchange, Order, OrderResult, Side};
use crate::utils::error::{HftError, Result};

/// Trait for implementing risk checks
pub trait RiskCheck: Send + Sync {
    /// Check if an order passes this risk control
    fn check_order(&self, order: &Order) -> Result<()>;

    /// Get the name of this risk check for logging
    fn name(&self) -> &'static str;
}

// =============================================================================
// Position Manager
// =============================================================================

/// Tracks positions across all assets and enforces position limits.
#[derive(Debug)]
pub struct PositionManager {
    /// Current positions by asset
    positions: RwLock<HashMap<String, Decimal>>,
    /// Maximum position per asset
    max_position_per_asset: Decimal,
    /// Maximum total position value (in quote currency)
    max_total_position: Decimal,
}

impl PositionManager {
    /// Create a new position manager
    pub fn new(max_position_per_asset: Decimal, max_total_position: Decimal) -> Self {
        Self {
            positions: RwLock::new(HashMap::new()),
            max_position_per_asset,
            max_total_position,
        }
    }

    /// Get current position for an asset
    pub fn get_position(&self, asset: &str) -> Decimal {
        self.positions
            .read()
            .get(asset)
            .copied()
            .unwrap_or(Decimal::ZERO)
    }

    /// Get all current positions
    pub fn get_all_positions(&self) -> HashMap<String, Decimal> {
        self.positions.read().clone()
    }

    /// Update position after a fill
    pub fn update_position(&self, asset: &str, side: Side, quantity: Decimal) {
        let mut positions = self.positions.write();
        let current = positions.entry(asset.to_string()).or_insert(Decimal::ZERO);

        match side {
            Side::Buy => *current += quantity,
            Side::Sell => *current -= quantity,
        }

        info!(
            "Position updated: {} = {} ({}{})",
            asset,
            current,
            if matches!(side, Side::Buy) { "+" } else { "-" },
            quantity
        );
    }

    /// Set position directly (for initialization/reconciliation)
    pub fn set_position(&self, asset: &str, quantity: Decimal) {
        self.positions.write().insert(asset.to_string(), quantity);
    }

    /// Clear all positions
    pub fn clear_positions(&self) {
        self.positions.write().clear();
    }

    /// Get total absolute position value
    pub fn total_position(&self) -> Decimal {
        self.positions.read().values().map(|v| v.abs()).sum()
    }

    /// Check if a new order would exceed position limits
    fn would_exceed_limit(&self, asset: &str, side: Side, quantity: Decimal) -> Option<HftError> {
        let current = self.get_position(asset);
        let new_position = match side {
            Side::Buy => current + quantity,
            Side::Sell => current - quantity,
        };

        // Check per-asset limit
        if new_position.abs() > self.max_position_per_asset {
            return Some(HftError::PositionLimitExceeded {
                current: new_position.abs(),
                limit: self.max_position_per_asset,
            });
        }

        // Check total position limit
        let total = self.total_position() + quantity;
        if total > self.max_total_position {
            return Some(HftError::PositionLimitExceeded {
                current: total,
                limit: self.max_total_position,
            });
        }

        None
    }
}

impl RiskCheck for PositionManager {
    fn check_order(&self, order: &Order) -> Result<()> {
        // Extract base asset from symbol (e.g., "BTCUSDT" -> "BTC")
        let asset = extract_base_asset(&order.symbol);

        if let Some(err) = self.would_exceed_limit(&asset, order.side, order.quantity) {
            Err(err)
        } else {
            Ok(())
        }
    }

    fn name(&self) -> &'static str {
        "PositionManager"
    }
}

// =============================================================================
// Daily Loss Tracker
// =============================================================================

/// Tracks daily P&L and enforces loss limits.
#[derive(Debug)]
pub struct DailyLossTracker {
    /// Current daily P&L
    daily_pnl: RwLock<Decimal>,
    /// Maximum allowed daily loss (as positive number)
    max_daily_loss: Decimal,
    /// Date of current tracking period (YYYYMMDD)
    current_date: RwLock<u32>,
}

impl DailyLossTracker {
    /// Create a new daily loss tracker
    pub fn new(max_daily_loss: Decimal) -> Self {
        Self {
            daily_pnl: RwLock::new(Decimal::ZERO),
            max_daily_loss,
            current_date: RwLock::new(current_date()),
        }
    }

    /// Get current daily P&L
    pub fn daily_pnl(&self) -> Decimal {
        self.maybe_reset();
        *self.daily_pnl.read()
    }

    /// Record a realized P&L amount
    pub fn record_pnl(&self, pnl: Decimal) {
        self.maybe_reset();
        let mut current = self.daily_pnl.write();
        *current += pnl;
        info!("Daily P&L updated: {} (total: {})", pnl, *current);

        if *current < -self.max_daily_loss {
            error!(
                "⚠️ DAILY LOSS LIMIT EXCEEDED: {} (limit: -{})",
                *current, self.max_daily_loss
            );
        }
    }

    /// Check if loss limit is exceeded
    pub fn is_limit_exceeded(&self) -> bool {
        self.maybe_reset();
        *self.daily_pnl.read() < -self.max_daily_loss
    }

    /// Reset P&L for a new day if needed
    fn maybe_reset(&self) {
        let today = current_date();
        let mut date = self.current_date.write();
        if *date != today {
            info!(
                "New trading day detected, resetting daily P&L (was: {})",
                *self.daily_pnl.read()
            );
            *self.daily_pnl.write() = Decimal::ZERO;
            *date = today;
        }
    }

    /// Get remaining loss budget
    pub fn remaining_budget(&self) -> Decimal {
        self.maybe_reset();
        self.max_daily_loss + *self.daily_pnl.read()
    }
}

impl RiskCheck for DailyLossTracker {
    fn check_order(&self, _order: &Order) -> Result<()> {
        if self.is_limit_exceeded() {
            Err(HftError::DailyLossLimitExceeded {
                loss: self.daily_pnl().abs(),
                limit: self.max_daily_loss,
            })
        } else {
            Ok(())
        }
    }

    fn name(&self) -> &'static str {
        "DailyLossTracker"
    }
}

// =============================================================================
// Kill Switch
// =============================================================================

/// Emergency stop mechanism for immediate trading halt.
#[derive(Debug)]
pub struct KillSwitch {
    /// Whether the kill switch is active
    active: AtomicBool,
    /// Reason for activation
    reason: RwLock<Option<String>>,
    /// Time of activation
    activated_at: RwLock<Option<Instant>>,
}

impl KillSwitch {
    /// Create a new kill switch (inactive by default)
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            reason: RwLock::new(None),
            activated_at: RwLock::new(None),
        }
    }

    /// Activate the kill switch
    pub fn activate(&self, reason: impl Into<String>) {
        let reason = reason.into();
        error!("🚨 KILL SWITCH ACTIVATED: {}", reason);
        self.active.store(true, Ordering::SeqCst);
        *self.reason.write() = Some(reason);
        *self.activated_at.write() = Some(Instant::now());
    }

    /// Deactivate the kill switch (use with caution!)
    pub fn deactivate(&self) {
        warn!("Kill switch deactivated - trading will resume");
        self.active.store(false, Ordering::SeqCst);
        *self.reason.write() = None;
        *self.activated_at.write() = None;
    }

    /// Check if kill switch is active
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    /// Get the reason for activation
    pub fn reason(&self) -> Option<String> {
        self.reason.read().clone()
    }

    /// Get time since activation
    pub fn time_since_activation(&self) -> Option<Duration> {
        self.activated_at.read().map(|t| t.elapsed())
    }
}

impl Default for KillSwitch {
    fn default() -> Self {
        Self::new()
    }
}

impl RiskCheck for KillSwitch {
    fn check_order(&self, _order: &Order) -> Result<()> {
        if self.is_active() {
            Err(HftError::KillSwitchActivated {
                reason: self.reason().unwrap_or_else(|| "Unknown".to_string()),
            })
        } else {
            Ok(())
        }
    }

    fn name(&self) -> &'static str {
        "KillSwitch"
    }
}

// =============================================================================
// Data Freshness Checker
// =============================================================================

/// Tracks data freshness and rejects orders on stale data.
#[derive(Debug)]
pub struct DataFreshnessChecker {
    /// Last update time per exchange/symbol
    last_updates: RwLock<HashMap<(Exchange, String), Instant>>,
    /// Maximum allowed data age
    max_age: Duration,
}

impl DataFreshnessChecker {
    /// Create a new freshness checker
    pub fn new(max_age_ms: u64) -> Self {
        Self {
            last_updates: RwLock::new(HashMap::new()),
            max_age: Duration::from_millis(max_age_ms),
        }
    }

    /// Record a data update
    pub fn record_update(&self, exchange: Exchange, symbol: &str) {
        self.last_updates
            .write()
            .insert((exchange, symbol.to_string()), Instant::now());
    }

    /// Check if data is fresh
    pub fn is_fresh(&self, exchange: Exchange, symbol: &str) -> bool {
        if let Some(last_update) = self
            .last_updates
            .read()
            .get(&(exchange, symbol.to_string()))
        {
            last_update.elapsed() < self.max_age
        } else {
            false // No data received yet
        }
    }

    /// Get age of data in milliseconds
    pub fn data_age_ms(&self, exchange: Exchange, symbol: &str) -> Option<u64> {
        self.last_updates
            .read()
            .get(&(exchange, symbol.to_string()))
            .map(|t| t.elapsed().as_millis() as u64)
    }

    /// Clear all freshness data
    pub fn clear(&self) {
        self.last_updates.write().clear();
    }
}

impl RiskCheck for DataFreshnessChecker {
    fn check_order(&self, order: &Order) -> Result<()> {
        if self.is_fresh(order.exchange, &order.symbol) {
            Ok(())
        } else {
            Err(HftError::StaleData {
                age_ms: self
                    .data_age_ms(order.exchange, &order.symbol)
                    .unwrap_or(u64::MAX),
            })
        }
    }

    fn name(&self) -> &'static str {
        "DataFreshnessChecker"
    }
}

// =============================================================================
// Rate Limiter
// =============================================================================

/// Limits order submission rate to prevent API bans.
#[derive(Debug)]
pub struct RateLimiter {
    /// Order timestamps (circular buffer approach)
    order_times: Mutex<Vec<Instant>>,
    /// Maximum orders per second
    max_per_second: f64,
    /// Time window for rate calculation
    window: Duration,
}

impl RateLimiter {
    /// Create a new rate limiter
    pub fn new(max_per_second: f64) -> Self {
        Self {
            order_times: Mutex::new(Vec::with_capacity(100)),
            max_per_second,
            window: Duration::from_secs(1),
        }
    }

    /// Record an order submission
    pub fn record_order(&self) {
        let mut times = self.order_times.lock();
        let now = Instant::now();

        // Remove old entries
        times.retain(|t| now.duration_since(*t) < self.window);
        times.push(now);
    }

    /// Get current rate (orders per second)
    pub fn current_rate(&self) -> f64 {
        let times = self.order_times.lock();
        let now = Instant::now();

        let recent_count = times
            .iter()
            .filter(|t| now.duration_since(**t) < self.window)
            .count();

        recent_count as f64
    }

    /// Check if we can place another order
    pub fn can_place_order(&self) -> bool {
        self.current_rate() < self.max_per_second
    }
}

impl RiskCheck for RateLimiter {
    fn check_order(&self, _order: &Order) -> Result<()> {
        let rate = self.current_rate();
        if rate >= self.max_per_second {
            Err(HftError::OrderRateLimitExceeded {
                orders_per_second: rate,
                limit: self.max_per_second,
            })
        } else {
            Ok(())
        }
    }

    fn name(&self) -> &'static str {
        "RateLimiter"
    }
}

// =============================================================================
// Composite Risk Manager
// =============================================================================

/// Composite risk manager that runs all risk checks.
pub struct RiskManager {
    /// Position manager
    pub position_manager: Arc<PositionManager>,
    /// Daily loss tracker
    pub loss_tracker: Arc<DailyLossTracker>,
    /// Kill switch
    pub kill_switch: Arc<KillSwitch>,
    /// Data freshness checker
    pub freshness_checker: Arc<DataFreshnessChecker>,
    /// Rate limiter
    pub rate_limiter: Arc<RateLimiter>,
    /// Whether to enforce checks (can be disabled for paper trading)
    enforce_checks: bool,
}

impl RiskManager {
    /// Create a new risk manager with all components
    pub fn new(
        max_position_per_asset: Decimal,
        max_total_position: Decimal,
        max_daily_loss: Decimal,
        max_data_age_ms: u64,
        max_orders_per_second: f64,
    ) -> Self {
        Self {
            position_manager: Arc::new(PositionManager::new(
                max_position_per_asset,
                max_total_position,
            )),
            loss_tracker: Arc::new(DailyLossTracker::new(max_daily_loss)),
            kill_switch: Arc::new(KillSwitch::new()),
            freshness_checker: Arc::new(DataFreshnessChecker::new(max_data_age_ms)),
            rate_limiter: Arc::new(RateLimiter::new(max_orders_per_second)),
            enforce_checks: true,
        }
    }

    /// Create a risk manager for paper trading (relaxed limits)
    pub fn paper_trading() -> Self {
        Self::new(
            dec!(1000000),  // 1M position limit
            dec!(10000000), // 10M total position
            dec!(1000000),  // 1M daily loss limit
            60000,          // 60 second data age
            100.0,          // 100 orders/sec
        )
    }

    /// Set whether to enforce risk checks
    pub fn set_enforce(&mut self, enforce: bool) {
        self.enforce_checks = enforce;
        if !enforce {
            warn!("⚠️ Risk checks DISABLED - use with caution!");
        }
    }

    /// Check all risk controls before placing an order
    pub fn check_order(&self, order: &Order) -> Result<()> {
        if !self.enforce_checks {
            return Ok(());
        }

        // Run all risk checks
        let checks: Vec<&dyn RiskCheck> = vec![
            self.kill_switch.as_ref(),
            self.position_manager.as_ref(),
            self.loss_tracker.as_ref(),
            self.freshness_checker.as_ref(),
            self.rate_limiter.as_ref(),
        ];

        for check in checks {
            if let Err(e) = check.check_order(order) {
                warn!("Risk check '{}' rejected order: {}", check.name(), e);
                return Err(e);
            }
        }

        Ok(())
    }

    /// Record an order submission (for rate limiting)
    pub fn record_order(&self) {
        self.rate_limiter.record_order();
    }

    /// Record a fill and update positions
    pub fn record_fill(&self, order: &Order, result: &OrderResult) {
        // Extract base asset from symbol
        let asset = extract_base_asset(&order.symbol);

        // Update position
        self.position_manager
            .update_position(&asset, order.side, result.filled_quantity);
    }

    /// Record P&L from a completed trade
    pub fn record_pnl(&self, pnl: Decimal) {
        self.loss_tracker.record_pnl(pnl);
    }

    /// Record a market data update
    pub fn record_data_update(&self, exchange: Exchange, symbol: &str) {
        self.freshness_checker.record_update(exchange, symbol);
    }

    /// Activate kill switch
    pub fn activate_kill_switch(&self, reason: impl Into<String>) {
        self.kill_switch.activate(reason);
    }

    /// Check overall system health
    pub fn is_healthy(&self) -> bool {
        !self.kill_switch.is_active() && !self.loss_tracker.is_limit_exceeded()
    }

    /// Get a status summary
    pub fn status_summary(&self) -> RiskStatus {
        RiskStatus {
            kill_switch_active: self.kill_switch.is_active(),
            kill_switch_reason: self.kill_switch.reason(),
            daily_pnl: self.loss_tracker.daily_pnl(),
            remaining_loss_budget: self.loss_tracker.remaining_budget(),
            positions: self.position_manager.get_all_positions(),
            total_position: self.position_manager.total_position(),
            current_order_rate: self.rate_limiter.current_rate(),
            is_healthy: self.is_healthy(),
        }
    }
}

/// Risk status summary
#[derive(Debug, Clone)]
pub struct RiskStatus {
    pub kill_switch_active: bool,
    pub kill_switch_reason: Option<String>,
    pub daily_pnl: Decimal,
    pub remaining_loss_budget: Decimal,
    pub positions: HashMap<String, Decimal>,
    pub total_position: Decimal,
    pub current_order_rate: f64,
    pub is_healthy: bool,
}

// =============================================================================
// Helper Functions
// =============================================================================

/// Extract base asset from a trading pair symbol
fn extract_base_asset(symbol: &str) -> String {
    // Handle common quote currencies
    for quote in &["USDT", "USDC", "BUSD", "USD", "EUR", "BTC", "ETH"] {
        if let Some(base) = symbol.strip_suffix(quote) {
            return base.to_string();
        }
    }
    // Fallback: assume 3-character base
    if symbol.len() > 3 {
        symbol[..symbol.len() - 3].to_string()
    } else {
        symbol.to_string()
    }
}

/// Get current date as YYYYMMDD integer
fn current_date() -> u32 {
    let now = chrono::Utc::now();
    (now.format("%Y%m%d").to_string()).parse().unwrap_or(0)
}

// =============================================================================
// Tests
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_position_manager() {
        let pm = PositionManager::new(dec!(10), dec!(100));

        pm.update_position("BTC", Side::Buy, dec!(5));
        assert_eq!(pm.get_position("BTC"), dec!(5));

        pm.update_position("BTC", Side::Sell, dec!(2));
        assert_eq!(pm.get_position("BTC"), dec!(3));

        // Should not exceed limit
        assert!(pm.would_exceed_limit("BTC", Side::Buy, dec!(8)).is_some());
    }

    #[test]
    fn test_daily_loss_tracker() {
        let tracker = DailyLossTracker::new(dec!(100));

        tracker.record_pnl(dec!(50));
        assert_eq!(tracker.daily_pnl(), dec!(50));

        tracker.record_pnl(dec!(-200));
        assert_eq!(tracker.daily_pnl(), dec!(-150));
        assert!(tracker.is_limit_exceeded());
    }

    #[test]
    fn test_kill_switch() {
        let ks = KillSwitch::new();

        assert!(!ks.is_active());

        ks.activate("Test activation");
        assert!(ks.is_active());
        assert_eq!(ks.reason(), Some("Test activation".to_string()));

        ks.deactivate();
        assert!(!ks.is_active());
    }

    #[test]
    fn test_rate_limiter() {
        let limiter = RateLimiter::new(10.0);

        for _ in 0..5 {
            limiter.record_order();
        }

        assert!(limiter.current_rate() <= 5.0);
        assert!(limiter.can_place_order());
    }

    #[test]
    fn test_extract_base_asset() {
        assert_eq!(extract_base_asset("BTCUSDT"), "BTC");
        assert_eq!(extract_base_asset("ETHUSDC"), "ETH");
        assert_eq!(extract_base_asset("XRPBUSD"), "XRP");
        assert_eq!(extract_base_asset("SOLUSD"), "SOL");
    }

    #[test]
    fn test_risk_manager_integration() {
        let rm = RiskManager::paper_trading();

        // Record some data updates
        rm.record_data_update(Exchange::Binance, "BTCUSDT");

        // Create a test order
        let order = Order::market(Exchange::Binance, "BTCUSDT", Side::Buy, dec!(0.1));

        // Should pass all checks
        assert!(rm.check_order(&order).is_ok());

        // Activate kill switch
        rm.activate_kill_switch("Test");
        assert!(rm.check_order(&order).is_err());
    }
}
