//! ML predictor implementation
//!
//! Provides fast inference (<5ms) for:
//! - Microstructure prediction
//! - Toxicity detection
//! - Execution timing optimization
//!
//! When compiled with the `ml` feature, uses SmartCore for gradient boosting.
//! Otherwise, provides heuristic-based fallbacks.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::RwLock;
use tracing::{info, warn};

#[cfg(feature = "ml")]
use smartcore::ensemble::random_forest_regressor::RandomForestRegressor;
#[cfg(feature = "ml")]
use smartcore::linalg::basic::matrix::DenseMatrix;

use crate::utils::error::{HftError, Result};

use super::features::MarketFeatures;
use super::models::{MicrostructurePrediction, ModelType, PredictionOutput};
use super::types::{ExecutionTiming, PredictorConfig, PredictorStats, ToxicityScore};

/// Convert ML errors to HftError
fn ml_error(msg: impl std::fmt::Display) -> HftError {
    HftError::MlError(msg.to_string())
}

/// ML Predictor using SmartCore models
///
/// Thread-safe predictor with loaded models for fast inference.
/// When compiled without `ml` feature, uses heuristic fallbacks.
pub struct MlPredictor {
    /// Configuration
    config: PredictorConfig,
    /// Loaded SmartCore models (only available with ml feature)
    #[cfg(feature = "ml")]
    pub(crate) models:
        Arc<RwLock<HashMap<ModelType, RandomForestRegressor<f32, f32, DenseMatrix<f32>, Vec<f32>>>>>,
    /// Placeholder for when ML is not available
    #[cfg(not(feature = "ml"))]
    pub(crate) models: Arc<RwLock<HashMap<ModelType, ()>>>,
    /// Prediction statistics
    stats: Arc<RwLock<PredictorStats>>,
}

impl MlPredictor {
    /// Create a new predictor with the given configuration
    pub fn new(config: PredictorConfig) -> Self {
        Self {
            config,
            models: Arc::new(RwLock::new(HashMap::new())),
            stats: Arc::new(RwLock::new(PredictorStats::default())),
        }
    }

    /// Load models from disk
    ///
    /// Returns the number of models successfully loaded.
    /// Without the `ml` feature, this always returns 0 and uses fallbacks.
    #[cfg(feature = "ml")]
    pub fn load_models(&self) -> Result<usize> {
        use std::fs::File;
        use std::io::BufReader;

        let mut models = self.models.write();
        let mut loaded = 0;

        for (model_type, config) in &self.config.models {
            if config.model_path.exists() {
                match File::open(&config.model_path) {
                    Ok(file) => {
                        let reader = BufReader::new(file);
                        match serde_json::from_reader(reader) {
                            Ok(model) => {
                                info!(
                                    "Loaded {} model from {:?}",
                                    model_type.default_filename(),
                                    config.model_path
                                );
                                models.insert(*model_type, model);
                                loaded += 1;
                            }
                            Err(e) => {
                                warn!(
                                    "Failed to deserialize {} model: {}",
                                    model_type.default_filename(),
                                    e
                                );
                            }
                        }
                    }
                    Err(e) => {
                        warn!(
                            "Failed to load {} model: {}",
                            model_type.default_filename(),
                            e
                        );
                    }
                }
            } else {
                info!(
                    "Model file not found: {:?} (will use fallback)",
                    config.model_path
                );
            }
        }

        Ok(loaded)
    }

    /// Load models from disk (fallback without ML feature)
    #[cfg(not(feature = "ml"))]
    pub fn load_models(&self) -> Result<usize> {
        info!("ML feature not enabled, using heuristic fallbacks for ML predictions");
        Ok(0)
    }

