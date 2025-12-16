//! Model training functionality
//!
//! Contains ModelTrainer for training SmartCore models and data generation
//! utilities for bootstrap training.

use std::path::Path;
use tracing::info;

use crate::utils::error::{HftError, Result};

use super::models::ModelType;

#[cfg(feature = "ml")]
use smartcore::ensemble::random_forest_regressor::RandomForestRegressor;
#[cfg(feature = "ml")]
use smartcore::linalg::basic::matrix::DenseMatrix;

/// Convert ML errors to HftError
fn ml_error(msg: impl std::fmt::Display) -> HftError {
    HftError::MlError(msg.to_string())
}

/// Type alias for the trained model
#[cfg(feature = "ml")]
pub type TrainedModel = RandomForestRegressor<f32, f32, DenseMatrix<f32>, Vec<f32>>;

/// Builder for training SmartCore models
///
/// Used to create and save models from training data.
/// Requires the `ml` feature to be enabled.
#[cfg(feature = "ml")]
pub struct ModelTrainer {
    /// Model type being trained
    model_type: ModelType,
    /// Maximum tree depth
    max_depth: u16,
    /// Number of trees
    n_trees: usize,
}

#[cfg(feature = "ml")]
impl ModelTrainer {
    /// Create a new trainer for a model type
    pub fn new(model_type: ModelType) -> Self {
        Self {
            model_type,
            max_depth: 6,
            n_trees: 100,
        }
    }

    /// Set maximum tree depth
    pub fn max_depth(mut self, depth: u16) -> Self {
        self.max_depth = depth;
        self
    }

    /// Set number of trees
    pub fn n_trees(mut self, n: usize) -> Self {
        self.n_trees = n;
        self
    }

    /// Train model from features and labels
    pub fn train(&self, features: &[f32], labels: &[f32], n_samples: usize) -> Result<TrainedModel> {
        use smartcore::ensemble::random_forest_regressor::RandomForestRegressorParameters;

        let n_features = features.len() / n_samples;

        // Reshape features into 2D
        let features_2d: Vec<Vec<f32>> = features
            .chunks(n_features)
            .map(|chunk| chunk.to_vec())
            .collect();

        let matrix = DenseMatrix::from_2d_vec(&features_2d);
        let target: Vec<f32> = labels.to_vec();

        let params = RandomForestRegressorParameters::default()
            .with_max_depth(self.max_depth)
            .with_n_trees(self.n_trees);

        let model = RandomForestRegressor::fit(&matrix, &target, params)
            .map_err(|e| ml_error(format!("Training failed: {}", e)))?;

        Ok(model)
    }

    /// Save trained model to file (JSON format)
    pub fn save(model: &TrainedModel, path: &Path) -> Result<()> {
        use std::fs::File;
        use std::io::BufWriter;

        let file = File::create(path)
            .map_err(|e| ml_error(format!("Failed to create file {:?}: {}", path, e)))?;
        let writer = BufWriter::new(file);
        serde_json::to_writer(writer, model)
            .map_err(|e| ml_error(format!("Failed to save model to {:?}: {}", path, e)))
    }

    /// Get model type
    pub fn model_type(&self) -> ModelType {
        self.model_type
    }

    /// Generate bootstrap training data for model initialization
    ///
    /// Creates market scenarios based on empirical patterns for initial model training.
    /// For production use, replace with historical data collection (see README).
    ///
    /// Uses 22 features matching MarketFeatures::to_array() format
    pub fn generate_bootstrap_data(n_samples: usize) -> (Vec<f32>, Vec<f32>) {
        Self::generate_microstructure_data(n_samples)
    }

    /// Train model on bootstrap data for initial deployment
    ///
    /// For production, use `train()` with collected historical data instead.
    pub fn train_bootstrap(&self, n_samples: usize) -> Result<TrainedModel> {
        info!(
            "Training {} model ({} samples)...",
            self.model_type.default_filename(),
            n_samples
        );

        let (features, labels) = match self.model_type {
            ModelType::Microstructure => Self::generate_microstructure_data(n_samples),
            ModelType::Toxicity => Self::generate_toxicity_data(n_samples),
            ModelType::ExecutionTiming => Self::generate_timing_data(n_samples),
        };

        self.train(&features, &labels, n_samples)
    }
}

