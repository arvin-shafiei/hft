//! exchange integration modules
//!
//! this module provides a unified interface to interact with various
//! cryptocurrency exchanges. each exchange has its own submodule with
//! specific implementations
//!
//! ## supported exchanges
//!
//! - [`binance`] - binance exchange (spot trading)
//! - [`coinbase`] - coinbase exchange (spot trading)
//!
//! ## usage
//!
//! all exchanges implement the [`ExchangeClient`](traits::ExchangeClient) trait,
//! allowing strategies to work with any exchange without modification

pub mod binance;
pub mod coinbase;
pub mod traits;

pub use traits::{
    Exchange, ExchangeClient, Order, OrderResult, OrderStatus, OrderType, Side, Ticker,
};
