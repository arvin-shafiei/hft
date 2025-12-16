//! ML-Enhanced Arbitrage Strategy
//!
//! Combines traditional arbitrage detection with XGBoost predictions for:
//! - Better timing (predict if opportunity will expand or close)
//! - Toxicity filtering (avoid trading against informed flow)
//! - Optimal execution (execute now vs wait)
//!
//! ## Architecture
//!
//! ```text
//! Orderbooks ─┬─> ArbitrageDetector ──> Opportunity
//!             │
//!             └─> FeatureExtractor ──> MlPredictor ──> Predictions
//!                                              │
//!                                              v
//!                              EnhancedOpportunity (opportunity + predictions)
//! ```

use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;
use std::sync::Arc;
use tracing::{debug, info};

use crate::exchange::traits::Exchange;
use crate::ml::{
    ExecutionTiming, FeatureExtractor, MarketFeatures, MlPredictor, OrderbookSnapshot,
    ToxicityScore,
};
use crate::ml::features::OrderbookHistory;
use crate::ml::models::MicrostructurePrediction;
use crate::orderbook::Orderbook;

use super::arbitrage::{ArbitrageDetector, ArbitrageOpportunity};

/// Enhanced arbitrage opportunity with ML predictions
#[derive(Debug, Clone)]
pub struct EnhancedOpportunity {
    /// The underlying arbitrage opportunity
    pub opportunity: ArbitrageOpportunity,
    /// Microstructure prediction: will the spread close?
    pub microstructure: MicrostructurePrediction,
    /// Toxicity score: is this informed flow?
    pub toxicity: ToxicityScore,
    /// Execution timing: execute now or wait?
    pub timing: ExecutionTiming,
    /// Adjusted profit estimate accounting for ML predictions
    pub adjusted_profit_bps: Decimal,
    /// Confidence-weighted score (higher = better opportunity)
    pub ml_score: f32,
    /// Should we execute this opportunity?
    pub should_execute: bool,
    /// Reason for execution decision
    pub decision_reason: String,
}

impl EnhancedOpportunity {
    /// Check if opportunity is still valid based on ML predictions
    pub fn is_valid(&self) -> bool {
        self.should_execute && self.opportunity.is_fresh(200)
    }

    /// Get recommended delay before execution (0 = execute now)
    pub fn recommended_delay_ms(&self) -> u32 {
        if self.timing.should_execute_now() {
            0
        } else {
            self.timing.optimal_delay_ms
        }
    }
}

/// Configuration for ML-enhanced arbitrage
#[derive(Debug, Clone)]
pub struct MlArbitrageConfig {
    /// Minimum ML score to execute (0-1) - should be HIGH (0.75+) 
    pub min_ml_score: f32,
    /// Maximum toxicity to execute (0-1)
    pub max_toxicity: f32,
    /// Minimum microstructure confidence
    pub min_confidence: f32,
    /// Minimum profit in bps to even consider (MUST BE POSITIVE)
    pub min_profit_bps: Decimal,
    /// Weight for profit in final score
    pub profit_weight: f32,
    /// Weight for ML confidence in final score
    pub confidence_weight: f32,
    /// Weight for inverse toxicity in final score
    pub toxicity_weight: f32,
    /// Whether to skip execution on high toxicity
    pub filter_toxic: bool,
}

impl Default for MlArbitrageConfig {
    fn default() -> Self {
        Self {
            min_ml_score: 0.75,       // HIGH threshold - only high confidence trades
            max_toxicity: 0.5,        // Lower tolerance for toxicity
            min_confidence: 0.7,      // Require good confidence
            min_profit_bps: dec!(5),  // MUST have positive profit (at least 5 bps)
            profit_weight: 0.5,       // Profit is most important
            confidence_weight: 0.25,
            toxicity_weight: 0.25,
            filter_toxic: true,
        }
    }
}

/// ML-Enhanced Arbitrage Strategy
///
/// Wraps the traditional ArbitrageDetector with ML predictions for smarter execution.
pub struct MlEnhancedArbitrage {
    /// Traditional arbitrage detector
    detector: ArbitrageDetector,
    /// ML predictor
    predictor: Arc<MlPredictor>,
    /// Configuration
    config: MlArbitrageConfig,
    /// Orderbook history per exchange
    histories: HashMap<Exchange, OrderbookHistory>,
    /// Statistics
    stats: ArbitrageStats,
}

/// Statistics for ML-enhanced arbitrage
#[derive(Debug, Default)]
struct ArbitrageStats {
    /// Total opportunities detected
    opportunities_detected: u64,
    /// Opportunities filtered by ML
    opportunities_filtered: u64,
    /// Opportunities executed
    opportunities_executed: u64,
    /// Total ML prediction latency (microseconds)
    total_ml_latency_us: u64,
}

