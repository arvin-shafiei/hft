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
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::signal;
use tracing::{debug, error, info, warn};

use hft::config::{Settings, TradingMode};
use hft::exchange::binance::{BinanceClient, BinanceMessage, BinanceWebSocket};
use hft::exchange::coinbase::{CoinbaseMessage, CoinbaseWebSocket};
use hft::exchange::traits::Exchange;
use hft::exchange::ExchangeClient;
use hft::execution::engine::OrderExecutor;
use hft::execution::{ExecutionEngine, ExecutionMode, PaperTradingEngine};
use hft::orderbook::Orderbook;
use hft::risk::RiskManager;
use hft::strategy::ArbitrageDetector;

#[tokio::main]
async fn main() -> Result<()> {
    // load env vars from .env file
    let _ = dotenvy::dotenv();

    // initialize logging
    init_logging();

    info!("🚀 HFT Trading System starting...");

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

    info!("👋 HFT Trading System shutdown complete");
    Ok(())
}

/// run paper trading mode with real multi-exchange data
async fn run_paper_trading_demo(config: Settings, risk_manager: Arc<RiskManager>) -> Result<()> {
    info!("📄 Running in PAPER TRADING mode with REAL EXCHANGE DATA");
    info!("This is a simulation - no real orders will be placed");
    info!("Connecting to Binance AND Coinbase for real arbitrage detection!");

    // create paper trading execution engine
    let paper_engine = PaperTradingEngine::new();

    // create arbitrage detector with configured fees
    let mut fees = HashMap::new();
    fees.insert(Exchange::Binance, dec!(0.001)); // 0.1%
    fees.insert(Exchange::Coinbase, dec!(0.006)); // 0.6% taker fee
    fees.insert(Exchange::Kraken, dec!(0.0026));

    let detector = ArbitrageDetector::new(
        fees,
        config.trading.min_profit_bps,
        config.trading.min_quantity,
        config.trading.max_quantity,
    );

    // connect to binance websocket
    let binance_testnet = config
        .exchanges
        .binance
        .as_ref()
        .map(|b| b.testnet)
        .unwrap_or(false);

    info!(
        "Connecting to Binance {} WebSocket...",
        if binance_testnet { "testnet" } else { "mainnet" }
    );

    let symbols = config.trading.symbols.clone();
    let (mut binance_ws, mut binance_rx) =
        BinanceWebSocket::connect(symbols.clone(), binance_testnet).await?;

    // connect to coinbase websocket (use production - they don't have testnet websocket with real data)
    // convert symbols to coinbase format
    let coinbase_symbols: Vec<String> = symbols
        .iter()
        .map(|s| CoinbaseWebSocket::convert_symbol(s))
        .collect();

    info!(
        "Connecting to Coinbase WebSocket for symbols: {:?}",
        coinbase_symbols
    );

    let coinbase_sandbox = config
        .exchanges
        .coinbase
        .as_ref()
        .map(|c| c.sandbox)
        .unwrap_or(false);

    let (mut coinbase_ws, mut coinbase_rx) =
        CoinbaseWebSocket::connect(coinbase_symbols.clone(), coinbase_sandbox).await?;

    info!("Connected to both exchanges! Monitoring for arbitrage...");

    // create orderbooks for both exchanges
    let mut orderbooks: HashMap<String, HashMap<Exchange, Orderbook>> = HashMap::new();
    for symbol in &symbols {
        let mut exchange_books = HashMap::new();
        exchange_books.insert(Exchange::Binance, Orderbook::new(symbol.clone()));
        exchange_books.insert(Exchange::Coinbase, Orderbook::new(symbol.clone()));
        orderbooks.insert(symbol.clone(), exchange_books);
    }

    // counters for logging
    let mut binance_updates = 0u64;
    let mut coinbase_updates = 0u64;
    let mut opportunities_found = 0u64;

    // main event loop with graceful shutdown
    let mut shutdown = false;

    loop {
        tokio::select! {
            // handle shutdown signal
            _ = signal::ctrl_c() => {
                info!("Received shutdown signal...");
                shutdown = true;
            }

            // process binance market data
            msg = binance_rx.recv() => {
                match msg {
                    Some(BinanceMessage::BookTicker(ticker)) => {
                        binance_updates += 1;

                        // update binance orderbook
                        if let Some(books) = orderbooks.get_mut(&ticker.symbol) {
                            if let Some(book) = books.get_mut(&Exchange::Binance) {
                                book.update_bid(ticker.best_bid, ticker.best_bid_qty);
                                book.update_ask(ticker.best_ask, ticker.best_ask_qty);
                                book.set_update_info(
                                    ticker.update_id,
                                    chrono::Utc::now().timestamp_millis(),
                                );

                                risk_manager.record_data_update(Exchange::Binance, &ticker.symbol);

                                // log ticker (throttled)
                                if binance_updates % 500 == 0 {
                                    info!(
                                        "📊 Binance {}: Bid {} | Ask {}",
                                        ticker.symbol, ticker.best_bid, ticker.best_ask
                                    );
                                }

                                // check for arbitrage
                                check_and_execute_arbitrage(
                                    &ticker.symbol,
                                    books,
                                    &detector,
                                    &paper_engine,
                                    &risk_manager,
                                    &mut opportunities_found,
                                ).await;
                            }
                        }
                    }
                    Some(BinanceMessage::Connected) => {
                        info!("✅ Binance WebSocket connected");
                    }
                    Some(BinanceMessage::Disconnected) => {
                        warn!("⚠️ Binance WebSocket disconnected, will reconnect...");
                    }
                    Some(BinanceMessage::Error(e)) => {
                        error!("Binance WebSocket error: {}", e);
                    }
                    None => {
                        info!("Binance WebSocket channel closed");
                        break;
                    }
                    _ => {}
                }
            }

            // process coinbase market data
            msg = coinbase_rx.recv() => {
                match msg {
                    Some(CoinbaseMessage::Ticker(ticker)) => {
                        coinbase_updates += 1;

                        // convert coinbase symbol to binance format for lookup
                        let binance_symbol = CoinbaseWebSocket::convert_to_binance_symbol(&ticker.product_id);

                        // update coinbase orderbook
                        if let Some(books) = orderbooks.get_mut(&binance_symbol) {
                            if let Some(book) = books.get_mut(&Exchange::Coinbase) {
                                if let (Some(bid), Some(ask)) = (ticker.best_bid, ticker.best_ask) {
                                    let bid_size = ticker.best_bid_size.unwrap_or(dec!(1));
                                    let ask_size = ticker.best_ask_size.unwrap_or(dec!(1));

                                    book.update_bid(bid, bid_size);
                                    book.update_ask(ask, ask_size);
                                    book.set_update_info(
                                        ticker.sequence.unwrap_or(0),
                                        chrono::Utc::now().timestamp_millis(),
                                    );

                                    risk_manager.record_data_update(Exchange::Coinbase, &binance_symbol);

                                    // log ticker (throttled)
                                    if coinbase_updates % 100 == 0 {
                                        info!(
                                            "📊 Coinbase {}: Bid {} | Ask {}",
                                            ticker.product_id, bid, ask
                                        );
                                    }

                                    // check for arbitrage
                                    check_and_execute_arbitrage(
                                        &binance_symbol,
                                        books,
                                        &detector,
                                        &paper_engine,
                                        &risk_manager,
                                        &mut opportunities_found,
                                    ).await;
                                }
                            }
                        }
                    }
                    Some(CoinbaseMessage::Connected) => {
                        info!("✅ Coinbase WebSocket connected");
                    }
                    Some(CoinbaseMessage::Disconnected) => {
                        warn!("⚠️ Coinbase WebSocket disconnected, will reconnect...");
                    }
                    Some(CoinbaseMessage::Error(e)) => {
                        error!("Coinbase error: {} - {:?}", e.message, e.reason);
                    }
                    Some(CoinbaseMessage::Subscriptions(subs)) => {
                        info!("📡 Coinbase subscriptions confirmed: {:?}", subs.channels);
                    }
                    None => {
                        info!("Coinbase WebSocket channel closed");
                        break;
                    }
                    _ => {}
                }
            }
        }

        if shutdown {
            break;
        }

        // check risk manager health
        if !risk_manager.is_healthy() {
            error!("Risk manager unhealthy, stopping...");
            break;
        }
    }

    // print final status
    let status = risk_manager.status_summary();
    info!("═══════════════════════════════════════════════════════");
    info!("📊 Final Status:");
    info!("  Binance updates received: {}", binance_updates);
    info!("  Coinbase updates received: {}", coinbase_updates);
    info!("  Arbitrage opportunities found: {}", opportunities_found);
    info!("  Daily P&L: {}", status.daily_pnl);
    info!("  Positions: {:?}", status.positions);
    info!("  Healthy: {}", status.is_healthy);
    info!("═══════════════════════════════════════════════════════");

    // shutdown websockets
    binance_ws.shutdown();
    coinbase_ws.shutdown();

    Ok(())
}

