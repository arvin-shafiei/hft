//! Feature extraction from orderbook and market data
//!
//! Extracts the ~20 features needed for XGBoost prediction:
//! - Price movements (deltas, returns)
//! - Orderbook imbalance (bid/ask ratio)
//! - Volume metrics
//! - Spread dynamics
//! - Volatility measures
//! - Time-based features

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal_macros::dec;
use std::collections::VecDeque;

use crate::exchange::traits::Exchange;
use crate::orderbook::Orderbook;

/// Maximum history length for rolling calculations
const MAX_HISTORY_LEN: usize = 100;

/// A snapshot of orderbook state for feature extraction
#[derive(Debug, Clone)]
pub struct OrderbookSnapshot {
    /// Exchange this snapshot is from
    pub exchange: Exchange,
    /// Mid price at snapshot time
    pub mid_price: Decimal,
    /// Best bid price
    pub best_bid: Decimal,
    /// Best ask price
    pub best_ask: Decimal,
    /// Best bid quantity
    pub bid_qty: Decimal,
    /// Best ask quantity
    pub ask_qty: Decimal,
    /// Total bid depth (top 5 levels)
    pub bid_depth: Decimal,
    /// Total ask depth (top 5 levels)
    pub ask_depth: Decimal,
    /// Spread in basis points
    pub spread_bps: Decimal,
    /// Timestamp (unix ms)
    pub timestamp: i64,
}

impl OrderbookSnapshot {
    /// Create a snapshot from an orderbook
    pub fn from_orderbook(exchange: Exchange, book: &Orderbook) -> Option<Self> {
        let best_bid = book.best_bid_uncached()?;
        let best_ask = book.best_ask_uncached()?;

        let mid_price = (best_bid.price + best_ask.price) / dec!(2);
        let spread = best_ask.price - best_bid.price;
        let spread_bps = if mid_price.is_zero() {
            Decimal::ZERO
        } else {
            (spread / mid_price) * dec!(10000)
        };

        // Get depth for top 5 levels
        let bid_depth: Decimal = book.top_bids(5).iter().map(|l| l.quantity).sum();
        let ask_depth: Decimal = book.top_asks(5).iter().map(|l| l.quantity).sum();

        Some(Self {
            exchange,
            mid_price,
            best_bid: best_bid.price,
            best_ask: best_ask.price,
            bid_qty: best_bid.quantity,
            ask_qty: best_ask.quantity,
            bid_depth,
            ask_depth,
            spread_bps,
            timestamp: book.last_update_time,
        })
    }

    /// Calculate orderbook imbalance (bid_depth - ask_depth) / (bid_depth + ask_depth)
    /// Returns value in [-1, 1], positive = more bids (bullish), negative = more asks (bearish)
    pub fn imbalance(&self) -> Decimal {
        let total = self.bid_depth + self.ask_depth;
        if total.is_zero() {
            return Decimal::ZERO;
        }
        (self.bid_depth - self.ask_depth) / total
    }
}

/// Rolling history of orderbook snapshots for feature calculation
#[derive(Debug)]
pub struct OrderbookHistory {
    /// Exchange this history is for
    pub exchange: Exchange,
    /// Historical snapshots (newest first)
    snapshots: VecDeque<OrderbookSnapshot>,
    /// Maximum history length
    max_len: usize,
}

impl OrderbookHistory {
    /// Create a new history tracker
    pub fn new(exchange: Exchange) -> Self {
        Self {
            exchange,
            snapshots: VecDeque::with_capacity(MAX_HISTORY_LEN),
            max_len: MAX_HISTORY_LEN,
        }
    }

    /// Add a new snapshot
    pub fn push(&mut self, snapshot: OrderbookSnapshot) {
        if self.snapshots.len() >= self.max_len {
            self.snapshots.pop_back();
        }
        self.snapshots.push_front(snapshot);
    }

    /// Get the most recent snapshot
    pub fn latest(&self) -> Option<&OrderbookSnapshot> {
        self.snapshots.front()
    }

    /// Get snapshot from N updates ago
    pub fn get(&self, index: usize) -> Option<&OrderbookSnapshot> {
        self.snapshots.get(index)
    }