impl MlEnhancedArbitrage {
    /// Create a new ML-enhanced arbitrage strategy
    pub fn new(
        detector: ArbitrageDetector,
        predictor: Arc<MlPredictor>,
        config: MlArbitrageConfig,
    ) -> Self {
        let mut histories = HashMap::new();
        histories.insert(Exchange::Coinbase, OrderbookHistory::new(Exchange::Coinbase));
        histories.insert(Exchange::Kraken, OrderbookHistory::new(Exchange::Kraken));
        histories.insert(Exchange::Binance, OrderbookHistory::new(Exchange::Binance));

        Self {
            detector,
            predictor,
            config,
            histories,
            stats: ArbitrageStats::default(),
        }
    }

    /// Create with default configuration
    pub fn with_defaults(predictor: Arc<MlPredictor>) -> Self {
        Self::new(
            ArbitrageDetector::default(),
            predictor,
            MlArbitrageConfig::default(),
        )
    }

    /// Update orderbook history for an exchange
    pub fn update_orderbook(&mut self, exchange: Exchange, book: &Orderbook) {
        if let Some(snapshot) = OrderbookSnapshot::from_orderbook(exchange, book) {
            if let Some(history) = self.histories.get_mut(&exchange) {
                history.push(snapshot);
            }
        }
    }

    /// Detect and enhance arbitrage opportunities with ML predictions
    pub fn detect_enhanced(
        &mut self,
        symbol: &str,
        orderbooks: &HashMap<Exchange, Orderbook>,
    ) -> Option<EnhancedOpportunity> {
        // First, run traditional detection
        let opportunity = self.detector.detect(symbol, orderbooks)?;
        self.stats.opportunities_detected += 1;

        // Update histories
        for (exchange, book) in orderbooks {
            self.update_orderbook(*exchange, book);
        }

        // Extract features for ML prediction
        let features = self.extract_features(&opportunity, orderbooks)?;

        // Run ML predictions
        let (microstructure, toxicity, timing) = self.run_predictions(&features);

        // Calculate ML score and make decision
        let (ml_score, adjusted_profit_bps, should_execute, reason) =
            self.evaluate_opportunity(&opportunity, &microstructure, &toxicity, &timing);

        if !should_execute {
            self.stats.opportunities_filtered += 1;
            // Only log filtered opportunities occasionally to reduce spam
            if self.stats.opportunities_filtered % 100 == 1 {
                debug!(
                    "Filtered: {} (score={:.2}, toxicity={:.2}, reason={})",
                    symbol, ml_score, toxicity.toxicity, reason
                );
            }
        } else {
            self.stats.opportunities_executed += 1;
            info!(
                "ML APPROVED: {} score={:.2} profit={:.2}bps toxicity={:.2}",
                symbol, ml_score, adjusted_profit_bps, toxicity.toxicity
            );
        }

        Some(EnhancedOpportunity {
            opportunity,
            microstructure,
            toxicity,
            timing,
            adjusted_profit_bps,
            ml_score,
            should_execute,
            decision_reason: reason,
        })
    }

    /// Detect all enhanced opportunities across multiple symbols
    pub fn detect_all_enhanced(
        &mut self,
        orderbooks_by_symbol: &HashMap<String, HashMap<Exchange, Orderbook>>,
    ) -> Vec<EnhancedOpportunity> {
        orderbooks_by_symbol
            .iter()
            .filter_map(|(symbol, books)| self.detect_enhanced(symbol, books))
            .filter(|opp| opp.should_execute)
            .collect()
    }

    /// Extract features for a detected opportunity
    fn extract_features(
        &self,
        opportunity: &ArbitrageOpportunity,
        orderbooks: &HashMap<Exchange, Orderbook>,
    ) -> Option<MarketFeatures> {
        // Determine leader and follower based on which has fresher data
        let buy_book = orderbooks.get(&opportunity.buy_exchange)?;
        let sell_book = orderbooks.get(&opportunity.sell_exchange)?;

        // The exchange we're buying from typically has lower price (lagging)
        // The exchange we're selling to has higher price (leading)
        let (leader_exchange, follower_exchange) = if buy_book.last_update_time > sell_book.last_update_time {
            (opportunity.buy_exchange, opportunity.sell_exchange)
        } else {
            (opportunity.sell_exchange, opportunity.buy_exchange)
        };

        let leader_book = orderbooks.get(&leader_exchange)?;
        let follower_book = orderbooks.get(&follower_exchange)?;

        let leader_history = self.histories.get(&leader_exchange)?;
        let follower_history = self.histories.get(&follower_exchange)?;

        FeatureExtractor::extract_from_books(
            leader_exchange,
            leader_book,
            leader_history,
            follower_exchange,
            follower_book,
            follower_history,
        )
    }