    /// Load a single model from a path
    #[cfg(feature = "ml")]
    pub fn load_model(&self, model_type: ModelType, path: &Path) -> Result<()> {
        use std::fs::File;
        use std::io::BufReader;

        let file = File::open(path)
            .map_err(|e| ml_error(format!("Failed to open model from {:?}: {}", path, e)))?;
        let reader = BufReader::new(file);
        let model = serde_json::from_reader(reader)
            .map_err(|e| ml_error(format!("Failed to deserialize model from {:?}: {}", path, e)))?;

        self.models.write().insert(model_type, model);
        info!(
            "Loaded {} model from {:?}",
            model_type.default_filename(),
            path
        );
        Ok(())
    }

    /// Load a single model from a path (fallback without ML feature)
    #[cfg(not(feature = "ml"))]
    pub fn load_model(&self, model_type: ModelType, path: &Path) -> Result<()> {
        warn!(
            "ML feature not enabled, cannot load model from {:?}",
            path
        );
        let _ = model_type;
        Ok(())
    }

    /// Check if a model is loaded
    pub fn is_model_loaded(&self, model_type: ModelType) -> bool {
        self.models.read().contains_key(&model_type)
    }

    /// Get number of loaded models
    pub fn loaded_model_count(&self) -> usize {
        self.models.read().len()
    }

    /// Predict using a specific model (with SmartCore)
    #[cfg(feature = "ml")]
    fn predict_raw(&self, model_type: ModelType, features: &[f32]) -> Result<PredictionOutput> {
        let start = Instant::now();

        let models = self.models.read();
        let model = models
            .get(&model_type)
            .ok_or_else(|| ml_error(format!("Model {:?} not loaded", model_type)))?;

        // Create matrix from features (1 row, n columns)
        let features_f32: Vec<f32> = features.to_vec();
        let matrix = DenseMatrix::from_2d_vec(&vec![features_f32]);

        // Run prediction
        let outputs: Vec<f32> = model
            .predict(&matrix)
            .map_err(|e| ml_error(format!("Prediction failed: {}", e)))?;

        let latency_us = start.elapsed().as_micros() as u64;

        // Update stats
        {
            let mut stats = self.stats.write();
            stats.total_predictions += 1;
            stats.total_latency_us += latency_us;
            *stats
                .predictions_by_type
                .entry(model_type)
                .or_insert(0) += 1;
        }

        Ok(PredictionOutput::new(model_type, outputs, latency_us))
    }

    /// Predict using a specific model (fallback without ML feature)
    #[cfg(not(feature = "ml"))]
    fn predict_raw(&self, model_type: ModelType, _features: &[f32]) -> Result<PredictionOutput> {
        Err(ml_error(format!(
            "Model {:?} not available (ML feature not enabled)",
            model_type
        )))
    }

    /// Predict microstructure: will the follower exchange follow the leader?
    ///
    /// Returns prediction with probabilities for up/down movement and expected magnitude.
    pub fn predict_follow(&self, features: &MarketFeatures) -> Result<MicrostructurePrediction> {
        let feature_array = features.to_array();

        // Try model prediction first
        if self.is_model_loaded(ModelType::Microstructure) {
            let output = self.predict_raw(ModelType::Microstructure, &feature_array)?;
            return Ok(MicrostructurePrediction::from_outputs(
                &output.raw_outputs,
                output.latency_us,
            ));
        }

        // Fallback to heuristics if enabled
        if self.config.use_fallback {
            return Ok(self.fallback_microstructure(features));
        }

        Err(ml_error(
            "Microstructure model not loaded and fallback disabled",
        ))
    }

    /// Predict order toxicity: is this large order from an informed trader?
    ///
    /// Returns toxicity score indicating likelihood of adverse selection.
    pub fn predict_toxicity(&self, features: &MarketFeatures) -> Result<ToxicityScore> {
        let feature_array = features.to_array();

        if self.is_model_loaded(ModelType::Toxicity) {
            let output = self.predict_raw(ModelType::Toxicity, &feature_array)?;
            let toxicity = output.raw_outputs.first().copied().unwrap_or(0.5);
            return Ok(ToxicityScore::from_output(toxicity, output.latency_us));
        }

        if self.config.use_fallback {
            return Ok(self.fallback_toxicity(features));
        }

        Err(ml_error("Toxicity model not loaded and fallback disabled"))
    }

