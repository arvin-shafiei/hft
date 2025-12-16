//! config settings and loading logic

use config::{Config, ConfigError, Environment, File};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::path::Path;

use crate::exchange::Exchange;

/// root config structure
#[derive(Debug, Clone, Deserialize)]
pub struct Settings {
    /// general app settings
    pub app: AppSettings,
    /// trading settings
    pub trading: TradingSettings,
    /// risk management settings
    pub risk: RiskSettings,
    /// exchange-specific settings
    pub exchanges: ExchangeSettings,
    /// logging settings
    pub logging: LoggingSettings,
}

/// general app settings
#[derive(Debug, Clone, Deserialize)]
pub struct AppSettings {
    /// app name
    #[serde(default = "default_app_name")]
    pub name: String,
    /// environment: development, staging, production
    #[serde(default = "default_environment")]
    pub environment: String,
    /// trading mode: paper, testnet, live
    #[serde(default = "default_trading_mode")]
    pub trading_mode: TradingMode,
    /// whether to actually execute orders
    #[serde(default)]
    pub execute_orders: bool,
}

fn default_app_name() -> String {
    "hft".to_string()
}

fn default_environment() -> String {
    "development".to_string()
}

fn default_trading_mode() -> TradingMode {
    TradingMode::Paper
}

/// trading mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TradingMode {
    /// simulated trading, no real orders
    Paper,
    /// trading on exchange testnet
    Testnet,
    /// live trading with real money
    Live,
}

impl TradingMode {
    pub fn is_live(&self) -> bool {
        matches!(self, TradingMode::Live)
    }

    pub fn is_safe(&self) -> bool {
        matches!(self, TradingMode::Paper | TradingMode::Testnet)
    }
}

/// trading config
#[derive(Debug, Clone, Deserialize)]
pub struct TradingSettings {
    /// trading pairs to monitor
    pub symbols: Vec<String>,
    /// minimum profit in basis points to trigger trade
    #[serde(with = "rust_decimal::serde::str")]
    pub min_profit_bps: Decimal,
    /// minimum trade quantity (base asset)
    #[serde(with = "rust_decimal::serde::str")]
    pub min_quantity: Decimal,
    /// maximum trade quantity (base asset)
    #[serde(with = "rust_decimal::serde::str")]
    pub max_quantity: Decimal,
    /// max orderbook age before considering stale (ms)
    #[serde(default = "default_max_data_age_ms")]
    pub max_data_age_ms: u64,
    /// order timeout (ms)
    #[serde(default = "default_order_timeout_ms")]
    pub order_timeout_ms: u64,
}

fn default_max_data_age_ms() -> u64 {
    1000 // 1 second
}

fn default_order_timeout_ms() -> u64 {
    5000 // 5 seconds
}

/// risk management config
#[derive(Debug, Clone, Deserialize)]
pub struct RiskSettings {
    /// max position size per asset (in base currency)
    #[serde(with = "rust_decimal::serde::str")]
    pub max_position_size: Decimal,
    /// max daily loss before kill switch activates
    #[serde(with = "rust_decimal::serde::str")]
    pub max_daily_loss: Decimal,
    /// max number of orders per second
    #[serde(default = "default_max_orders_per_second")]
    pub max_orders_per_second: f64,
    /// kill switch enabled
    #[serde(default = "default_kill_switch_enabled")]
    pub kill_switch_enabled: bool,
}

fn default_max_orders_per_second() -> f64 {
    10.0
}

fn default_kill_switch_enabled() -> bool {
    true
}

/// exchange-specific settings
#[derive(Debug, Clone, Deserialize)]
pub struct ExchangeSettings {
    /// binance config
    pub binance: Option<BinanceSettings>,
    /// coinbase config
    pub coinbase: Option<CoinbaseSettings>,
    /// kraken config
    pub kraken: Option<KrakenSettings>,
}

/// binance-specific settings
#[derive(Debug, Clone, Deserialize)]
pub struct BinanceSettings {
    /// enable this exchange
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// use testnet
    #[serde(default)]
    pub testnet: bool,
    /// api key (prefer environment variable)
    pub api_key: Option<String>,
    /// api secret (prefer environment variable)
    pub api_secret: Option<String>,
    /// custom fee rate (if different from default)
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub fee_rate: Option<Decimal>,
}

fn default_enabled() -> bool {
    true
}