    /// Number of snapshots in history
    pub fn len(&self) -> usize {
        self.snapshots.len()
    }

    /// Check if history is empty
    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }

    /// Calculate price return over last N snapshots
    pub fn price_return(&self, lookback: usize) -> Option<Decimal> {
        if self.snapshots.len() <= lookback {
            return None;
        }
        let current = self.snapshots.front()?.mid_price;
        let past = self.snapshots.get(lookback)?.mid_price;
        if past.is_zero() {
            return None;
        }
        Some((current - past) / past)
    }

    /// Calculate volatility (std dev of returns) over last N snapshots
    pub fn volatility(&self, lookback: usize) -> Option<Decimal> {
        if self.snapshots.len() < lookback + 1 {
            return None;
        }

        // Calculate returns
        let mut returns = Vec::with_capacity(lookback);
        for i in 0..lookback {
            let current = self.snapshots.get(i)?.mid_price;
            let prev = self.snapshots.get(i + 1)?.mid_price;
            if !prev.is_zero() {
                returns.push((current - prev) / prev);
            }
        }

        if returns.is_empty() {
            return None;
        }

        // Calculate mean
        let n = Decimal::from(returns.len() as i64);
        let sum: Decimal = returns.iter().copied().sum();
        let mean = sum / n;

        // Calculate variance
        let variance: Decimal = returns
            .iter()
            .map(|r| (*r - mean) * (*r - mean))
            .sum::<Decimal>()
            / n;

        // Return standard deviation (approximate sqrt using Newton-Raphson)
        Some(decimal_sqrt(variance))
    }

    /// Calculate average imbalance over last N snapshots
    pub fn avg_imbalance(&self, lookback: usize) -> Option<Decimal> {
        if self.snapshots.len() < lookback {
            return None;
        }

        let sum: Decimal = self
            .snapshots
            .iter()
            .take(lookback)
            .map(|s| s.imbalance())
            .sum();

        Some(sum / Decimal::from(lookback as i64))
    }

    /// Calculate average spread over last N snapshots
    pub fn avg_spread_bps(&self, lookback: usize) -> Option<Decimal> {
        if self.snapshots.len() < lookback {
            return None;
        }

        let sum: Decimal = self
            .snapshots
            .iter()
            .take(lookback)
            .map(|s| s.spread_bps)
            .sum();

        Some(sum / Decimal::from(lookback as i64))
    }

    /// Get price momentum (sign of recent price changes)
    /// Returns count of positive changes minus negative changes, normalized to [-1, 1]
    pub fn momentum(&self, lookback: usize) -> Option<Decimal> {
        if self.snapshots.len() < lookback + 1 {
            return None;
        }

        let mut up_count = 0i32;
        let mut down_count = 0i32;

        for i in 0..lookback {
            let current = self.snapshots.get(i)?.mid_price;
            let prev = self.snapshots.get(i + 1)?.mid_price;
            if current > prev {
                up_count += 1;
            } else if current < prev {
                down_count += 1;
            }
        }

        let total = up_count + down_count;
        if total == 0 {
            return Some(Decimal::ZERO);
        }

        Some(Decimal::from(up_count - down_count) / Decimal::from(total))
    }
}

/// Complete feature set for ML prediction
#[derive(Debug, Clone)]
pub struct MarketFeatures {
    // === Exchange A (leader) features ===
    /// Price return over last 10 ticks
    pub leader_return_10: f32,
    /// Price return over last 50 ticks
    pub leader_return_50: f32,
    /// Current orderbook imbalance
    pub leader_imbalance: f32,
    /// Average imbalance over last 20 ticks
    pub leader_avg_imbalance: f32,
    /// Current spread in bps
    pub leader_spread_bps: f32,
    /// Average spread over last 20 ticks
    pub leader_avg_spread: f32,
    /// Volatility (std of returns, last 20 ticks)
    pub leader_volatility: f32,
    /// Price momentum
    pub leader_momentum: f32,
    /// Bid depth (top 5 levels)
    pub leader_bid_depth: f32,
    /// Ask depth (top 5 levels)
    pub leader_ask_depth: f32,