// Data generation functions (only needed with ml feature)
#[cfg(feature = "ml")]
impl ModelTrainer {
    /// Generate training data for microstructure model (price follow prediction)
    fn generate_microstructure_data(n_samples: usize) -> (Vec<f32>, Vec<f32>) {
        use std::f32::consts::PI;

        let n_features = 22; // Matches MarketFeatures::to_array()
        let mut features = Vec::with_capacity(n_samples * n_features);
        let mut labels = Vec::with_capacity(n_samples);

        for i in 0..n_samples {
            let t = (i as f32) / (n_samples as f32);
            let noise = ((i * 7919) % 1000) as f32 / 1000.0;
            let noise2 = ((i * 104729) % 1000) as f32 / 1000.0;
            let phase = t * PI * 6.0;

            // Leader exchange features (fresher data, moves first)
            let leader_return_10 = (phase.sin() * 0.001 + noise * 0.0005).clamp(-0.01, 0.01);
            let leader_return_50 = (phase.cos() * 0.003 + noise2 * 0.001).clamp(-0.02, 0.02);
            let leader_imbalance = (phase.sin() * 0.6 + noise * 0.3).clamp(-0.9, 0.9);
            let leader_avg_imbalance = leader_imbalance * 0.7 + noise2 * 0.1;
            let leader_spread_bps = 1.0 + noise * 5.0;
            let leader_avg_spread = leader_spread_bps * 0.9 + 0.5;
            let leader_volatility = 0.0001 + noise * 0.0005;
            let leader_momentum = (phase.cos() * 0.5 + noise2 * 0.2).clamp(-1.0, 1.0);
            let leader_bid_depth = 10.0 + noise * 50.0;
            let leader_ask_depth = 10.0 + noise2 * 50.0;

            // Follower exchange features (lags behind leader)
            let lag_factor = 0.7 + noise * 0.2;
            let follower_return_10 = leader_return_10 * lag_factor;
            let follower_return_50 = leader_return_50 * lag_factor;
            let follower_imbalance = leader_imbalance * 0.6 + noise2 * 0.2;
            let follower_avg_imbalance = follower_imbalance * 0.8;
            let follower_spread_bps = leader_spread_bps * 1.3 + noise * 2.0;
            let follower_volatility = leader_volatility * 0.9;

            // Cross-exchange features (key for arbitrage)
            let price_diff_bps = leader_return_10 * 10000.0 - follower_return_10 * 10000.0;
            let cross_spread_bps =
                (leader_spread_bps + follower_spread_bps) * 0.5 + price_diff_bps.abs();
            let follower_staleness_ms = 10.0 + noise * 100.0;

            // Temporal features
            let hour_normalized = (i % 24) as f32 / 24.0;
            let day_normalized = (i % 7) as f32 / 6.0;

            // Build feature vector matching MarketFeatures::to_array() order
            features.extend_from_slice(&[
                leader_return_10,
                leader_return_50,
                leader_imbalance,
                leader_avg_imbalance,
                leader_spread_bps,
                leader_avg_spread,
                leader_volatility,
                leader_momentum,
                leader_bid_depth,
                leader_ask_depth,
                follower_return_10,
                follower_return_50,
                follower_imbalance,
                follower_avg_imbalance,
                follower_spread_bps,
                follower_volatility,
                price_diff_bps,
                cross_spread_bps,
                follower_staleness_ms,
                hour_normalized,
                day_normalized,
                0.0, // Padding
            ]);

            // Label: probability follower follows leader's direction (0-1)
            let momentum_signal = (leader_momentum.abs() * 0.3).min(0.3);
            let imbalance_signal = (leader_imbalance.abs() * 0.25).min(0.25);
            let staleness_penalty = (follower_staleness_ms / 500.0).min(0.2);
            let spread_signal = (cross_spread_bps / 20.0).min(0.2);

            let follow_prob = (0.5 + momentum_signal + imbalance_signal + spread_signal
                - staleness_penalty)
                .clamp(0.1, 0.95);

            labels.push(follow_prob);
        }

        (features, labels)
    }

