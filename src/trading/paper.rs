//! Paper trading mode
//!
//! Runs the trading system in simulation mode with real market data
//! from connected exchanges but without executing real orders.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use rust_decimal_macros::dec;
use tokio::signal;
use tracing::{debug, error, info, warn};

use crate::config::Settings;
use crate::exchange::binance::{BinanceMessage, BinanceWebSocket};
use crate::exchange::coinbase::{CoinbaseMessage, CoinbaseWebSocket};
use crate::exchange::traits::Exchange;
use crate::execution::PaperTradingEngine;
use crate::orderbook::Orderbook;
use crate::risk::RiskManager;
use crate::strategy::ArbitrageDetector;

#[cfg(feature = "ml")]
use crate::ml::create_pretrained_predictor;
#[cfg(feature = "ml")]
use crate::strategy::{MlArbitrageConfig, MlEnhancedArbitrage};

#[cfg(feature = "ml")]
use super::arbitrage::check_and_execute_arbitrage_ml;
#[cfg(not(feature = "ml"))]
use super::arbitrage::check_and_execute_arbitrage;

/// Run paper trading mode with real multi-exchange data
pub async fn run_paper_trading_demo(
    config: Settings,
    risk_manager: Arc<RiskManager>,
) -> Result<()> {
    info!("Running in PAPER TRADING mode with real exchange data");

    // Log ML status
    #[cfg(feature = "ml")]
    info!("ML-Enhanced Strategy ENABLED (SmartCore predictions)");
    #[cfg(not(feature = "ml"))]
    info!("Basic Strategy - ML not enabled (use --features ml)");

    // create paper trading execution engine
    let paper_engine = PaperTradingEngine::new();

    // create arbitrage detector with configured fees
    let mut fees = HashMap::new();
    fees.insert(Exchange::Binance, dec!(0.001)); // 0.1%
    fees.insert(Exchange::Coinbase, dec!(0.006)); // 0.6% taker fee
    fees.insert(Exchange::Kraken, dec!(0.0026));

    #[cfg(not(feature = "ml"))]
    let detector = ArbitrageDetector::new(
        fees.clone(),
        config.trading.min_profit_bps,
        config.trading.min_quantity,
        config.trading.max_quantity,
    );

    // Create ML-enhanced strategy when feature is enabled
    #[cfg(feature = "ml")]
    let mut ml_strategy = {
        let predictor = std::sync::Arc::new(create_pretrained_predictor());
        let ml_config = MlArbitrageConfig::default();
        // Use low threshold (1 bps) so detector finds opportunities, ML filters them properly
        let ml_detector = ArbitrageDetector::new(
            fees.clone(),
            dec!(1),
            config.trading.min_quantity,
            config.trading.max_quantity,
        );
        MlEnhancedArbitrage::new(ml_detector, predictor, ml_config)
    };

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

    // connect to coinbase websocket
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

    // ML status logging
    #[cfg(feature = "ml")]
    let mut last_ml_status_log = std::time::Instant::now();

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

                                // log ticker (heavily throttled)
                                if binance_updates % 5000 == 0 {
                                    info!(
                                        "Binance {}: {} / {}",
                                        ticker.symbol, ticker.best_bid, ticker.best_ask
                                    );
                                }

                                // check for arbitrage
                                #[cfg(feature = "ml")]
                                {
                                    if let Some(book) = books.get(&Exchange::Binance) {
                                        ml_strategy.update_orderbook(Exchange::Binance, book);
                                    }
                                    check_and_execute_arbitrage_ml(
                                        &ticker.symbol,
                                        books,
                                        &mut ml_strategy,
                                        &paper_engine,
                                        &risk_manager,
                                        &mut opportunities_found,
                                    ).await;
                                }
                                #[cfg(not(feature = "ml"))]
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
                        info!("Binance WebSocket connected");
                    }
                    Some(BinanceMessage::Disconnected) => {
                        warn!("Binance WebSocket disconnected, will reconnect...");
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

                                    // log ticker (heavily throttled)
                                    if coinbase_updates % 1000 == 0 {
                                        info!(
                                            "Coinbase {}: {} / {}",
                                            ticker.product_id, bid, ask
                                        );
                                    }

                                    // check for arbitrage
                                    #[cfg(feature = "ml")]
                                    {
                                        if let Some(book) = books.get(&Exchange::Coinbase) {
                                            ml_strategy.update_orderbook(Exchange::Coinbase, book);
                                        }
                                        check_and_execute_arbitrage_ml(
                                            &binance_symbol,
                                            books,
                                            &mut ml_strategy,
                                            &paper_engine,
                                            &risk_manager,
                                            &mut opportunities_found,
                                        ).await;
                                    }
                                    #[cfg(not(feature = "ml"))]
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
                        info!("Coinbase WebSocket connected");
                    }
                    Some(CoinbaseMessage::Disconnected) => {
                        warn!("Coinbase WebSocket disconnected, will reconnect...");
                    }
                    Some(CoinbaseMessage::Error(e)) => {
                        error!("Coinbase error: {} - {:?}", e.message, e.reason);
                    }
                    Some(CoinbaseMessage::Subscriptions(subs)) => {
                        debug!("Coinbase subscriptions: {:?}", subs.channels);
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

        // Log ML status periodically (every 30 seconds)
        #[cfg(feature = "ml")]
        {
            if last_ml_status_log.elapsed() > std::time::Duration::from_secs(30) {
                let (detected, filtered, executed, _) = ml_strategy.get_stats();
                info!(
                    "ML: {} detected, {} filtered, {} approved ({:.1}% filter rate)",
                    detected,
                    filtered,
                    executed,
                    ml_strategy.filter_rate()
                );
                last_ml_status_log = std::time::Instant::now();
            }
        }

        // check risk manager health
        if !risk_manager.is_healthy() {
            error!("Risk manager unhealthy, stopping...");
            break;
        }
    }

    // print final status
    let status = risk_manager.status_summary();
    info!("--- Final Status ---");
    info!(
        "Binance updates: {}, Coinbase updates: {}",
        binance_updates, coinbase_updates
    );
    info!(
        "Opportunities found: {}, Daily P&L: {}",
        opportunities_found, status.daily_pnl
    );

    // ML stats when enabled
    #[cfg(feature = "ml")]
    {
        let (detected, filtered, executed, latency) = ml_strategy.get_stats();
        info!(
            "ML: {} detected, {} filtered, {} approved, {:.1}% filter rate, {}us avg latency",
            detected,
            filtered,
            executed,
            ml_strategy.filter_rate(),
            latency / detected.max(1)
        );
    }

    // shutdown websockets
    binance_ws.shutdown();
    coinbase_ws.shutdown();

    Ok(())
}