    // === Exchange B (follower) features ===
    /// Price return over last 10 ticks
    pub follower_return_10: f32,
    /// Price return over last 50 ticks
    pub follower_return_50: f32,
    /// Current orderbook imbalance
    pub follower_imbalance: f32,
    /// Average imbalance over last 20 ticks
    pub follower_avg_imbalance: f32,
    /// Current spread in bps
    pub follower_spread_bps: f32,
    /// Volatility
    pub follower_volatility: f32,

    // === Cross-exchange features ===
    /// Price difference (leader - follower) in bps
    pub price_diff_bps: f32,
    /// Spread between best prices across exchanges
    pub cross_spread_bps: f32,
    /// Time since last follower update (ms)
    pub follower_staleness_ms: f32,

    // === Temporal features ===
    /// Hour of day (0-23), normalized to [0, 1]
    pub hour_normalized: f32,
    /// Day of week (0-6), normalized to [0, 1]
    pub day_normalized: f32,
}

impl MarketFeatures {
    /// Convert to f32 array for XGBoost input
    pub fn to_array(&self) -> [f32; 22] {
        [
            self.leader_return_10,
            self.leader_return_50,
            self.leader_imbalance,
            self.leader_avg_imbalance,
            self.leader_spread_bps,
            self.leader_avg_spread,
            self.leader_volatility,
            self.leader_momentum,
            self.leader_bid_depth,
            self.leader_ask_depth,
            self.follower_return_10,
            self.follower_return_50,
            self.follower_imbalance,
            self.follower_avg_imbalance,
            self.follower_spread_bps,
            self.follower_volatility,
            self.price_diff_bps,
            self.cross_spread_bps,
            self.follower_staleness_ms,
            self.hour_normalized,
            self.day_normalized,
            0.0, // Padding for alignment
        ]
    }

    /// Get feature names for model training/debugging
    pub fn feature_names() -> &'static [&'static str] {
        &[
            "leader_return_10",
            "leader_return_50",
            "leader_imbalance",
            "leader_avg_imbalance",
            "leader_spread_bps",
            "leader_avg_spread",
            "leader_volatility",
            "leader_momentum",
            "leader_bid_depth",
            "leader_ask_depth",
            "follower_return_10",
            "follower_return_50",
            "follower_imbalance",
            "follower_avg_imbalance",
            "follower_spread_bps",
            "follower_volatility",
            "price_diff_bps",
            "cross_spread_bps",
            "follower_staleness_ms",
            "hour_normalized",
            "day_normalized",
        ]
    }
}

impl Default for MarketFeatures {
    fn default() -> Self {
        Self {
            leader_return_10: 0.0,
            leader_return_50: 0.0,
            leader_imbalance: 0.0,
            leader_avg_imbalance: 0.0,
            leader_spread_bps: 0.0,
            leader_avg_spread: 0.0,
            leader_volatility: 0.0,
            leader_momentum: 0.0,
            leader_bid_depth: 0.0,
            leader_ask_depth: 0.0,
            follower_return_10: 0.0,
            follower_return_50: 0.0,
            follower_imbalance: 0.0,
            follower_avg_imbalance: 0.0,
            follower_spread_bps: 0.0,
            follower_volatility: 0.0,
            price_diff_bps: 0.0,
            cross_spread_bps: 0.0,
            follower_staleness_ms: 0.0,
            hour_normalized: 0.0,
            day_normalized: 0.0,
        }
    }
}

/// Feature extractor for ML predictions
pub struct FeatureExtractor;

