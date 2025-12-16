//! orderbook management module
//!
//! maintains real-time orderbook state for each exchange and symbol pair
//! uses efficient data structures optimized for frequent updates and
//! best bid/ask queries
//!
//! ## performance characteristics
//!
//! | operation | time complexity |
//! |-----------|-----------------|
//! | update price level | O(log n) |
//! | best bid/ask | O(1) with caching |
//! | top N levels | O(N) |
//! | vwap calculation | O(N) |
//!
//! ## example
//!
//! ```
//! use hft::orderbook::Orderbook;
//! use rust_decimal_macros::dec;
//!
//! let mut book = Orderbook::new("BTCUSDT".to_string());
//!
//! // update bid levels
//! book.update_bid(dec!(50000), dec!(1.5));
//! book.update_bid(dec!(49999), dec!(2.0));
//!
//! // update ask levels
//! book.update_ask(dec!(50001), dec!(1.0));
//! book.update_ask(dec!(50002), dec!(0.5));
//!
//! // query best prices
//! assert_eq!(book.best_bid().unwrap().price, dec!(50000));
//! assert_eq!(book.best_ask().unwrap().price, dec!(50001));
//! assert_eq!(book.spread().unwrap(), dec!(1));
//! ```

mod book;

pub use book::{Orderbook, OrderbookLevel};