    /// Run all ML predictions
    fn run_predictions(
        &mut self,
        features: &MarketFeatures,
    ) -> (MicrostructurePrediction, ToxicityScore, ExecutionTiming) {
        let microstructure = self
            .predictor
            .predict_follow(features)
            .unwrap_or_default();

        let toxicity = self
            .predictor
            .predict_toxicity(features)
            .unwrap_or_default();

        let timing = self
            .predictor
            .predict_timing(features)
            .unwrap_or_default();

        // Track latency
        self.stats.total_ml_latency_us +=
            microstructure.latency_us + toxicity.latency_us + timing.latency_us;

        (microstructure, toxicity, timing)
    }

    /// Evaluate opportunity with ML predictions
    /// 
    /// CRITICAL: Only approve trades with POSITIVE expected profit.
    /// The ML is here to FILTER out bad trades, not approve losing ones.
    fn evaluate_opportunity(
        &self,
        opportunity: &ArbitrageOpportunity,
        microstructure: &MicrostructurePrediction,
        toxicity: &ToxicityScore,
        _timing: &ExecutionTiming,
    ) -> (f32, Decimal, bool, String) {
        // FIRST CHECK: Is profit positive? If not, REJECT immediately
        if opportunity.profit_bps < self.config.min_profit_bps {
            return (0.0, opportunity.profit_bps, false, 
                format!("Negative/low profit: {:.2} bps < {:.2} bps min", 
                    opportunity.profit_bps, self.config.min_profit_bps));
        }

        // Adjust profit based on microstructure prediction
        // If spread likely to close, reduce expected profit
        let direction = microstructure.direction();
        let profit_adjustment = if direction != 0 {
            // Spread might close - be more conservative
            dec!(0.7)
        } else {
            dec!(1.0)
        };
        let adjusted_profit_bps = opportunity.profit_bps * profit_adjustment;

        // After adjustment, still profitable?
        if adjusted_profit_bps < dec!(2) {
            return (0.0, adjusted_profit_bps, false,
                format!("Adjusted profit too low: {:.2} bps", adjusted_profit_bps));
        }

        // Calculate ML score components
        // Profit score: scale 0-1 based on profit (10 bps = 0.5, 20+ bps = 1.0)
        let profit_f32 = adjusted_profit_bps.to_string().parse::<f32>().unwrap_or(0.0);
        let profit_score = (profit_f32 / 20.0).min(1.0).max(0.0);
        
        // Confidence score from microstructure model
        let confidence_score = microstructure.confidence;
        
        // Toxicity score (inverted: low toxicity = high score)
        let toxicity_score = 1.0 - toxicity.toxicity;

        // Combined ML score
        let ml_score = self.config.profit_weight * profit_score
            + self.config.confidence_weight * confidence_score
            + self.config.toxicity_weight * toxicity_score;

        // Decision logic - start pessimistic
        let mut should_execute = false;
        let reason: String;

        // Must pass ALL checks to execute
        if self.config.filter_toxic && toxicity.toxicity > self.config.max_toxicity {
            reason = format!("Toxic flow: {:.2} > {:.2}", toxicity.toxicity, self.config.max_toxicity);
        } else if ml_score < self.config.min_ml_score {
            reason = format!("ML score {:.2} < {:.2}", ml_score, self.config.min_ml_score);
        } else if microstructure.confidence < self.config.min_confidence {
            reason = format!("Low confidence: {:.2} < {:.2}", 
                microstructure.confidence, self.config.min_confidence);
        } else {
            // Passed all checks!
            should_execute = true;
            reason = format!("Profit={:.1}bps conf={:.2}", adjusted_profit_bps, microstructure.confidence);
        }

        (ml_score, adjusted_profit_bps, should_execute, reason)
    }

    /// Get statistics
    pub fn get_stats(&self) -> (u64, u64, u64, u64) {
        (
            self.stats.opportunities_detected,
            self.stats.opportunities_filtered,
            self.stats.opportunities_executed,
            self.stats.total_ml_latency_us,
        )
    }

    /// Get filter rate (percentage of opportunities filtered out)
    pub fn filter_rate(&self) -> f64 {
        if self.stats.opportunities_detected == 0 {
            0.0
        } else {
            self.stats.opportunities_filtered as f64 / self.stats.opportunities_detected as f64
                * 100.0
        }
    }

    /// Get average ML latency in microseconds
    pub fn avg_ml_latency_us(&self) -> u64 {
        if self.stats.opportunities_detected == 0 {
            0
        } else {
            self.stats.total_ml_latency_us / self.stats.opportunities_detected
        }
    }