impl FeatureExtractor {
    /// Extract features from current orderbook state and history
    ///
    /// # Arguments
    /// * `leader` - The exchange that moved first (typically has fresher data)
    /// * `leader_history` - Historical snapshots for leader exchange
    /// * `follower` - The exchange we expect to follow
    /// * `follower_history` - Historical snapshots for follower exchange
    pub fn extract(
        leader: &OrderbookSnapshot,
        leader_history: &OrderbookHistory,
        follower: &OrderbookSnapshot,
        follower_history: &OrderbookHistory,
    ) -> MarketFeatures {
        let now = chrono::Utc::now();
        let hour = now.format("%H").to_string().parse::<f32>().unwrap_or(12.0);
        let day = now.format("%u").to_string().parse::<f32>().unwrap_or(3.0) - 1.0; // 1-7 -> 0-6

        // Calculate cross-exchange features
        let price_diff_bps = if !follower.mid_price.is_zero() {
            ((leader.mid_price - follower.mid_price) / follower.mid_price * dec!(10000))
                .to_f32()
                .unwrap_or(0.0)
        } else {
            0.0
        };

        // Cross-exchange spread: best case arbitrage opportunity
        // Buy at follower ask, sell at leader bid (if leader > follower)
        let cross_spread = leader.best_bid - follower.best_ask;
        let cross_spread_bps = if !follower.mid_price.is_zero() {
            (cross_spread / follower.mid_price * dec!(10000))
                .to_f32()
                .unwrap_or(0.0)
        } else {
            0.0
        };

        // Calculate staleness
        let follower_staleness_ms = (leader.timestamp - follower.timestamp).max(0) as f32;

        MarketFeatures {
            // Leader features
            leader_return_10: leader_history
                .price_return(10)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            leader_return_50: leader_history
                .price_return(50)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            leader_imbalance: leader.imbalance().to_f32().unwrap_or(0.0),
            leader_avg_imbalance: leader_history
                .avg_imbalance(20)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            leader_spread_bps: leader.spread_bps.to_f32().unwrap_or(0.0),
            leader_avg_spread: leader_history
                .avg_spread_bps(20)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            leader_volatility: leader_history
                .volatility(20)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            leader_momentum: leader_history
                .momentum(20)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            leader_bid_depth: leader.bid_depth.to_f32().unwrap_or(0.0),
            leader_ask_depth: leader.ask_depth.to_f32().unwrap_or(0.0),

            // Follower features
            follower_return_10: follower_history
                .price_return(10)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            follower_return_50: follower_history
                .price_return(50)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            follower_imbalance: follower.imbalance().to_f32().unwrap_or(0.0),
            follower_avg_imbalance: follower_history
                .avg_imbalance(20)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),
            follower_spread_bps: follower.spread_bps.to_f32().unwrap_or(0.0),
            follower_volatility: follower_history
                .volatility(20)
                .and_then(|d| d.to_f32())
                .unwrap_or(0.0),

            // Cross-exchange features
            price_diff_bps,
            cross_spread_bps,
            follower_staleness_ms,

            // Temporal features
            hour_normalized: hour / 24.0,
            day_normalized: day / 6.0,
        }
    }

    /// Extract features from raw orderbooks (convenience method)
    pub fn extract_from_books(
        leader_exchange: Exchange,
        leader_book: &Orderbook,
        leader_history: &OrderbookHistory,
        follower_exchange: Exchange,
        follower_book: &Orderbook,
        follower_history: &OrderbookHistory,
    ) -> Option<MarketFeatures> {
        let leader_snapshot = OrderbookSnapshot::from_orderbook(leader_exchange, leader_book)?;
        let follower_snapshot = OrderbookSnapshot::from_orderbook(follower_exchange, follower_book)?;

        Some(Self::extract(
            &leader_snapshot,
            leader_history,
            &follower_snapshot,
            follower_history,
        ))
    }
}