/// coinbase-specific settings
#[derive(Debug, Clone, Deserialize)]
pub struct CoinbaseSettings {
    /// enable this exchange
    #[serde(default)]
    pub enabled: bool,
    /// use sandbox
    #[serde(default)]
    pub sandbox: bool,
    /// api key
    pub api_key: Option<String>,
    /// api secret
    pub api_secret: Option<String>,
    /// passphrase
    pub passphrase: Option<String>,
    /// custom fee rate
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub fee_rate: Option<Decimal>,
}

/// kraken-specific settings
#[derive(Debug, Clone, Deserialize)]
pub struct KrakenSettings {
    /// enable this exchange
    #[serde(default)]
    pub enabled: bool,
    /// api key
    pub api_key: Option<String>,
    /// api secret
    pub api_secret: Option<String>,
    /// custom fee rate
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub fee_rate: Option<Decimal>,
}

/// logging config
#[derive(Debug, Clone, Deserialize)]
pub struct LoggingSettings {
    /// log level: trace, debug, info, warn, error
    #[serde(default = "default_log_level")]
    pub level: String,
    /// enable json format
    #[serde(default)]
    pub json_format: bool,
    /// log file path (none = stdout only)
    pub file_path: Option<String>,
}

fn default_log_level() -> String {
    "info".to_string()
}

impl Settings {
    /// load settings from config files and environment variables
    ///
    /// loading order (later sources override earlier):
    /// 1. `config/default.toml`
    /// 2. `config/{APP_ENVIRONMENT}.toml` (if APP_ENVIRONMENT is set)
    /// 3. environment variables prefixed with `HFT_`
    ///
    /// # example environment variables
    ///
    /// - `HFT_APP__TRADING_MODE=live`
    /// - `HFT_TRADING__MIN_PROFIT_BPS=10`
    /// - `HFT_EXCHANGES__BINANCE__API_KEY=xxx`
    pub fn load() -> Result<Self, ConfigError> {
        Self::load_from_path("config")
    }

    /// load settings from a specific config directory
    pub fn load_from_path<P: AsRef<Path>>(config_dir: P) -> Result<Self, ConfigError> {
        let config_dir = config_dir.as_ref();

        let mut builder = Config::builder();

        // 1. load default config
        let default_path = config_dir.join("default.toml");
        if default_path.exists() {
            builder = builder.add_source(File::from(default_path));
        }

        // 2. load environment-specific config
        if let Ok(env) = std::env::var("APP_ENVIRONMENT") {
            let env_path = config_dir.join(format!("{}.toml", env));
            if env_path.exists() {
                builder = builder.add_source(File::from(env_path));
            }
        }

        // 3. load environment variables with HFT_ prefix
        // use __ as separator for nested values (e.g., HFT_TRADING__MIN_PROFIT_BPS)
        builder = builder.add_source(
            Environment::with_prefix("HFT")
                .separator("__")
                .try_parsing(true),
        );

        // build and deserialize
        let config = builder.build()?;
        config.try_deserialize()
    }

    /// get enabled exchanges
    pub fn enabled_exchanges(&self) -> Vec<Exchange> {
        let mut exchanges = Vec::new();

        if let Some(ref binance) = self.exchanges.binance {
            if binance.enabled {
                exchanges.push(Exchange::Binance);
            }
        }

        if let Some(ref coinbase) = self.exchanges.coinbase {
            if coinbase.enabled {
                exchanges.push(Exchange::Coinbase);
            }
        }

        if let Some(ref kraken) = self.exchanges.kraken {
            if kraken.enabled {
                exchanges.push(Exchange::Kraken);
            }
        }

        exchanges
    }

    /// validate settings and return errors if invalid
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();

        // validate trading settings
        if self.trading.symbols.is_empty() {
            errors.push("No trading symbols configured".to_string());
        }

        if self.trading.min_profit_bps <= Decimal::ZERO {
            errors.push("min_profit_bps must be positive".to_string());
        }

        if self.trading.min_quantity <= Decimal::ZERO {
            errors.push("min_quantity must be positive".to_string());
        }

        if self.trading.max_quantity < self.trading.min_quantity {
            errors.push("max_quantity must be >= min_quantity".to_string());
        }

        // validate risk settings
        if self.risk.max_position_size <= Decimal::ZERO {
            errors.push("max_position_size must be positive".to_string());
        }

