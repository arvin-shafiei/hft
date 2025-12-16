//! core orderbook implementation using BTreeMap for efficient sorted access

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// a single price level in the orderbook
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct OrderbookLevel {
    /// price at this level
    pub price: Decimal,
    /// total quantity at this level
    pub quantity: Decimal,
}

impl OrderbookLevel {
    /// create a new orderbook level
    #[inline]
    pub fn new(price: Decimal, quantity: Decimal) -> Self {
        Self { price, quantity }
    }

    /// calculate notional value (price * quantity)
    #[inline]
    pub fn notional(&self) -> Decimal {
        self.price * self.quantity
    }
}

/// a limit orderbook for a single trading pair
///
/// maintains sorted bid and ask levels with O(log n) updates and O(1) best price queries
#[derive(Debug)]
pub struct Orderbook {
    /// symbol for this orderbook (e.g., "BTCUSDT")
    pub symbol: String,
    /// bid levels, sorted descending by price (highest first)
    /// using Reverse<Decimal> as key to get descending order in BTreeMap
    bids: BTreeMap<Reverse<Decimal>, Decimal>,
    /// ask levels, sorted ascending by price (lowest first)
    asks: BTreeMap<Decimal, Decimal>,
    /// last update id from exchange (for sequence validation)
    pub last_update_id: u64,
    /// timestamp of last update (unix ms)
    pub last_update_time: i64,
    /// cached best bid for O(1) access
    cached_best_bid: Option<OrderbookLevel>,
    /// cached best ask for O(1) access
    cached_best_ask: Option<OrderbookLevel>,
    /// flag indicating cache needs refresh
    cache_dirty: bool,
}

impl Orderbook {
    /// create a new empty orderbook for the given symbol
    pub fn new(symbol: String) -> Self {
        Self {
            symbol,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            last_update_id: 0,
            last_update_time: 0,
            cached_best_bid: None,
            cached_best_ask: None,
            cache_dirty: true,
        }
    }

    /// update a bid price level
    ///
    /// if quantity is zero, the level is removed
    /// if quantity is non-zero, the level is inserted or updated
    #[inline]
    pub fn update_bid(&mut self, price: Decimal, quantity: Decimal) {
        if quantity.is_zero() {
            self.bids.remove(&Reverse(price));
        } else {
            self.bids.insert(Reverse(price), quantity);
        }
        self.cache_dirty = true;
    }

    /// update an ask price level
    ///
    /// if quantity is zero, the level is removed
    /// if quantity is non-zero, the level is inserted or updated
    #[inline]
    pub fn update_ask(&mut self, price: Decimal, quantity: Decimal) {
        if quantity.is_zero() {
            self.asks.remove(&price);
        } else {
            self.asks.insert(price, quantity);
        }
        self.cache_dirty = true;
    }

    /// refresh the cached best bid/ask values
    #[inline]
    fn refresh_cache(&mut self) {
        if !self.cache_dirty {
            return;
        }

        self.cached_best_bid = self
            .bids
            .iter()
            .next()
            .map(|(Reverse(price), qty)| OrderbookLevel::new(*price, *qty));

        self.cached_best_ask = self
            .asks
            .iter()
            .next()
            .map(|(price, qty)| OrderbookLevel::new(*price, *qty));

        self.cache_dirty = false;
    }

    /// Get the best bid (highest buy price).
    ///
    /// Returns `None` if no bids exist.
    #[inline]
    pub fn best_bid(&mut self) -> Option<OrderbookLevel> {
        self.refresh_cache();
        self.cached_best_bid
    }

    /// Get the best ask (lowest sell price).
    ///
    /// Returns `None` if no asks exist.
    #[inline]
    pub fn best_ask(&mut self) -> Option<OrderbookLevel> {
        self.refresh_cache();
        self.cached_best_ask
    }

    /// Get the best bid without mutable access (may be stale)
    #[inline]
    pub fn best_bid_uncached(&self) -> Option<OrderbookLevel> {
        self.bids
            .iter()
            .next()
            .map(|(Reverse(price), qty)| OrderbookLevel::new(*price, *qty))
    }

    /// Get the best ask without mutable access (may be stale)
    #[inline]
    pub fn best_ask_uncached(&self) -> Option<OrderbookLevel> {
        self.asks
            .iter()
            .next()
            .map(|(price, qty)| OrderbookLevel::new(*price, *qty))
    }

