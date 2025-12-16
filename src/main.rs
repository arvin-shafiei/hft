//! HFT Trading System - Entry Point
//!
//! high-frequency trading system for crypto arbitrage
//!
//! # Usage
//!
//! ```bash
//! # run in paper trading mode (default)
//! RUST_LOG=info cargo run
//!
//! # run with specific config
//! HFT_APP__TRADING_MODE=paper RUST_LOG=debug cargo run
//! ```

use anyhow::Result;
use rust_decimal_macros::dec;
use std::sync::Arc;
use tracing::{error, info, warn};

use hft::config::{Settings, TradingMode};
use hft::execution::ExecutionMode;
use hft::risk::RiskManager;
use hft::startup::{create_default_config, init_logging, print_startup_banner};
use hft::trading::{run_live_trading, run_paper_trading_demo};

#[tokio::main]
async fn main() -> Result<()> {
    // load env vars from .env file
    let _ = dotenvy::dotenv();

    // initialize logging
    init_logging();

    info!("HFT Trading System starting...");

    // load config
    let config = match Settings::load() {
        Ok(config) => config,
        Err(e) => {
            // if config file doesn't exist, use defaults for demo
            warn!("Config not found ({}), using defaults", e);
            create_default_config()
        }
    };

    // validate config
    if let Err(errors) = config.validate() {
        for err in &errors {
            error!("Config error: {}", err);
        }
        if config.app.trading_mode.is_live() {
            error!("Cannot start in LIVE mode with invalid config");
            return Ok(());
        }
        warn!(
            "Continuing with warnings in {:?} mode",
            config.app.trading_mode
        );
    }

    // display startup info
    print_startup_banner(&config);

    // initialize risk manager
    let risk_manager = Arc::new(RiskManager::new(
        config.risk.max_position_size,
        config.risk.max_position_size * dec!(10), // Total position = 10x single
        config.risk.max_daily_loss,
        config.trading.max_data_age_ms,
        config.risk.max_orders_per_second,
    ));

    // determine execution mode
    let exec_mode = match config.app.trading_mode {
        TradingMode::Paper => ExecutionMode::Paper,
        TradingMode::Testnet => ExecutionMode::Testnet,
        TradingMode::Live => ExecutionMode::Live,
    };

    info!("Execution mode: {:?}", exec_mode);

    // in paper trading mode, we can run without exchange credentials
    if exec_mode == ExecutionMode::Paper {
        run_paper_trading_demo(config, risk_manager).await?;
    } else {
        run_live_trading(config, risk_manager, exec_mode).await?;
    }

    info!("HFT Trading System shutdown complete");
    Ok(())
}