    /// Generate training data for toxicity model (adverse selection detection)
    fn generate_toxicity_data(n_samples: usize) -> (Vec<f32>, Vec<f32>) {
        use std::f32::consts::PI;

        let n_features = 22;
        let mut features = Vec::with_capacity(n_samples * n_features);
        let mut labels = Vec::with_capacity(n_samples);

        for i in 0..n_samples {
            let t = (i as f32) / (n_samples as f32);
            let noise = ((i * 7919) % 1000) as f32 / 1000.0;
            let noise2 = ((i * 104729) % 1000) as f32 / 1000.0;
            let phase = t * PI * 4.0;

            // Create scenarios: 30% toxic, 70% normal
            let is_toxic_scenario = (i * 31337) % 10 < 3;

            let (leader_imbalance, leader_volatility, leader_momentum, leader_spread_bps) =
                if is_toxic_scenario {
                    // Toxic: extreme values
                    let sign = if noise > 0.5 { 1.0 } else { -1.0 };
                    (
                        sign * (0.7 + noise * 0.25),  // Extreme imbalance
                        0.0008 + noise * 0.001,      // High volatility
                        sign * (0.6 + noise2 * 0.35), // Strong momentum
                        8.0 + noise * 15.0,          // Wide spread
                    )
                } else {
                    // Normal: moderate values
                    (
                        (phase.sin() * 0.4 + noise * 0.2).clamp(-0.6, 0.6),
                        0.0001 + noise * 0.0003,
                        (phase.cos() * 0.3 + noise2 * 0.15).clamp(-0.5, 0.5),
                        1.0 + noise * 4.0,
                    )
                };

            let leader_return_10 = leader_momentum * 0.002 + noise * 0.0003;
            let leader_return_50 = leader_momentum * 0.005 + noise2 * 0.001;
            let leader_avg_imbalance = leader_imbalance * 0.8;
            let leader_avg_spread = leader_spread_bps * 0.85;
            let leader_bid_depth = if is_toxic_scenario {
                5.0 + noise * 20.0
            } else {
                15.0 + noise * 40.0
            };
            let leader_ask_depth = if is_toxic_scenario {
                5.0 + noise2 * 20.0
            } else {
                15.0 + noise2 * 40.0
            };

            let follower_return_10 = leader_return_10 * 0.6;
            let follower_return_50 = leader_return_50 * 0.6;
            let follower_imbalance = leader_imbalance * 0.5 + noise * 0.1;
            let follower_avg_imbalance = follower_imbalance * 0.8;
            let follower_spread_bps = leader_spread_bps * 1.2;
            let follower_volatility = leader_volatility * 0.8;

            let price_diff_bps = leader_return_10 * 5000.0;
            let cross_spread_bps = leader_spread_bps + follower_spread_bps * 0.5;
            let follower_staleness_ms = if is_toxic_scenario {
                5.0 + noise * 30.0
            } else {
                20.0 + noise * 80.0
            };

            let hour_normalized = (i % 24) as f32 / 24.0;
            let day_normalized = (i % 7) as f32 / 6.0;

            features.extend_from_slice(&[
                leader_return_10,
                leader_return_50,
                leader_imbalance,
                leader_avg_imbalance,
                leader_spread_bps,
                leader_avg_spread,
                leader_volatility,
                leader_momentum,
                leader_bid_depth,
                leader_ask_depth,
                follower_return_10,
                follower_return_50,
                follower_imbalance,
                follower_avg_imbalance,
                follower_spread_bps,
                follower_volatility,
                price_diff_bps,
                cross_spread_bps,
                follower_staleness_ms,
                hour_normalized,
                day_normalized,
                0.0,
            ]);

            // Toxicity label (0-1): based on scenario with some noise
            let base_toxicity = if is_toxic_scenario { 0.75 } else { 0.2 };
            let imbalance_factor = leader_imbalance.abs() * 0.15;
            let vol_factor = (leader_volatility * 500.0).min(0.15);
            let spread_factor = (leader_spread_bps / 50.0).min(0.1);

            let toxicity = (base_toxicity + imbalance_factor + vol_factor + spread_factor
                + noise * 0.1)
                .clamp(0.0, 1.0);

            labels.push(toxicity);
        }

        (features, labels)
    }