/// Approximate square root for Decimal using Newton-Raphson method
fn decimal_sqrt(n: Decimal) -> Decimal {
    if n.is_zero() || n.is_sign_negative() {
        return Decimal::ZERO;
    }

    // Initial guess using f64
    let n_f64 = n.to_f64().unwrap_or(0.0);
    if n_f64 <= 0.0 {
        return Decimal::ZERO;
    }

    let mut x = Decimal::from_f64_retain(n_f64.sqrt()).unwrap_or(Decimal::ONE);

    // Newton-Raphson iterations
    for _ in 0..5 {
        if x.is_zero() {
            break;
        }
        x = (x + n / x) / dec!(2);
    }

    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_orderbook(symbol: &str, bid: Decimal, ask: Decimal) -> Orderbook {
        let mut book = Orderbook::new(symbol.to_string());
        book.update_bid(bid, dec!(1.0));
        book.update_ask(ask, dec!(1.0));
        book.set_update_info(1, chrono::Utc::now().timestamp_millis());
        book
    }

    #[test]
    fn test_orderbook_snapshot() {
        let book = create_test_orderbook("BTCUSDT", dec!(50000), dec!(50010));
        let snapshot = OrderbookSnapshot::from_orderbook(Exchange::Coinbase, &book).unwrap();

        assert_eq!(snapshot.best_bid, dec!(50000));
        assert_eq!(snapshot.best_ask, dec!(50010));
        assert_eq!(snapshot.mid_price, dec!(50005));
        assert!(snapshot.spread_bps > Decimal::ZERO);
    }

    #[test]
    fn test_orderbook_imbalance() {
        let mut book = Orderbook::new("BTCUSDT".to_string());
        // More bids than asks = bullish imbalance
        book.update_bid(dec!(50000), dec!(10.0));
        book.update_ask(dec!(50010), dec!(2.0));
        book.set_update_info(1, chrono::Utc::now().timestamp_millis());

        let snapshot = OrderbookSnapshot::from_orderbook(Exchange::Coinbase, &book).unwrap();
        let imbalance = snapshot.imbalance();

        // (10 - 2) / (10 + 2) = 8/12 = 0.666...
        assert!(imbalance > Decimal::ZERO);
        assert!(imbalance < Decimal::ONE);
    }

    #[test]
    fn test_orderbook_history() {
        let mut history = OrderbookHistory::new(Exchange::Coinbase);

        // Add snapshots with increasing prices
        for i in 0..20 {
            let price = dec!(50000) + Decimal::from(i * 10);
            let book = create_test_orderbook("BTCUSDT", price - dec!(5), price + dec!(5));
            if let Some(snapshot) = OrderbookSnapshot::from_orderbook(Exchange::Coinbase, &book) {
                history.push(snapshot);
            }
        }

        assert_eq!(history.len(), 20);

        // Price should have gone up, so return should be positive
        let return_10 = history.price_return(10).unwrap();
        assert!(return_10 > Decimal::ZERO);

        // Momentum should be positive (all up moves)
        let momentum = history.momentum(10).unwrap();
        assert!(momentum > Decimal::ZERO);
    }

    #[test]
    fn test_feature_extraction() {
        let mut leader_history = OrderbookHistory::new(Exchange::Coinbase);
        let mut follower_history = OrderbookHistory::new(Exchange::Kraken);

        // Populate some history
        for i in 0..30 {
            let price = dec!(50000) + Decimal::from(i * 5);
            let leader_book = create_test_orderbook("BTCUSDT", price - dec!(5), price + dec!(5));
            let follower_book = create_test_orderbook("BTCUSDT", price - dec!(10), price);

            if let Some(s) = OrderbookSnapshot::from_orderbook(Exchange::Coinbase, &leader_book) {
                leader_history.push(s);
            }
            if let Some(s) = OrderbookSnapshot::from_orderbook(Exchange::Kraken, &follower_book) {
                follower_history.push(s);
            }
        }

        let leader = leader_history.latest().unwrap().clone();
        let follower = follower_history.latest().unwrap().clone();

        let features = FeatureExtractor::extract(&leader, &leader_history, &follower, &follower_history);

        // Features should be populated
        let array = features.to_array();
        assert_eq!(array.len(), 22);
    }

    #[test]
    fn test_decimal_sqrt() {
        let result = decimal_sqrt(dec!(4));
        assert!((result - dec!(2)).abs() < dec!(0.0001));

        let result = decimal_sqrt(dec!(9));
        assert!((result - dec!(3)).abs() < dec!(0.0001));

        let result = decimal_sqrt(dec!(2));
        assert!((result - dec!(1.4142)).abs() < dec!(0.01));
    }

    #[test]
    fn test_feature_names() {
        let names = MarketFeatures::feature_names();
        assert_eq!(names.len(), 21);
        assert!(names.contains(&"leader_return_10"));
        assert!(names.contains(&"cross_spread_bps"));
    }
}