    /// Calculate the bid-ask spread.
    ///
    /// Returns `None` if either side is empty.
    #[inline]
    pub fn spread(&mut self) -> Option<Decimal> {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => Some(ask.price - bid.price),
            _ => None,
        }
    }

    /// Calculate spread as basis points of mid price
    #[inline]
    pub fn spread_bps(&mut self) -> Option<Decimal> {
        let bid = self.best_bid()?;
        let ask = self.best_ask()?;
        let mid = (bid.price + ask.price) / rust_decimal_macros::dec!(2);
        if mid.is_zero() {
            return None;
        }
        let spread = ask.price - bid.price;
        Some((spread / mid) * rust_decimal_macros::dec!(10000))
    }

    /// Get the mid price
    #[inline]
    pub fn mid_price(&mut self) -> Option<Decimal> {
        let bid = self.best_bid()?;
        let ask = self.best_ask()?;
        Some((bid.price + ask.price) / rust_decimal_macros::dec!(2))
    }

    /// Get top N bid levels (highest prices first)
    pub fn top_bids(&self, n: usize) -> Vec<OrderbookLevel> {
        self.bids
            .iter()
            .take(n)
            .map(|(Reverse(price), qty)| OrderbookLevel::new(*price, *qty))
            .collect()
    }

    /// Get top N ask levels (lowest prices first)
    pub fn top_asks(&self, n: usize) -> Vec<OrderbookLevel> {
        self.asks
            .iter()
            .take(n)
            .map(|(price, qty)| OrderbookLevel::new(*price, *qty))
            .collect()
    }

    /// Calculate volume-weighted average price (VWAP) for buying a target quantity.
    ///
    /// This simulates what price you would pay to buy `target_qty` using market order.
    ///
    /// Returns `None` if there's insufficient liquidity.
    pub fn vwap_buy(&self, target_qty: Decimal) -> Option<Decimal> {
        let mut remaining = target_qty;
        let mut total_cost = Decimal::ZERO;

        for (price, qty) in &self.asks {
            let fill_qty = remaining.min(*qty);
            total_cost += *price * fill_qty;
            remaining -= fill_qty;

            if remaining.is_zero() {
                break;
            }
        }

        if remaining.is_zero() {
            Some(total_cost / target_qty)
        } else {
            None // Insufficient liquidity
        }
    }

    /// Calculate volume-weighted average price (VWAP) for selling a target quantity.
    ///
    /// This simulates what price you would receive to sell `target_qty` using market order.
    ///
    /// Returns `None` if there's insufficient liquidity.
    pub fn vwap_sell(&self, target_qty: Decimal) -> Option<Decimal> {
        let mut remaining = target_qty;
        let mut total_revenue = Decimal::ZERO;

        for (Reverse(price), qty) in &self.bids {
            let fill_qty = remaining.min(*qty);
            total_revenue += *price * fill_qty;
            remaining -= fill_qty;

            if remaining.is_zero() {
                break;
            }
        }

        if remaining.is_zero() {
            Some(total_revenue / target_qty)
        } else {
            None // Insufficient liquidity
        }
    }

    /// Get total bid depth (sum of all bid quantities)
    pub fn total_bid_depth(&self) -> Decimal {
        self.bids.values().copied().sum()
    }

    /// Get total ask depth (sum of all ask quantities)
    pub fn total_ask_depth(&self) -> Decimal {
        self.asks.values().copied().sum()
    }

    /// Get bid depth up to a price distance from best bid
    pub fn bid_depth_within(&mut self, price_distance: Decimal) -> Decimal {
        let best_bid_price = match self.best_bid() {
            Some(level) => level.price,
            None => return Decimal::ZERO,
        };

        let min_price = best_bid_price - price_distance;
        self.bids
            .iter()
            .take_while(|(Reverse(price), _)| *price >= min_price)
            .map(|(_, qty)| qty)
            .sum()
    }

    /// Get ask depth up to a price distance from best ask
    pub fn ask_depth_within(&mut self, price_distance: Decimal) -> Decimal {
        let best_ask_price = match self.best_ask() {
            Some(level) => level.price,
            None => return Decimal::ZERO,
        };

        let max_price = best_ask_price + price_distance;
        self.asks
            .iter()
            .take_while(|(price, _)| **price <= max_price)
            .map(|(_, qty)| qty)
            .sum()
    }

    /// Clear all levels and rebuild from a snapshot
    pub fn rebuild(
        &mut self,
        bids: impl IntoIterator<Item = (Decimal, Decimal)>,
        asks: impl IntoIterator<Item = (Decimal, Decimal)>,
    ) {
        self.bids.clear();
        self.asks.clear();

        for (price, qty) in bids {
            if !qty.is_zero() {
                self.bids.insert(Reverse(price), qty);
            }
        }

        for (price, qty) in asks {
            if !qty.is_zero() {
                self.asks.insert(price, qty);
            }
        }

        self.cache_dirty = true;
    }

    /// Clear the orderbook
    pub fn clear(&mut self) {
        self.bids.clear();
        self.asks.clear();
        self.last_update_id = 0;
        self.last_update_time = 0;
        self.cache_dirty = true;
    }

    /// Check if orderbook is empty
    pub fn is_empty(&self) -> bool {
        self.bids.is_empty() && self.asks.is_empty()
    }

    /// Get number of bid levels
    pub fn bid_levels(&self) -> usize {
        self.bids.len()
    }

    /// Get number of ask levels
    pub fn ask_levels(&self) -> usize {
        self.asks.len()
    }

    /// Check if orderbook has crossed (bid >= ask, indicates data issue)
    pub fn is_crossed(&mut self) -> bool {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => bid.price >= ask.price,
            _ => false,
        }
    }

    /// Update metadata after receiving an update
    pub fn set_update_info(&mut self, update_id: u64, timestamp: i64) {
        self.last_update_id = update_id;
        self.last_update_time = timestamp;
    }

    /// Check if data is stale (no updates for max_age_ms)
    pub fn is_stale(&self, max_age_ms: i64) -> bool {
        if self.last_update_time == 0 {
            return true;
        }
        let now = chrono::Utc::now().timestamp_millis();
        (now - self.last_update_time) > max_age_ms
    }
}