    /// Access underlying detector
    pub fn detector(&self) -> &ArbitrageDetector {
        &self.detector
    }

    /// Access mutable detector
    pub fn detector_mut(&mut self) -> &mut ArbitrageDetector {
        &mut self.detector
    }

    /// Update ML predictor
    pub fn set_predictor(&mut self, predictor: Arc<MlPredictor>) {
        self.predictor = predictor;
    }

    /// Update configuration
    pub fn set_config(&mut self, config: MlArbitrageConfig) {
        self.config = config;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ml::PredictorConfig;

    fn create_test_orderbook(symbol: &str, bid: Decimal, ask: Decimal) -> Orderbook {
        let mut book = Orderbook::new(symbol.to_string());
        book.update_bid(bid, dec!(1.0));
        book.update_ask(ask, dec!(1.0));
        book.set_update_info(1, chrono::Utc::now().timestamp_millis());
        book
    }

    #[test]
    fn test_ml_enhanced_arbitrage_creation() {
        let predictor = Arc::new(MlPredictor::new(PredictorConfig::default()));
        let strategy = MlEnhancedArbitrage::with_defaults(predictor);

        assert_eq!(strategy.stats.opportunities_detected, 0);
    }

    #[test]
    fn test_detect_enhanced_with_opportunity() {
        let predictor = Arc::new(MlPredictor::new(PredictorConfig::default()));
        let mut strategy = MlEnhancedArbitrage::with_defaults(predictor);

        // Set up a very low fee detector for testing
        let mut fees = HashMap::new();
        fees.insert(Exchange::Binance, dec!(0.0001));
        fees.insert(Exchange::Coinbase, dec!(0.0001));
        let detector = ArbitrageDetector::new(fees, dec!(5), dec!(0.01), dec!(1.0));
        strategy.detector = detector;

        let mut orderbooks = HashMap::new();

        // Create significant price difference for arbitrage
        // Buy on Binance at 50010, sell on Coinbase at 50150
        orderbooks.insert(
            Exchange::Binance,
            create_test_orderbook("BTCUSDT", dec!(50000), dec!(50010)),
        );
        orderbooks.insert(
            Exchange::Coinbase,
            create_test_orderbook("BTCUSDT", dec!(50150), dec!(50160)),
        );

        // Populate some history first
        for _ in 0..30 {
            strategy.update_orderbook(Exchange::Binance, orderbooks.get(&Exchange::Binance).unwrap());
            strategy.update_orderbook(Exchange::Coinbase, orderbooks.get(&Exchange::Coinbase).unwrap());
        }

        let enhanced = strategy.detect_enhanced("BTCUSDT", &orderbooks);

        assert!(enhanced.is_some());
        let enhanced = enhanced.unwrap();
        assert!(enhanced.ml_score > 0.0);
        assert!(enhanced.toxicity.toxicity >= 0.0);
    }

    #[test]
    fn test_ml_config() {
        let config = MlArbitrageConfig::default();
        assert_eq!(config.min_ml_score, 0.75);
        assert_eq!(config.max_toxicity, 0.5);
        assert!(config.filter_toxic);
    }

    #[test]
    fn test_enhanced_opportunity_validity() {
        let opportunity = ArbitrageOpportunity {
            symbol: "BTCUSDT".to_string(),
            buy_exchange: Exchange::Binance,
            sell_exchange: Exchange::Coinbase,
            buy_price: dec!(50000),
            sell_price: dec!(50100),
            quantity: dec!(0.1),
            expected_profit: dec!(8),
            profit_bps: dec!(16),
            detected_at: chrono::Utc::now().timestamp_millis(),
            buy_book_age_ms: 10,
            sell_book_age_ms: 15,
        };

        let enhanced = EnhancedOpportunity {
            opportunity,
            microstructure: MicrostructurePrediction::default(),
            toxicity: ToxicityScore::default(),
            timing: ExecutionTiming::default(),
            adjusted_profit_bps: dec!(16),
            ml_score: 0.7,
            should_execute: true,
            decision_reason: "Test".to_string(),
        };

        assert!(enhanced.is_valid());
        assert_eq!(enhanced.recommended_delay_ms(), 0);
    }

    #[test]
    fn test_filter_rate() {
        let predictor = Arc::new(MlPredictor::new(PredictorConfig::default()));
        let mut strategy = MlEnhancedArbitrage::with_defaults(predictor);

        // Manually set stats for testing
        strategy.stats.opportunities_detected = 100;
        strategy.stats.opportunities_filtered = 30;

        assert!((strategy.filter_rate() - 30.0).abs() < 0.01);
    }
}

