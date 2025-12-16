//! Machine Learning module for AI-enhanced HFT decisions
//!
//! This module provides ML-based predictions for:
//! - Microstructure prediction (will the other exchange follow?)
//! - Order toxicity detection (informed vs uninformed flow)
//! - Optimal execution timing (execute now vs wait)
//!
//! ## Module Structure
//!
//! - `types`: Output types and configurations (ToxicityScore, ExecutionTiming, etc.)
//! - `features`: Feature extraction from orderbook state
//! - `models`: Model types and configurations
//! - `predictor`: Core ML predictor implementation
//! - `trainer`: Model training utilities (with `ml` feature)
//! - `bootstrap`: Pre-trained model initialization (with `ml` feature)
//!
//! ## Performance Targets
//! - Inference: <5ms per prediction
//! - Model size: 1-10MB
//! - Features: ~20 input features from orderbook state
//!
//! ## Example
//!
//! ```ignore
//! use hft::ml::{FeatureExtractor, MlPredictor, PredictorConfig};
//!
//! // Create predictor with trained models
//! let predictor = MlPredictor::load("models/")?;
//!
//! // Extract features from orderbook state
//! let features = FeatureExtractor::extract(&coinbase_book, &kraken_book, &history);
//!
//! // Get predictions
//! let microstructure = predictor.predict_follow(&features)?;
//! let toxicity = predictor.predict_toxicity(&features)?;
//! let timing = predictor.predict_timing(&features)?;
//! ```

pub mod features;
pub mod models;
pub mod predictor;
pub mod types;

#[cfg(feature = "ml")]
pub mod bootstrap;
#[cfg(feature = "ml")]
pub mod trainer;

// Re-export feature extraction types
pub use features::{FeatureExtractor, MarketFeatures, OrderbookSnapshot};

// Re-export model types
pub use models::{ModelConfig, ModelType, PredictionOutput};

// Re-export prediction types
pub use types::{ExecutionTiming, PredictorConfig, ToxicityScore};

// Re-export core predictor
pub use predictor::MlPredictor;

// Re-export training and bootstrap (with ml feature)
#[cfg(feature = "ml")]
pub use bootstrap::create_pretrained_predictor;
#[cfg(feature = "ml")]
pub use trainer::{ModelTrainer, TrainedModel};