    /// Generate training data for execution timing model
    fn generate_timing_data(n_samples: usize) -> (Vec<f32>, Vec<f32>) {
        use std::f32::consts::PI;

        let n_features = 22;
        let mut features = Vec::with_capacity(n_samples * n_features);
        let mut labels = Vec::with_capacity(n_samples);

        for i in 0..n_samples {
            let t = (i as f32) / (n_samples as f32);
            let noise = ((i * 7919) % 1000) as f32 / 1000.0;
            let noise2 = ((i * 104729) % 1000) as f32 / 1000.0;
            let phase = t * PI * 8.0;

            let leader_volatility = 0.0001 + phase.sin().abs() * 0.0006 + noise * 0.0002;
            let leader_spread_bps = 1.0 + (1.0 - phase.cos().abs()) * 8.0 + noise * 3.0;
            let follower_staleness_ms = 5.0 + (phase.sin().abs()) * 150.0 + noise * 50.0;
            let cross_spread_bps = leader_spread_bps * 1.5 + noise * 5.0;

            let leader_return_10 = phase.cos() * 0.001 + noise * 0.0003;
            let leader_return_50 = phase.sin() * 0.002 + noise2 * 0.0005;
            let leader_imbalance = (phase.sin() * 0.5 + noise * 0.2).clamp(-0.8, 0.8);
            let leader_avg_imbalance = leader_imbalance * 0.75;
            let leader_avg_spread = leader_spread_bps * 0.9;
            let leader_momentum = phase.cos() * 0.4 + noise2 * 0.2;
            let leader_bid_depth = 10.0 + noise * 40.0;
            let leader_ask_depth = 10.0 + noise2 * 40.0;

            let follower_return_10 = leader_return_10 * 0.7;
            let follower_return_50 = leader_return_50 * 0.7;
            let follower_imbalance = leader_imbalance * 0.6;
            let follower_avg_imbalance = follower_imbalance * 0.8;
            let follower_spread_bps = leader_spread_bps * 1.25;
            let follower_volatility = leader_volatility * 0.85;

            let price_diff_bps = (leader_return_10 - follower_return_10) * 10000.0;
            let hour_normalized = (i % 24) as f32 / 24.0;
            let day_normalized = (i % 7) as f32 / 6.0;

            features.extend_from_slice(&[
                leader_return_10,
                leader_return_50,
                leader_imbalance,
                leader_avg_imbalance,
                leader_spread_bps,
                leader_avg_spread,
                leader_volatility,
                leader_momentum,
                leader_bid_depth,
                leader_ask_depth,
                follower_return_10,
                follower_return_50,
                follower_imbalance,
                follower_avg_imbalance,
                follower_spread_bps,
                follower_volatility,
                price_diff_bps,
                cross_spread_bps,
                follower_staleness_ms,
                hour_normalized,
                day_normalized,
                0.0,
            ]);

            // Execute now probability (0-1)
            let vol_urgency = (leader_volatility * 2000.0).min(0.25);
            let spread_patience = (cross_spread_bps / 40.0).min(0.25);
            let staleness_risk = (follower_staleness_ms / 400.0).min(0.25);
            let momentum_urgency = (leader_momentum.abs() * 0.15).min(0.15);

            let execute_now_prob = (0.5 + vol_urgency + momentum_urgency
                - spread_patience
                - staleness_risk * 0.5)
                .clamp(0.15, 0.9);

            labels.push(execute_now_prob);
        }

        (features, labels)
    }
}