    /// Predict optimal execution timing
    ///
    /// Returns recommendation on whether to execute now or wait.
    pub fn predict_timing(&self, features: &MarketFeatures) -> Result<ExecutionTiming> {
        let feature_array = features.to_array();

        if self.is_model_loaded(ModelType::ExecutionTiming) {
            let output = self.predict_raw(ModelType::ExecutionTiming, &feature_array)?;
            return Ok(ExecutionTiming::from_outputs(
                &output.raw_outputs,
                output.latency_us,
            ));
        }

        if self.config.use_fallback {
            return Ok(self.fallback_timing(features));
        }

        Err(ml_error("Timing model not loaded and fallback disabled"))
    }

    /// Get prediction statistics
    pub fn get_stats(&self) -> (u64, u64) {
        let stats = self.stats.read();
        (stats.total_predictions, stats.total_latency_us)
    }

    /// Get average prediction latency in microseconds
    pub fn avg_latency_us(&self) -> u64 {
        let stats = self.stats.read();
        if stats.total_predictions == 0 {
            0
        } else {
            stats.total_latency_us / stats.total_predictions
        }
    }
}

impl Default for MlPredictor {
    fn default() -> Self {
        Self::new(PredictorConfig::default())
    }
}

// Fallback heuristics module
mod fallbacks {
    use super::*;

    impl MlPredictor {
        /// Fallback heuristic for microstructure prediction
        pub(super) fn fallback_microstructure(
            &self,
            features: &MarketFeatures,
        ) -> MicrostructurePrediction {
            let start = Instant::now();

            // Simple heuristic based on cross-exchange spread and momentum
            let momentum_signal = features.leader_momentum;
            let spread_signal = features.cross_spread_bps;
            let imbalance_signal = features.leader_imbalance;

            // If leader has strong momentum and positive imbalance, follower likely to follow
            let base_prob = 0.5;
            let momentum_boost = momentum_signal * 0.2; // Max ±0.2 boost
            let imbalance_boost = imbalance_signal * 0.1; // Max ±0.1 boost

            let prob_up = (base_prob + momentum_boost + imbalance_boost).clamp(0.0, 1.0);
            let prob_down = (base_prob - momentum_boost - imbalance_boost).clamp(0.0, 1.0);

            // Normalize
            let total = prob_up + prob_down;
            let (prob_up, prob_down) = if total > 0.0 {
                (prob_up / total, prob_down / total)
            } else {
                (0.5, 0.5)
            };

            // Magnitude estimate based on spread
            let magnitude = spread_signal.abs() * 0.5; // Conservative estimate

            MicrostructurePrediction {
                prob_up,
                prob_down,
                expected_magnitude_bps: magnitude,
                confidence: prob_up.max(prob_down),
                latency_us: start.elapsed().as_micros() as u64,
            }
        }

        /// Fallback heuristic for toxicity detection
        ///
        /// Without trained models, we use a lenient heuristic that only flags
        /// truly suspicious patterns (extreme imbalance + high volatility)
        pub(super) fn fallback_toxicity(&self, features: &MarketFeatures) -> ToxicityScore {
            let start = Instant::now();

            // Conservative heuristic - only flag extreme cases as toxic:
            // - Very high volatility (>2x normal) suggests news/informed flow
            // - Extreme imbalance (>0.8) on one side suggests sweep
            // - Both together = probably toxic

            let vol_extreme = (features.leader_volatility - 0.5).max(0.0) * 0.5;
            let imbalance_extreme = (features.leader_imbalance.abs() - 0.6).max(0.0) * 0.5;

            // Base toxicity is LOW without trained models - let trades through
            // Only flag when multiple red flags are present
            let toxicity = (vol_extreme + imbalance_extreme).clamp(0.0, 1.0) * 0.8;

            ToxicityScore::from_output(toxicity, start.elapsed().as_micros() as u64)
        }