        if self.risk.max_daily_loss <= Decimal::ZERO {
            errors.push("max_daily_loss must be positive".to_string());
        }

        // warn about live mode
        if self.app.trading_mode.is_live() && self.app.execute_orders {
            tracing::warn!("⚠️  Running in LIVE mode with order execution ENABLED!");
        }

        // check at least one exchange enabled
        if self.enabled_exchanges().is_empty() {
            errors.push("No exchanges enabled".to_string());
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn test_trading_mode() {
        assert!(TradingMode::Paper.is_safe());
        assert!(TradingMode::Testnet.is_safe());
        assert!(!TradingMode::Live.is_safe());
        assert!(TradingMode::Live.is_live());
    }

    #[test]
    fn test_enabled_exchanges() {
        use crate::exchange::Exchange;

        let mut settings = Settings {
            app: AppSettings {
                name: "test".to_string(),
                environment: "test".to_string(),
                trading_mode: TradingMode::Paper,
                execute_orders: false,
            },
            trading: TradingSettings {
                symbols: vec!["BTCUSDT".to_string()],
                min_profit_bps: dec!(10),
                min_quantity: dec!(0.001),
                max_quantity: dec!(1.0),
                max_data_age_ms: 1000,
                order_timeout_ms: 5000,
            },
            risk: RiskSettings {
                max_position_size: dec!(10),
                max_daily_loss: dec!(1000),
                max_orders_per_second: 10.0,
                kill_switch_enabled: true,
            },
            exchanges: ExchangeSettings {
                binance: Some(BinanceSettings {
                    enabled: true,
                    testnet: false,
                    api_key: None,
                    api_secret: None,
                    fee_rate: None,
                }),
                coinbase: Some(CoinbaseSettings {
                    enabled: false,
                    sandbox: false,
                    api_key: None,
                    api_secret: None,
                    passphrase: None,
                    fee_rate: None,
                }),
                kraken: None,
            },
            logging: LoggingSettings {
                level: "info".to_string(),
                json_format: false,
                file_path: None,
            },
        };

        let enabled = settings.enabled_exchanges();
        assert_eq!(enabled.len(), 1);
        assert_eq!(enabled[0], Exchange::Binance);

        // Enable coinbase
        settings.exchanges.coinbase.as_mut().unwrap().enabled = true;
        let enabled = settings.enabled_exchanges();
        assert_eq!(enabled.len(), 2);
    }

    #[test]
    fn test_settings_validate() {
        let settings = Settings {
            app: AppSettings {
                name: "test".to_string(),
                environment: "test".to_string(),
                trading_mode: TradingMode::Paper,
                execute_orders: false,
            },
            trading: TradingSettings {
                symbols: vec!["BTCUSDT".to_string()],
                min_profit_bps: dec!(10),
                min_quantity: dec!(0.001),
                max_quantity: dec!(1.0),
                max_data_age_ms: 1000,
                order_timeout_ms: 5000,
            },
            risk: RiskSettings {
                max_position_size: dec!(10),
                max_daily_loss: dec!(1000),
                max_orders_per_second: 10.0,
                kill_switch_enabled: true,
            },
            exchanges: ExchangeSettings {
                binance: Some(BinanceSettings {
                    enabled: true,
                    testnet: false,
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
        };

        // Should validate successfully
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn test_settings_validate_errors() {
        let settings = Settings {
            app: AppSettings {
                name: "test".to_string(),
                environment: "test".to_string(),
                trading_mode: TradingMode::Paper,
                execute_orders: false,
            },
            trading: TradingSettings {
                symbols: vec![], // Empty symbols
                min_profit_bps: dec!(-1), // Negative
                min_quantity: dec!(0.001),
                max_quantity: dec!(0.0001), // Max < min
                max_data_age_ms: 1000,
                order_timeout_ms: 5000,
            },
            risk: RiskSettings {
                max_position_size: dec!(10),
                max_daily_loss: dec!(1000),
                max_orders_per_second: 10.0,
                kill_switch_enabled: true,
            },
            exchanges: ExchangeSettings {
                binance: None,
                coinbase: None,
                kraken: None, // No exchanges enabled
            },
            logging: LoggingSettings {
                level: "info".to_string(),
                json_format: false,
                file_path: None,
            },
        };

        let validation = settings.validate();
        assert!(validation.is_err());
        let errors = validation.unwrap_err();
        assert!(errors.len() >= 3); // Should have multiple errors
    }
}