/// check for arbitrage and execute in paper mode
async fn check_and_execute_arbitrage(
    symbol: &str,
    books: &HashMap<Exchange, Orderbook>,
    detector: &ArbitrageDetector,
    paper_engine: &PaperTradingEngine,
    risk_manager: &RiskManager,
    opportunities_count: &mut u64,
) {
    // need data from both exchanges
    let binance_book = books.get(&Exchange::Binance);
    let coinbase_book = books.get(&Exchange::Coinbase);

    if let (Some(bb), Some(cb)) = (binance_book, coinbase_book) {
        // check if both books have data
        if bb.best_bid_uncached().is_none() || cb.best_bid_uncached().is_none() {
            return;
        }

        // log price comparison periodically
        if let (Some(bb_bid), Some(bb_ask), Some(cb_bid), Some(cb_ask)) = (
            bb.best_bid_uncached(),
            bb.best_ask_uncached(),
            cb.best_bid_uncached(),
            cb.best_ask_uncached(),
        ) {
            let spread_binance_buy = cb_bid.price - bb_ask.price; // buy binance, sell coinbase
            let spread_coinbase_buy = bb_bid.price - cb_ask.price; // buy coinbase, sell binance

            // only log if there's a positive spread (potential opportunity)
            if spread_binance_buy > Decimal::ZERO || spread_coinbase_buy > Decimal::ZERO {
                debug!(
                    "{}: Binance [{}/{}] vs Coinbase [{}/{}] | Spreads: B→C={}, C→B={}",
                    symbol,
                    bb_bid.price, bb_ask.price,
                    cb_bid.price, cb_ask.price,
                    spread_binance_buy, spread_coinbase_buy
                );
            }
        }
    }

    // detect arbitrage
    if let Some(opp) = detector.detect(symbol, books) {
        *opportunities_count += 1;

        info!(
            "🎯 ARBITRAGE #{}: {} - Buy {} @ {}, Sell {} @ {} | Profit: {} ({:.2} bps)",
            opportunities_count,
            opp.symbol,
            opp.buy_exchange,
            opp.buy_price,
            opp.sell_exchange,
            opp.sell_price,
            opp.expected_profit,
            opp.profit_bps
        );

        // in paper mode, simulate execution
        let (buy, sell) = detector.generate_orders(&opp);
        let buy_result = paper_engine.execute_order(buy).await;
        let sell_result = paper_engine.execute_order(sell).await;

        match (buy_result, sell_result) {
            (Ok(b), Ok(s)) => {
                let pnl =
                    (s.average_price - b.average_price) * b.filled_quantity - b.fees - s.fees;
                info!(
                    "📊 Trade #{} executed: Bought @ {}, Sold @ {}, P&L = {}",
                    opportunities_count, b.average_price, s.average_price, pnl
                );
                risk_manager.record_pnl(pnl);
            }
            (Err(e), _) => {
                warn!("Buy order failed: {}", e);
            }
            (_, Err(e)) => {
                warn!("Sell order failed: {}", e);
            }
        }
    }
}