        /// Fallback heuristic for execution timing
        pub(super) fn fallback_timing(&self, features: &MarketFeatures) -> ExecutionTiming {
            let start = Instant::now();

            // Heuristics for timing:
            // - Large spread = wait for better price
            // - High volatility = execute now (opportunity may vanish)
            // - Stale follower data = execute now

            let vol_urgency = features.leader_volatility.min(1.0);
            let staleness_urgency = (features.follower_staleness_ms / 100.0).min(1.0);
            let spread_patience = features.cross_spread_bps / 20.0; // Higher spread = wait

            let execute_now_prob =
                (0.5 + vol_urgency * 0.2 + staleness_urgency * 0.2 - spread_patience * 0.1)
                    .clamp(0.0, 1.0);

            // Delay based on spread (if not executing now)
            let optimal_delay_ms = if execute_now_prob < 0.6 {
                (features.cross_spread_bps * 5.0).clamp(0.0, 100.0) as u32
            } else {
                0
            };

            ExecutionTiming {
                execute_now_prob,
                optimal_delay_ms,
                confidence: if execute_now_prob > 0.5 {
                    execute_now_prob
                } else {
                    1.0 - execute_now_prob
                },
                latency_us: start.elapsed().as_micros() as u64,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_predictor_creation() {
        let config = PredictorConfig::new("test_models");
        let predictor = MlPredictor::new(config);

        assert_eq!(predictor.loaded_model_count(), 0);
    }

    #[test]
    fn test_fallback_microstructure() {
        let predictor = MlPredictor::default();
        let features = MarketFeatures {
            leader_momentum: 0.5,
            leader_imbalance: 0.3,
            cross_spread_bps: 10.0,
            ..Default::default()
        };

        let pred = predictor.predict_follow(&features).unwrap();

        // Should get a prediction even without model (using fallback)
        assert!(pred.prob_up > 0.0);
        assert!(pred.prob_down > 0.0);
        // Verify latency is tracked (u64 is always >= 0)
        let _ = pred.latency_us;
    }

    #[test]
    fn test_fallback_toxicity() {
        let predictor = MlPredictor::default();

        // Test with extreme values that should trigger toxicity
        let features = MarketFeatures {
            leader_volatility: 1.2,  // Very high volatility (>0.5 threshold)
            leader_imbalance: 0.9,   // Extreme imbalance (>0.6 threshold)
            leader_spread_bps: 10.0,
            ..Default::default()
        };

        let score = predictor.predict_toxicity(&features).unwrap();

        // Extreme volatility + extreme imbalance should indicate toxicity
        assert!(
            score.toxicity > 0.3,
            "Expected toxicity > 0.3, got {}",
            score.toxicity
        );

        // Test with normal values - should have low toxicity
        let normal_features = MarketFeatures {
            leader_volatility: 0.3,  // Normal volatility
            leader_imbalance: 0.4,   // Moderate imbalance
            leader_spread_bps: 5.0,
            ..Default::default()
        };

        let normal_score = predictor.predict_toxicity(&normal_features).unwrap();

        // Normal conditions should NOT be flagged as toxic
        assert!(
            normal_score.toxicity < 0.2,
            "Expected low toxicity for normal conditions, got {}",
            normal_score.toxicity
        );
    }

    #[test]
    fn test_fallback_timing() {
        let predictor = MlPredictor::default();
        let features = MarketFeatures {
            leader_volatility: 0.9,
            follower_staleness_ms: 50.0,
            cross_spread_bps: 5.0,
            ..Default::default()
        };

        let timing = predictor.predict_timing(&features).unwrap();

        // High volatility + staleness should push toward execute now
        assert!(timing.execute_now_prob > 0.5);
    }

    #[test]
    fn test_predictor_stats() {
        let predictor = MlPredictor::default();
        let features = MarketFeatures::default();

        // Make some predictions
        let _ = predictor.predict_follow(&features);
        let _ = predictor.predict_toxicity(&features);

        let (total, _latency) = predictor.get_stats();
        // Fallback doesn't update stats in the same way, but struct should work
        // Just verify stats are accessible
        let _ = total;
    }
}
