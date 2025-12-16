//! Live trading mode
//!
//! Runs the trading system with real order execution on exchanges.
//! Supports both testnet and live production modes.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use tokio::signal;
use tracing::{info, warn};

use crate::config::Settings;
use crate::exchange::binance::BinanceClient;
use crate::exchange::traits::{Exchange, ExchangeClient};
use crate::execution::{ExecutionEngine, ExecutionMode};
use crate::risk::RiskManager;

/// Run live/testnet trading
pub async fn run_live_trading(
    config: Settings,
    risk_manager: Arc<RiskManager>,
    mode: ExecutionMode,
) -> Result<()> {
    info!(
        "Running in {} mode",
        if mode == ExecutionMode::Live {
            "LIVE"
        } else {
            "TESTNET"
        }
    );

    if mode == ExecutionMode::Live {
        warn!("LIVE TRADING MODE - Real money at risk!");
        warn!("Press Ctrl+C within 5 seconds to abort...");
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    }

    // get binance credentials
    let binance_config = config
        .exchanges
        .binance
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Binance configuration required for live trading"))?;

    let api_key = binance_config
        .api_key
        .clone()
        .or_else(|| std::env::var("BINANCE_API_KEY").ok())
        .ok_or_else(|| anyhow::anyhow!("Binance API key not configured"))?;

    let api_secret = binance_config
        .api_secret
        .clone()
        .or_else(|| std::env::var("BINANCE_API_SECRET").ok())
        .ok_or_else(|| anyhow::anyhow!("Binance API secret not configured"))?;

    let use_testnet = binance_config.testnet || mode == ExecutionMode::Testnet;

    // create binance client
    let binance_client = Arc::new(BinanceClient::new(api_key, api_secret, use_testnet));

    // verify connectivity
    info!("Verifying exchange connectivity...");
    let server_time = binance_client.server_time().await?;
    let local_time = chrono::Utc::now().timestamp_millis();
    let time_diff = (server_time - local_time).abs();
    info!(
        "Server time: {}, local time: {}, diff: {}ms",
        server_time, local_time, time_diff
    );

    if time_diff > 1000 {
        warn!("Time difference > 1 second, requests may fail!");
    }

    // create execution engine
    let mut clients: HashMap<Exchange, Arc<dyn crate::exchange::ExchangeClient>> = HashMap::new();
    clients.insert(Exchange::Binance, binance_client);

    let _execution_engine = ExecutionEngine::new(clients, risk_manager.clone(), mode);

    info!("Ready for trading!");
    info!("Press Ctrl+C to stop...");

    // wait for shutdown signal
    signal::ctrl_c().await?;

    info!("Shutting down...");
    Ok(())
}
