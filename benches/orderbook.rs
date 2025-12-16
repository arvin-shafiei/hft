//! orderbook performance benchmarks
//!
//! run with: cargo bench orderbook

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};
use hft::orderbook::Orderbook;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

/// Benchmark orderbook update operations
fn bench_orderbook_updates(c: &mut Criterion) {
    let mut group = c.benchmark_group("orderbook_updates");

    // Test different orderbook sizes
    for size in [100, 1000, 10000].iter() {
        group.bench_with_input(BenchmarkId::new("update_bid", size), size, |b, &size| {
            let mut book = create_orderbook_with_levels(size);
            let price = dec!(50000);
            let qty = dec!(1);

            b.iter(|| {
                book.update_bid(black_box(price), black_box(qty));
            });
        });

        group.bench_with_input(BenchmarkId::new("update_ask", size), size, |b, &size| {
            let mut book = create_orderbook_with_levels(size);
            let price = dec!(50001);
            let qty = dec!(1);

            b.iter(|| {
                book.update_ask(black_box(price), black_box(qty));
            });
        });
    }

    group.finish();
}

/// Benchmark best bid/ask queries
fn bench_orderbook_queries(c: &mut Criterion) {
    let mut group = c.benchmark_group("orderbook_queries");

    for size in [100, 1000, 10000].iter() {
        group.bench_with_input(BenchmarkId::new("best_bid", size), size, |b, &size| {
            let mut book = create_orderbook_with_levels(size);

            b.iter(|| {
                black_box(book.best_bid());
            });
        });

        group.bench_with_input(BenchmarkId::new("best_ask", size), size, |b, &size| {
            let mut book = create_orderbook_with_levels(size);

            b.iter(|| {
                black_box(book.best_ask());
            });
        });

        group.bench_with_input(BenchmarkId::new("spread", size), size, |b, &size| {
            let mut book = create_orderbook_with_levels(size);

            b.iter(|| {
                black_box(book.spread());
            });
        });
    }

    group.finish();
}

/// Benchmark VWAP calculations
fn bench_orderbook_vwap(c: &mut Criterion) {
    let mut group = c.benchmark_group("orderbook_vwap");

    for size in [100, 1000].iter() {
        group.bench_with_input(BenchmarkId::new("vwap_buy", size), size, |b, &size| {
            let book = create_orderbook_with_levels(size);
            let qty = dec!(10);

            b.iter(|| {
                black_box(book.vwap_buy(qty));
            });
        });

        group.bench_with_input(BenchmarkId::new("vwap_sell", size), size, |b, &size| {
            let book = create_orderbook_with_levels(size);
            let qty = dec!(10);

            b.iter(|| {
                black_box(book.vwap_sell(qty));
            });
        });
    }

    group.finish();
}

/// Benchmark top_bids/top_asks
fn bench_orderbook_top_levels(c: &mut Criterion) {
    let mut group = c.benchmark_group("orderbook_top_levels");

    let book = create_orderbook_with_levels(1000);

    for n in [5, 10, 20, 50].iter() {
        group.bench_with_input(BenchmarkId::new("top_bids", n), n, |b, &n| {
            b.iter(|| {
                black_box(book.top_bids(n));
            });
        });

        group.bench_with_input(BenchmarkId::new("top_asks", n), n, |b, &n| {
            b.iter(|| {
                black_box(book.top_asks(n));
            });
        });
    }

    group.finish();
}

/// Benchmark rebuild operation
fn bench_orderbook_rebuild(c: &mut Criterion) {
    let mut group = c.benchmark_group("orderbook_rebuild");

    for size in [100, 500, 1000].iter() {
        group.bench_with_input(BenchmarkId::new("rebuild", size), size, |b, &size| {
            let mut book = Orderbook::new("BTCUSDT".to_string());
            let bids: Vec<(Decimal, Decimal)> = (0..size)
                .map(|i| (dec!(50000) - Decimal::from(i), dec!(1)))
                .collect();
            let asks: Vec<(Decimal, Decimal)> = (0..size)
                .map(|i| (dec!(50001) + Decimal::from(i), dec!(1)))
                .collect();

            b.iter(|| {
                book.rebuild(black_box(bids.clone()), black_box(asks.clone()));
            });
        });
    }

    group.finish();
}

/// Helper function to create an orderbook with N levels on each side
fn create_orderbook_with_levels(levels: usize) -> Orderbook {
    let mut book = Orderbook::new("BTCUSDT".to_string());

    for i in 0..levels {
        let bid_price = dec!(50000) - Decimal::from(i as i64);
        let ask_price = dec!(50001) + Decimal::from(i as i64);
        let qty = dec!(1);

        book.update_bid(bid_price, qty);
        book.update_ask(ask_price, qty);
    }

    book
}

criterion_group!(
    benches,
    bench_orderbook_updates,
    bench_orderbook_queries,
    bench_orderbook_vwap,
    bench_orderbook_top_levels,
    bench_orderbook_rebuild,
);
criterion_main!(benches);
