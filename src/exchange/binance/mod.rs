//! binance exchange integration
//!
//! provides websocket streaming for real-time market data and rest api
//! for order management
//!
//! ## features
//!
//! - real-time orderbook updates via websocket
//! - book ticker stream (best bid/ask)
//! - depth stream (full orderbook)
//! - rest api for order placement and account info
//! - automatic reconnection handling
//! - testnet support
//!
//! ## example
//!
//! ```ignore
//! use hft::exchange::binance::{BinanceWebSocket, BinanceClient};
//!
//! // connect to websocket
//! let (ws, mut rx) = BinanceWebSocket::connect(
//!     vec!["BTCUSDT".to_string()],
//!     false, // use mainnet
//! ).await?;
//!
//! // receive updates
//! while let Some(msg) = rx.recv().await {
//!     match msg {
//!         BinanceMessage::BookTicker(ticker) => {
//!             println!("Bid: {}, Ask: {}", ticker.best_bid, ticker.best_ask);
//!         }
//!         _ => {}
//!     }
//! }
//! ```

mod rest;
mod types;
mod websocket;

pub use rest::BinanceClient;
pub use types::*;
pub use websocket::BinanceWebSocket;
