//! coinbase exchange integration
//!
//! provides websocket streaming for real-time market data and rest api
//! for order management
//!
//! ## features
//!
//! - real-time ticker updates via websocket
//! - level2 orderbook data
//! - rest api for order placement and account info
//! - automatic reconnection handling
//! - sandbox support
//!
//! ## example
//!
//! ```ignore
//! use hft::exchange::coinbase::{CoinbaseWebSocket, CoinbaseClient};
//!
//! // connect to websocket
//! let (ws, mut rx) = CoinbaseWebSocket::connect(
//!     vec!["BTC-USD".to_string()],
//!     false, // use production
//! ).await?;
//!
//! // receive updates
//! while let Some(msg) = rx.recv().await {
//!     match msg {
//!         CoinbaseMessage::Ticker(ticker) => {
//!             println!("Bid: {:?}, Ask: {:?}", ticker.best_bid, ticker.best_ask);
//!         }
//!         _ => {}
//!     }
//! }
//! ```

mod rest;
mod types;
mod websocket;

pub use rest::CoinbaseClient;
pub use types::*;
pub use websocket::CoinbaseWebSocket;