impl Default for Orderbook {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl Clone for Orderbook {
    fn clone(&self) -> Self {
        Self {
            symbol: self.symbol.clone(),
            bids: self.bids.clone(),
            asks: self.asks.clone(),
            last_update_id: self.last_update_id,
            last_update_time: self.last_update_time,
            cached_best_bid: self.cached_best_bid,
            cached_best_ask: self.cached_best_ask,
            cache_dirty: self.cache_dirty,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn create_test_orderbook() -> Orderbook {
        let mut book = Orderbook::new("BTCUSDT".to_string());

        // Add bid levels (descending)
        book.update_bid(dec!(50000), dec!(1.0));
        book.update_bid(dec!(49999), dec!(2.0));
        book.update_bid(dec!(49998), dec!(1.5));

        // Add ask levels (ascending)
        book.update_ask(dec!(50001), dec!(0.5));
        book.update_ask(dec!(50002), dec!(1.0));
        book.update_ask(dec!(50003), dec!(2.0));

        book
    }

    #[test]
    fn test_best_bid_ask() {
        let mut book = create_test_orderbook();

        let best_bid = book.best_bid().unwrap();
        assert_eq!(best_bid.price, dec!(50000));
        assert_eq!(best_bid.quantity, dec!(1.0));

        let best_ask = book.best_ask().unwrap();
        assert_eq!(best_ask.price, dec!(50001));
        assert_eq!(best_ask.quantity, dec!(0.5));
    }

    #[test]
    fn test_spread() {
        let mut book = create_test_orderbook();
        assert_eq!(book.spread().unwrap(), dec!(1));
    }

    #[test]
    fn test_update_removes_zero_quantity() {
        let mut book = Orderbook::new("BTCUSDT".to_string());
        book.update_bid(dec!(50000), dec!(1.0));
        assert!(book.best_bid().is_some());

        book.update_bid(dec!(50000), dec!(0));
        assert!(book.best_bid().is_none());
    }

    #[test]
    fn test_top_levels() {
        let book = create_test_orderbook();

        let top_bids = book.top_bids(2);
        assert_eq!(top_bids.len(), 2);
        assert_eq!(top_bids[0].price, dec!(50000));
        assert_eq!(top_bids[1].price, dec!(49999));

        let top_asks = book.top_asks(2);
        assert_eq!(top_asks.len(), 2);
        assert_eq!(top_asks[0].price, dec!(50001));
        assert_eq!(top_asks[1].price, dec!(50002));
    }

    #[test]
    fn test_vwap_buy() {
        let book = create_test_orderbook();

        // Buy 0.5 BTC - should fill at best ask (50001)
        let vwap = book.vwap_buy(dec!(0.5)).unwrap();
        assert_eq!(vwap, dec!(50001));

        // Buy 1.5 BTC - should fill across two levels
        // 0.5 @ 50001 + 1.0 @ 50002 = 25000.5 + 50002 = 75002.5
        // VWAP = 75002.5 / 1.5 = 50001.666...
        let vwap = book.vwap_buy(dec!(1.5)).unwrap();
        assert!(vwap > dec!(50001) && vwap < dec!(50002));

        // Buy 10 BTC - insufficient liquidity
        assert!(book.vwap_buy(dec!(10)).is_none());
    }

    #[test]
    fn test_vwap_sell() {
        let book = create_test_orderbook();

        // Sell 1.0 BTC - should fill at best bid (50000)
        let vwap = book.vwap_sell(dec!(1.0)).unwrap();
        assert_eq!(vwap, dec!(50000));

        // Sell 3.0 BTC - fill across two levels
        let vwap = book.vwap_sell(dec!(3.0)).unwrap();
        assert!(vwap < dec!(50000) && vwap > dec!(49999));
    }

    #[test]
    fn test_rebuild() {
        let mut book = Orderbook::new("BTCUSDT".to_string());

        book.rebuild(
            vec![(dec!(100), dec!(1)), (dec!(99), dec!(2))],
            vec![(dec!(101), dec!(1)), (dec!(102), dec!(2))],
        );

        assert_eq!(book.best_bid().unwrap().price, dec!(100));
        assert_eq!(book.best_ask().unwrap().price, dec!(101));
    }

    #[test]
    fn test_total_depth() {
        let book = create_test_orderbook();
        assert_eq!(book.total_bid_depth(), dec!(4.5)); // 1 + 2 + 1.5
        assert_eq!(book.total_ask_depth(), dec!(3.5)); // 0.5 + 1 + 2
    }

    #[test]
    fn test_is_crossed() {
        let mut book = Orderbook::new("BTCUSDT".to_string());
        book.update_bid(dec!(100), dec!(1));
        book.update_ask(dec!(99), dec!(1)); // Ask below bid = crossed

        assert!(book.is_crossed());
    }

    #[test]
    fn test_mid_price() {
        let mut book = create_test_orderbook();
        // (50000 + 50001) / 2 = 50000.5
        assert_eq!(book.mid_price().unwrap(), dec!(50000.5));
    }

    #[test]
    fn test_empty_orderbook() {
        let mut book = Orderbook::new("BTCUSDT".to_string());

        assert!(book.is_empty());
        assert!(book.best_bid().is_none());
        assert!(book.best_ask().is_none());
        assert!(book.spread().is_none());
    }

    #[test]
    fn test_spread_bps() {
        let mut book = Orderbook::new("BTCUSDT".to_string());
        book.update_bid(dec!(50000), dec!(1.0));
        book.update_ask(dec!(50010), dec!(1.0));

        let spread_bps = book.spread_bps().unwrap();
        // Spread is $10 on $50005 mid = ~20 bps
        assert!(spread_bps > dec!(0));
    }

    #[test]
    fn test_orderbook_level_notional() {
        let level = OrderbookLevel::new(dec!(50000), dec!(0.1));
        assert_eq!(level.notional(), dec!(5000)); // 50000 * 0.1
    }

    #[test]
    fn test_orderbook_staleness() {
        let mut book = Orderbook::new("BTCUSDT".to_string());
        book.update_bid(dec!(50000), dec!(1.0));
        
        // Set update time to past
        let old_time = chrono::Utc::now().timestamp_millis() - 2000;
        book.set_update_info(1, old_time);

        // Should be stale if max_age is 1000ms
        assert!(book.is_stale(1000));
        
        // Should not be stale if max_age is 5000ms
        assert!(!book.is_stale(5000));
    }

    #[test]
    fn test_orderbook_clear() {
        let mut book = create_test_orderbook();
        assert!(!book.is_empty());

        book.clear();
        assert!(book.is_empty());
        assert_eq!(book.last_update_id, 0);
        assert_eq!(book.last_update_time, 0);
    }

    #[test]
    fn test_orderbook_levels_count() {
        let book = create_test_orderbook();
        assert_eq!(book.bid_levels(), 3);
        assert_eq!(book.ask_levels(), 3);
    }

    #[test]
    fn test_vwap_insufficient_liquidity() {
        let mut book = Orderbook::new("BTCUSDT".to_string());
        book.update_ask(dec!(50000), dec!(0.1)); // Only 0.1 available

        // Try to buy more than available
        assert!(book.vwap_buy(dec!(1.0)).is_none());
    }

    #[test]
    fn test_rebuild_with_zero_quantities() {
        let mut book = Orderbook::new("BTCUSDT".to_string());
        
        // Rebuild with some zero quantities (should be filtered out)
        book.rebuild(
            vec![
                (dec!(50000), dec!(1.0)),
                (dec!(49999), dec!(0)), // Should be ignored
            ],
            vec![
                (dec!(50001), dec!(0)), // Should be ignored
                (dec!(50002), dec!(1.0)),
            ],
        );

        assert_eq!(book.bid_levels(), 1);
        assert_eq!(book.ask_levels(), 1);
    }
}
