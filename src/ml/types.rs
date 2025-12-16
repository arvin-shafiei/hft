//! ML prediction types and configurations
//!
//! Contains output types for ML predictions:
//! - ToxicityScore: Order flow toxicity analysis
//! - ExecutionTiming: Optimal execution timing
//! - PredictorConfig: Configuration for the ML predictor
//! - PredictorStats: Statistics tracking

use std::collections::HashMap;

use super::models::{ModelConfig, ModelType};

/// Toxicity score for order flow analysis
#[derive(Debug, Clone)]
pub struct ToxicityScore {
    /// Probability the order is from an informed trader (0-1)
    pub toxicity: f32,
    /// Confidence in the prediction
    pub confidence: f32,
    /// Recommendation: true = avoid trading against this order
    pub is_toxic: bool,
    /// Latency in microseconds
    pub latency_us: u64,
}

impl ToxicityScore {
    /// Create from model output
    pub fn from_output(toxicity: f32, latency_us: u64) -> Self {
        Self {
            toxicity,
            confidence: if toxicity > 0.5 {
                toxicity
            } else {
                1.0 - toxicity
            },
            is_toxic: toxicity > 0.7, // High threshold for marking as toxic
            latency_us,
        }
    }
}

impl Default for ToxicityScore {
    fn default() -> Self {
        Self {
            toxicity: 0.5,
            confidence: 0.5,
            is_toxic: false,
            latency_us: 0,
        }
    }
}

/// Execution timing recommendation
#[derive(Debug, Clone)]
pub struct ExecutionTiming {
    /// Probability that executing now is optimal
    pub execute_now_prob: f32,
    /// Recommended delay in milliseconds (0 = execute now)
    pub optimal_delay_ms: u32,
    /// Confidence in the recommendation
    pub confidence: f32,
    /// Latency in microseconds
    pub latency_us: u64,
}

impl ExecutionTiming {
    /// Create from model outputs
    pub fn from_outputs(outputs: &[f32], latency_us: u64) -> Self {
        let execute_now_prob = outputs.first().copied().unwrap_or(0.5);
        let delay_raw = outputs.get(1).copied().unwrap_or(0.0);

        // Convert delay to milliseconds (model outputs normalized value)
        let optimal_delay_ms = (delay_raw * 100.0).max(0.0) as u32;

        Self {
            execute_now_prob,
            optimal_delay_ms: if execute_now_prob > 0.7 {
                0
            } else {
                optimal_delay_ms
            },
            confidence: if execute_now_prob > 0.5 {
                execute_now_prob
            } else {
                1.0 - execute_now_prob
            },
            latency_us,
        }
    }

    /// Should we execute immediately?
    pub fn should_execute_now(&self) -> bool {
        self.execute_now_prob > 0.6 || self.optimal_delay_ms == 0
    }
}

impl Default for ExecutionTiming {
    fn default() -> Self {
        Self {
            execute_now_prob: 0.5,
            optimal_delay_ms: 0,
            confidence: 0.5,
            latency_us: 0,
        }
    }
}

/// Configuration for the ML predictor
#[derive(Debug, Clone)]
pub struct PredictorConfig {
    /// Directory containing model files
    pub model_dir: String,
    /// Minimum confidence threshold for predictions
    pub min_confidence: f32,
    /// Whether to use fallback heuristics when models unavailable
    pub use_fallback: bool,
    /// Model configurations
    pub models: HashMap<ModelType, ModelConfig>,
}

impl PredictorConfig {
    /// Create a new predictor config
    pub fn new(model_dir: &str) -> Self {
        let mut models = HashMap::new();
        models.insert(
            ModelType::Microstructure,
            ModelConfig::microstructure(model_dir),
        );
        models.insert(ModelType::Toxicity, ModelConfig::toxicity(model_dir));
        models.insert(
            ModelType::ExecutionTiming,
            ModelConfig::timing(model_dir),
        );

        Self {
            model_dir: model_dir.to_string(),
            min_confidence: 0.6,
            use_fallback: true,
            models,
        }
    }
}

impl Default for PredictorConfig {
    fn default() -> Self {
        Self::new("models")
    }
}

/// Statistics for predictor performance tracking
#[derive(Debug, Default)]
pub struct PredictorStats {
    /// Total predictions made
    pub total_predictions: u64,
    /// Total prediction time in microseconds
    pub total_latency_us: u64,
    /// Predictions per model type
    #[allow(dead_code)]
    pub predictions_by_type: HashMap<ModelType, u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_toxicity_score() {
        let score = ToxicityScore::from_output(0.85, 100);
        assert!(score.is_toxic);
        assert_eq!(score.confidence, 0.85);

        let score = ToxicityScore::from_output(0.3, 100);
        assert!(!score.is_toxic);
        assert_eq!(score.confidence, 0.7); // 1 - 0.3
    }

    #[test]
    fn test_execution_timing() {
        let timing = ExecutionTiming::from_outputs(&[0.8, 0.5], 100);
        assert!(timing.should_execute_now());
        assert_eq!(timing.optimal_delay_ms, 0);

        let timing = ExecutionTiming::from_outputs(&[0.3, 0.5], 100);
        assert!(!timing.should_execute_now());
        assert!(timing.optimal_delay_ms > 0);
    }
}