/// run live/testnet trading
async fn run_live_trading(
    config: Settings,
    risk_manager: Arc<RiskManager>,
    mode: ExecutionMode,
) -> Result<()> {
    info!(
        "🔴 Running in {} mode",
        if mode == ExecutionMode::Live {
            "LIVE"
        } else {
            "TESTNET"
        }
    );

    if mode == ExecutionMode::Live {
        warn!("⚠️  LIVE TRADING MODE - Real money at risk!");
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
    let mut clients: HashMap<Exchange, Arc<dyn hft::exchange::ExchangeClient>> = HashMap::new();
    clients.insert(Exchange::Binance, binance_client);

    let _execution_engine = ExecutionEngine::new(clients, risk_manager.clone(), mode);

    info!("Ready for trading!");
    info!("Press Ctrl+C to stop...");

    // wait for shutdown signal
    signal::ctrl_c().await?;

    info!("Shutting down...");
    Ok(())
}

/// create default configuration
fn create_default_config() -> Settings {
    Settings {
        app: hft::config::AppSettings {
            name: "hft".to_string(),
            environment: "development".to_string(),
            trading_mode: TradingMode::Paper,
            execute_orders: false,
        },
        trading: hft::config::TradingSettings {
            symbols: vec!["BTCUSDT".to_string(), "ETHUSDT".to_string()],
            min_profit_bps: dec!(10),
            min_quantity: dec!(0.001),
            max_quantity: dec!(0.1),
            max_data_age_ms: 1000,
            order_timeout_ms: 5000,
        },
        risk: hft::config::RiskSettings {
            max_position_size: dec!(1),
            max_daily_loss: dec!(100),
            max_orders_per_second: 10.0,
            kill_switch_enabled: true,
        },
        exchanges: hft::config::ExchangeSettings {
            binance: Some(hft::config::BinanceSettings {
                enabled: true,
                testnet: true,
                api_key: None,
                api_secret: None,
                fee_rate: None,
            }),
            coinbase: None,
            kraken: None,
        },
        logging: hft::config::LoggingSettings {
            level: "info".to_string(),
            json_format: false,
            file_path: None,
        },
    }
}

/// initialize logging
fn init_logging() {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,hft=debug"));

    tracing_subscriber::registry()
        .with(fmt::layer().with_target(true).with_thread_ids(false))
        .with(filter)
        .init();
}

/// print startup banner
fn print_startup_banner(config: &Settings) {
    info!("═══════════════════════════════════════════════════════");
    info!("  HFT Trading System v{}", env!("CARGO_PKG_VERSION"));
    info!("═══════════════════════════════════════════════════════");
    info!("  Mode:        {:?}", config.app.trading_mode);
    info!("  Environment: {}", config.app.environment);
    info!("  Symbols:     {:?}", config.trading.symbols);
    info!("  Min Profit:  {} bps", config.trading.min_profit_bps);
    info!(
        "  Max Position: {} per asset",
        config.risk.max_position_size
    );
    info!("  Max Daily Loss: {}", config.risk.max_daily_loss);
    info!("═══════════════════════════════════════════════════════");

    if config.app.trading_mode.is_live() {
        warn!("⚠️  LIVE TRADING MODE - Real money at risk!");
    } else {
        info!("✅ Safe mode - no real money at risk");
    }
}
