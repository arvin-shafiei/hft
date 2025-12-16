//! Model configuration and types for XGBoost predictions
//!
//! Defines the model types, their configurations, and output formats.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Types of ML models used in the system
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelType {
    /// Microstructure prediction: will the other exchange follow?
    /// Output: probability of price movement in same direction
    Microstructure,
    /// Toxicity detection: is this large order informed or uninformed?
    /// Output: probability the order is from an informed trader
    Toxicity,
    /// Execution timing: should we execute now or wait?
    /// Output: optimal delay in milliseconds
    ExecutionTiming,
}

impl ModelType {
    /// Get the default model filename for this type (JSON format)
    pub fn default_filename(&self) -> &'static str {
        match self {
            ModelType::Microstructure => "microstructure.json",
            ModelType::Toxicity => "toxicity.json",
            ModelType::ExecutionTiming => "timing.json",
        }
    }

    /// Get number of output classes/values for this model
    pub fn num_outputs(&self) -> usize {
        match self {
            ModelType::Microstructure => 3, // [prob_up, prob_down, magnitude]
            ModelType::Toxicity => 1,       // probability toxic
            ModelType::ExecutionTiming => 2, // [execute_now_prob, optimal_delay_ms]
        }
    }
}

/// Configuration for a single XGBoost model
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelConfig {
    /// Model type
    pub model_type: ModelType,
    /// Path to model file
    pub model_path: PathBuf,
    /// Number of input features
    pub num_features: usize,
    /// Maximum depth of trees
    pub max_depth: u32,
    /// Number of estimators (trees)
    pub n_estimators: u32,
    /// Learning rate
    pub learning_rate: f32,
    /// Whether model is loaded and ready
    #[serde(skip)]
    pub is_loaded: bool,
}

impl ModelConfig {
    /// Create a new model config
    pub fn new(model_type: ModelType, model_path: PathBuf) -> Self {
        Self {
            model_type,
            model_path,
            num_features: 22, // Matches MarketFeatures::to_array()
            max_depth: 6,
            n_estimators: 100,
            learning_rate: 0.1,
            is_loaded: false,
        }
    }

    /// Create default config for microstructure model
    pub fn microstructure(model_dir: &str) -> Self {
        Self::new(
            ModelType::Microstructure,
            PathBuf::from(model_dir).join("microstructure.json"),
        )
    }

    /// Create default config for toxicity model
    pub fn toxicity(model_dir: &str) -> Self {
        Self::new(
            ModelType::Toxicity,
            PathBuf::from(model_dir).join("toxicity.json"),
        )
    }

    /// Create default config for execution timing model
    pub fn timing(model_dir: &str) -> Self {
        Self::new(
            ModelType::ExecutionTiming,
            PathBuf::from(model_dir).join("timing.json"),
        )
    }
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            model_type: ModelType::Microstructure,
            model_path: PathBuf::from("models/microstructure.json"),
            num_features: 22, // Matches MarketFeatures::to_array()
            max_depth: 6,
            n_estimators: 100,
            learning_rate: 0.1,
            is_loaded: false,
        }
    }
}

/// Output from ML predictions
#[derive(Debug, Clone)]
pub struct PredictionOutput {
    /// Model type that produced this prediction
    pub model_type: ModelType,
    /// Raw model outputs
    pub raw_outputs: Vec<f32>,
    /// Confidence/probability of the prediction (0-1)
    pub confidence: f32,
    /// Prediction latency in microseconds
    pub latency_us: u64,
}

impl PredictionOutput {
    /// Create a new prediction output
    pub fn new(model_type: ModelType, outputs: Vec<f32>, latency_us: u64) -> Self {
        let confidence = match model_type {
            ModelType::Microstructure => {
                // Max of up/down probabilities
                outputs.get(0).unwrap_or(&0.0).max(*outputs.get(1).unwrap_or(&0.0))
            }
            ModelType::Toxicity => *outputs.get(0).unwrap_or(&0.0),
            ModelType::ExecutionTiming => *outputs.get(0).unwrap_or(&0.0),
        };

        Self {
            model_type,
            raw_outputs: outputs,
            confidence,
            latency_us,
        }
    }

    /// Check if prediction is confident enough to act on
    pub fn is_confident(&self, threshold: f32) -> bool {
        self.confidence >= threshold
    }
}

/// Microstructure prediction result
#[derive(Debug, Clone)]
pub struct MicrostructurePrediction {
    /// Probability the follower exchange will move up
    pub prob_up: f32,
    /// Probability the follower exchange will move down
    pub prob_down: f32,
    /// Expected magnitude of move in basis points
    pub expected_magnitude_bps: f32,
    /// Confidence score (max of prob_up, prob_down)
    pub confidence: f32,
    /// Prediction latency in microseconds
    pub latency_us: u64,
}

impl MicrostructurePrediction {
    /// Create from raw model outputs
    pub fn from_outputs(outputs: &[f32], latency_us: u64) -> Self {
        let prob_up = outputs.get(0).copied().unwrap_or(0.5);
        let prob_down = outputs.get(1).copied().unwrap_or(0.5);
        let magnitude = outputs.get(2).copied().unwrap_or(0.0);

        Self {
            prob_up,
            prob_down,
            expected_magnitude_bps: magnitude,
            confidence: prob_up.max(prob_down),
            latency_us,
        }
    }

    /// Get predicted direction: 1 = up, -1 = down, 0 = uncertain
    pub fn direction(&self) -> i8 {
        if self.prob_up > self.prob_down && self.prob_up > 0.6 {
            1
        } else if self.prob_down > self.prob_up && self.prob_down > 0.6 {
            -1
        } else {
            0
        }
    }

    /// Check if prediction is actionable (confident enough)
    pub fn is_actionable(&self, min_confidence: f32) -> bool {
        self.confidence >= min_confidence
    }
}

impl Default for MicrostructurePrediction {
    fn default() -> Self {
        Self {
            prob_up: 0.5,
            prob_down: 0.5,
            expected_magnitude_bps: 0.0,
            confidence: 0.5,
            latency_us: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_type_filename() {
        assert_eq!(
            ModelType::Microstructure.default_filename(),
            "microstructure.json"
        );
        assert_eq!(ModelType::Toxicity.default_filename(), "toxicity.json");
        assert_eq!(ModelType::ExecutionTiming.default_filename(), "timing.json");
    }

    #[test]
    fn test_model_config_creation() {
        let config = ModelConfig::microstructure("models");
        assert_eq!(config.model_type, ModelType::Microstructure);
        assert_eq!(config.num_features, 22);
        assert!(!config.is_loaded);
    }

    #[test]
    fn test_prediction_output() {
        let output = PredictionOutput::new(
            ModelType::Microstructure,
            vec![0.7, 0.2, 15.0],
            100,
        );

        assert_eq!(output.confidence, 0.7);
        assert!(output.is_confident(0.6));
        assert!(!output.is_confident(0.8));
    }

    #[test]
    fn test_microstructure_prediction() {
        let pred = MicrostructurePrediction::from_outputs(&[0.8, 0.15, 20.0], 50);

        assert_eq!(pred.prob_up, 0.8);
        assert_eq!(pred.prob_down, 0.15);
        assert_eq!(pred.expected_magnitude_bps, 20.0);
        assert_eq!(pred.direction(), 1); // Predicts up
        assert!(pred.is_actionable(0.7));
    }

    #[test]
    fn test_microstructure_uncertain() {
        let pred = MicrostructurePrediction::from_outputs(&[0.5, 0.45, 5.0], 50);
        assert_eq!(pred.direction(), 0); // Uncertain
    }
}

