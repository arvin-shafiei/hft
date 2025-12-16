//! strategy detection performance benchmarks
//!
//! run with: cargo bench strategy

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};
use hft::exchange::Exchange;
use hft::orderbook::Orderbook;
use hft::strategy::ArbitrageDetector;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;

/// Benchmark arbitrage detection
fn bench_arbitrage_detection(c: &mut Criterion) {
    let mut group = c.benchmark_group("arbitrage_detection");

    // Create detector
    let mut fees = HashMap::new();
    fees.insert(Exchange::Binance, dec!(0.001));
    fees.insert(Exchange::Coinbase, dec!(0.005));
    fees.insert(Exchange::Kraken, dec!(0.0026));

    let detector = ArbitrageDetector::new(
        fees,
        dec!(10), // 10 bps minimum
        dec!(0.001),
        dec!(1.0),
    );

    // Test with different numbers of exchanges
    for num_exchanges in [2, 3].iter() {
        group.bench_with_input(
            BenchmarkId::new("detect_no_opportunity", num_exchanges),
            num_exchanges,
            |b, &num_exchanges| {
                let orderbooks = create_orderbooks_no_arb(num_exchanges);

                b.iter(|| {
                    black_box(detector.detect("BTCUSDT", &orderbooks));
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("detect_with_opportunity", num_exchanges),
            num_exchanges,
            |b, &num_exchanges| {
                let orderbooks = create_orderbooks_with_arb(num_exchanges);

                b.iter(|| {
                    black_box(detector.detect("BTCUSDT", &orderbooks));
                });
            },
        );
    }

    group.finish();
}

/// Benchmark detecting across multiple symbols
fn bench_multi_symbol_detection(c: &mut Criterion) {
    let mut group = c.benchmark_group("multi_symbol_detection");

    let mut fees = HashMap::new();
    fees.insert(Exchange::Binance, dec!(0.001));
    fees.insert(Exchange::Coinbase, dec!(0.005));

    let detector = ArbitrageDetector::new(fees, dec!(10), dec!(0.001), dec!(1.0));

    for num_symbols in [5, 10, 20].iter() {
        group.bench_with_input(
            BenchmarkId::new("detect_all", num_symbols),
            num_symbols,
            |b, &num_symbols| {
                let orderbooks_by_symbol = create_multi_symbol_orderbooks(num_symbols);

                b.iter(|| {
                    black_box(detector.detect_all(&orderbooks_by_symbol));
                });
            },
        );
    }

    group.finish();
}

/// Benchmark order generation
fn bench_order_generation(c: &mut Criterion) {
    let mut group = c.benchmark_group("order_generation");

    let mut fees = HashMap::new();
    fees.insert(Exchange::Binance, dec!(0.001));
    fees.insert(Exchange::Coinbase, dec!(0.005));

    let detector = ArbitrageDetector::new(fees, dec!(5), dec!(0.001), dec!(1.0));

    let orderbooks = create_orderbooks_with_arb(2);
    let opportunity = detector.detect("BTCUSDT", &orderbooks).unwrap();

    group.bench_function("generate_orders", |b| {
        b.iter(|| {
            black_box(detector.generate_orders(&opportunity));
        });
    });

    group.finish();
}

/// Create orderbooks without arbitrage opportunity
fn create_orderbooks_no_arb(num_exchanges: usize) -> HashMap<Exchange, Orderbook> {
    let exchanges = [Exchange::Binance, Exchange::Coinbase, Exchange::Kraken];
    let mut orderbooks = HashMap::new();

    for (i, &exchange) in exchanges.iter().take(num_exchanges).enumerate() {
        let mut book = Orderbook::new("BTCUSDT".to_string());

        // All exchanges have same prices (no arbitrage)
        let base_price = dec!(50000);
        book.update_bid(base_price, dec!(1.0));
        book.update_ask(base_price + dec!(10), dec!(1.0));
        book.set_update_info(1, chrono::Utc::now().timestamp_millis());

        orderbooks.insert(exchange, book);
    }

    orderbooks
}

/// Create orderbooks with arbitrage opportunity
fn create_orderbooks_with_arb(num_exchanges: usize) -> HashMap<Exchange, Orderbook> {
    let exchanges = [Exchange::Binance, Exchange::Coinbase, Exchange::Kraken];
    let mut orderbooks = HashMap::new();

    for (i, &exchange) in exchanges.iter().take(num_exchanges).enumerate() {
        let mut book = Orderbook::new("BTCUSDT".to_string());

        // Create price difference between exchanges
        let offset = Decimal::from(i as i64 * 50);
        book.update_bid(dec!(50000) + offset, dec!(1.0));
        book.update_ask(dec!(50010) + offset, dec!(1.0));
        book.set_update_info(1, chrono::Utc::now().timestamp_millis());

        orderbooks.insert(exchange, book);
    }

    orderbooks
}

/// Create orderbooks for multiple symbols
fn create_multi_symbol_orderbooks(
    num_symbols: usize,
) -> HashMap<String, HashMap<Exchange, Orderbook>> {
    let symbols: Vec<String> = (0..num_symbols)
        .map(|i| format!("SYMBOL{}USDT", i))
        .collect();

    let mut result = HashMap::new();

    for symbol in symbols {
        let mut exchange_books = HashMap::new();

        // Binance book
        let mut binance_book = Orderbook::new(symbol.clone());
        binance_book.update_bid(dec!(100), dec!(1.0));
        binance_book.update_ask(dec!(101), dec!(1.0));
        binance_book.set_update_info(1, chrono::Utc::now().timestamp_millis());
        exchange_books.insert(Exchange::Binance, binance_book);

        // Coinbase book with slight price difference
        let mut coinbase_book = Orderbook::new(symbol.clone());
        coinbase_book.update_bid(dec!(100.5), dec!(1.0));
        coinbase_book.update_ask(dec!(101.5), dec!(1.0));
        coinbase_book.set_update_info(1, chrono::Utc::now().timestamp_millis());
        exchange_books.insert(Exchange::Coinbase, coinbase_book);

        result.insert(symbol, exchange_books);
    }

    result
}

criterion_group!(
    benches,
    bench_arbitrage_detection,
    bench_multi_symbol_detection,
    bench_order_generation,
);
criterion_main!(benches);
