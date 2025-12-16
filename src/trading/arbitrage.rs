//! Arbitrage execution helpers
//!
//! Contains functions for checking and executing arbitrage opportunities
//! in both paper trading and live trading modes.

use std::collections::HashMap;

#[cfg(not(feature = "ml"))]
use rust_decimal::Decimal;
use tracing::{debug, info, warn};

use crate::exchange::traits::Exchange;
use crate::execution::engine::OrderExecutor;
use crate::execution::PaperTradingEngine;
use crate::orderbook::Orderbook;
use crate::risk::RiskManager;

#[cfg(not(feature = "ml"))]
use crate::strategy::ArbitrageDetector;

#[cfg(feature = "ml")]
use crate::strategy::MlEnhancedArbitrage;

/// Check for arbitrage and execute in paper mode (non-ML version)
#[cfg(not(feature = "ml"))]
pub async fn check_and_execute_arbitrage(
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
                    bb_bid.price,
                    bb_ask.price,
                    cb_bid.price,
                    cb_ask.price,
                    spread_binance_buy,
                    spread_coinbase_buy
                );
            }
        }
    }

    // detect arbitrage
    if let Some(opp) = detector.detect(symbol, books) {
        *opportunities_count += 1;

        info!(
            "TRADE #{}: {} Buy {} @ {} -> Sell {} @ {} | profit={:.2}bps",
            opportunities_count,
            opp.symbol,
            opp.buy_exchange,
            opp.buy_price,
            opp.sell_exchange,
            opp.sell_price,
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
                info!("  -> P&L = {}", pnl);
                risk_manager.record_pnl(pnl);
            }
            (Err(e), _) => {
                warn!("Buy failed: {}", e);
            }
            (_, Err(e)) => {
                warn!("Sell failed: {}", e);
            }
        }
    }
}

/// Check for arbitrage with ML enhancement and execute in paper mode
#[cfg(feature = "ml")]
pub async fn check_and_execute_arbitrage_ml(
    symbol: &str,
    books: &HashMap<Exchange, Orderbook>,
    ml_strategy: &mut MlEnhancedArbitrage,
    paper_engine: &PaperTradingEngine,
    risk_manager: &RiskManager,
    opportunities_count: &mut u64,
) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ML_EVALUATIONS: AtomicU64 = AtomicU64::new(0);

    // need data from both exchanges
    let binance_book = books.get(&Exchange::Binance);
    let coinbase_book = books.get(&Exchange::Coinbase);

    if let (Some(bb), Some(cb)) = (binance_book, coinbase_book) {
        // check if both books have data
        if bb.best_bid_uncached().is_none() || cb.best_bid_uncached().is_none() {
            return;
        }

        // Track ML evaluations (log very rarely)
        let eval_count = ML_EVALUATIONS.fetch_add(1, Ordering::Relaxed);
        if eval_count % 10000 == 0 && eval_count > 0 {
            debug!("ML evaluated {} updates", eval_count);
        }
    }

    // detect enhanced arbitrage with ML predictions
    if let Some(enhanced_opp) = ml_strategy.detect_enhanced(symbol, books) {
        if enhanced_opp.should_execute {
            *opportunities_count += 1;

            let opp = &enhanced_opp.opportunity;
            info!(
                "TRADE #{}: {} Buy {} @ {} -> Sell {} @ {} | profit={:.2}bps ml_score={:.2}",
                opportunities_count,
                opp.symbol,
                opp.buy_exchange,
                opp.buy_price,
                opp.sell_exchange,
                opp.sell_price,
                enhanced_opp.adjusted_profit_bps,
                enhanced_opp.ml_score,
            );

            // Check for recommended delay
            let delay = enhanced_opp.recommended_delay_ms();
            if delay > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay as u64)).await;
            }

            // Execute paper trade
            let (buy, sell) = ml_strategy.detector().generate_orders(opp);
            let buy_result = paper_engine.execute_order(buy).await;
            let sell_result = paper_engine.execute_order(sell).await;

            match (buy_result, sell_result) {
                (Ok(b), Ok(s)) => {
                    let pnl =
                        (s.average_price - b.average_price) * b.filled_quantity - b.fees - s.fees;
                    info!("  -> P&L = {}", pnl);
                    risk_manager.record_pnl(pnl);
                }
                (Err(e), _) => {
                    warn!("Buy failed: {}", e);
                }
                (_, Err(e)) => {
                    warn!("Sell failed: {}", e);
                }
            }
        }
        // Don't log filtered opportunities - too spammy
    }
}
