//! Bootstrap model initialization
//!
//! Creates and loads pre-trained models for the ML predictor.
//! Trains on synthetic data if no models are found on disk.

use tracing::{info, warn};

use super::models::ModelType;
use super::predictor::MlPredictor;
use super::types::PredictorConfig;

#[cfg(feature = "ml")]
use super::trainer::ModelTrainer;

/// Initialize predictor with pre-trained models from synthetic data
///
/// This function will:
/// 1. Try to load existing models from disk (models/*.json)
/// 2. If no models found, train on synthetic data and save to disk for next time
#[cfg(feature = "ml")]
pub fn create_pretrained_predictor() -> MlPredictor {
    use std::fs;
    use std::path::PathBuf;

    let config = PredictorConfig::default();
    let model_dir = PathBuf::from(&config.model_dir);

    // Create models directory if it doesn't exist
    if !model_dir.exists() {
        if let Err(e) = fs::create_dir_all(&model_dir) {
            warn!("Failed to create models directory: {}", e);
        }
    }

    let predictor = MlPredictor::new(config);

    // Try to load existing models first
    if let Ok(loaded) = predictor.load_models() {
        if loaded > 0 {
            info!("Loaded {} pre-trained model(s) from disk", loaded);
            return predictor;
        }
    }

    // Train on synthetic data if no models found
    info!("No pre-trained models found, training on synthetic data...");

    // Train microstructure model
    let trainer = ModelTrainer::new(ModelType::Microstructure)
        .max_depth(8)
        .n_trees(150);
    match trainer.train_bootstrap(8000) {
        Ok(model) => {
            // Save to disk for future runs
            let model_path = model_dir.join("microstructure.json");
            if let Err(e) = ModelTrainer::save(&model, &model_path) {
                warn!("Failed to save microstructure model: {}", e);
            } else {
                info!("Saved microstructure model to {:?}", model_path);
            }
            predictor
                .models
                .write()
                .insert(ModelType::Microstructure, model);
            info!("Trained microstructure model on synthetic data");
        }
        Err(e) => {
            warn!(
                "Failed to train microstructure model: {} (using fallback)",
                e
            );
        }
    }

    // Train toxicity model
    let trainer = ModelTrainer::new(ModelType::Toxicity)
        .max_depth(6)
        .n_trees(100);
    match trainer.train_bootstrap(8000) {
        Ok(model) => {
            let model_path = model_dir.join("toxicity.json");
            if let Err(e) = ModelTrainer::save(&model, &model_path) {
                warn!("Failed to save toxicity model: {}", e);
            } else {
                info!("Saved toxicity model to {:?}", model_path);
            }
            predictor.models.write().insert(ModelType::Toxicity, model);
            info!("Trained toxicity model on synthetic data");
        }
        Err(e) => {
            warn!("Failed to train toxicity model: {} (using fallback)", e);
        }
    }

    // Train execution timing model
    let trainer = ModelTrainer::new(ModelType::ExecutionTiming)
        .max_depth(6)
        .n_trees(100);
    match trainer.train_bootstrap(8000) {
        Ok(model) => {
            let model_path = model_dir.join("timing.json");
            if let Err(e) = ModelTrainer::save(&model, &model_path) {
                warn!("Failed to save timing model: {}", e);
            } else {
                info!("Saved timing model to {:?}", model_path);
            }
            predictor
                .models
                .write()
                .insert(ModelType::ExecutionTiming, model);
            info!("Trained execution timing model on synthetic data");
        }
        Err(e) => {
            warn!("Failed to train timing model: {} (using fallback)", e);
        }
    }

    info!(
        "ML predictor initialized with {} models",
        predictor.loaded_model_count()
    );
    predictor
}
