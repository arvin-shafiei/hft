//! Startup utilities
//!
//! Contains initialization functions for logging, configuration defaults,
//! and startup banner display.

use rust_decimal_macros::dec;
use tracing::{info, warn};

use crate::config::{
    AppSettings, BinanceSettings, ExchangeSettings, LoggingSettings, RiskSettings, Settings,
    TradingMode, TradingSettings,
};

/// Initialize logging with tracing
pub fn init_logging() {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,hft=debug"));

    tracing_subscriber::registry()
        .with(fmt::layer().with_target(true).with_thread_ids(false))
        .with(filter)
        .init();
}

/// Print startup banner with configuration summary
pub fn print_startup_banner(config: &Settings) {
    info!("----------------------------------------------------");
    info!("HFT Trading System v{}", env!("CARGO_PKG_VERSION"));
    info!("----------------------------------------------------");
    info!(
        "Mode: {:?} | Env: {}",
        config.app.trading_mode, config.app.environment
    );
    info!("Symbols: {:?}", config.trading.symbols);
    info!(
        "Min profit: {} bps | Max position: {}",
        config.trading.min_profit_bps, config.risk.max_position_size
    );
    info!("----------------------------------------------------");

    if config.app.trading_mode.is_live() {
        warn!("LIVE TRADING MODE - Real money at risk!");
    }
}

/// Create default configuration for demo/development mode
pub fn create_default_config() -> Settings {
    Settings {
        app: AppSettings {
            name: "hft".to_string(),
            environment: "development".to_string(),
            trading_mode: TradingMode::Paper,
            execute_orders: false,
        },
        trading: TradingSettings {
            symbols: vec!["BTCUSDT".to_string(), "ETHUSDT".to_string()],
            min_profit_bps: dec!(10),
            min_quantity: dec!(0.001),
            max_quantity: dec!(0.1),
            max_data_age_ms: 1000,
            order_timeout_ms: 5000,
        },
        risk: RiskSettings {
            max_position_size: dec!(1),
            max_daily_loss: dec!(100),
            max_orders_per_second: 10.0,
            kill_switch_enabled: true,
        },
        exchanges: ExchangeSettings {
            binance: Some(BinanceSettings {
                enabled: true,
                testnet: true,
                api_key: None,
                api_secret: None,
                fee_rate: None,
            }),
            coinbase: None,
            kraken: None,
        },
        logging: LoggingSettings {
            level: "info".to_string(),
            json_format: false,
            file_path: None,
        },
    }
}
