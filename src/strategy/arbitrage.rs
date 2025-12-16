//! cross-exchange arbitrage detection
//!
//! identifies opportunities where an asset can be bought on one exchange
//! and sold on another for a profit after accounting for fees
//!
//! ## how it works
//!
//! 1. monitor orderbooks across multiple exchanges
//! 2. find the best bid (highest) and best ask (lowest) across all exchanges
//! 3. if best bid > best ask and the difference exceeds fees + threshold:
//!    - buy on the exchange with the best ask
//!    - sell on the exchange with the best bid
//! 4. calculate expected profit accounting for fees and slippage
//!
//! ## example
//!
//! ```ignore
//! let detector = ArbitrageDetector::new(fees, dec!(10), dec!(0.001), dec!(0.1));
//!
//! if let Some(opp) = detector.detect("BTCUSDT", &orderbooks) {
//!     println!("Arbitrage found: {} profit", opp.expected_profit);
//!     let (buy, sell) = detector.generate_orders(&opp);
//!     // execute buy and sell...
//! }
//! ```

use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tracing::{debug, info};

use crate::exchange::traits::{Exchange, Order, Side};
use crate::orderbook::Orderbook;
use crate::utils::decimal::{calculate_profit, profit_in_bps};

/// an arbitrage opportunity detected between exchanges
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArbitrageOpportunity {
    /// trading symbol (e.g., "BTCUSDT")
    pub symbol: String,
    /// exchange to buy on (has lower ask)
    pub buy_exchange: Exchange,
    /// exchange to sell on (has higher bid)
    pub sell_exchange: Exchange,
    /// price to buy at
    pub buy_price: Decimal,
    /// price to sell at
    pub sell_price: Decimal,
    /// available quantity (minimum of both sides)
    pub quantity: Decimal,
    /// expected profit in quote currency
    pub expected_profit: Decimal,
    /// expected profit in basis points
    pub profit_bps: Decimal,
    /// time opportunity was detected (unix ms)
    pub detected_at: i64,
    /// orderbook ages at detection time (for staleness check)
    pub buy_book_age_ms: i64,
    pub sell_book_age_ms: i64,
}

impl ArbitrageOpportunity {
    /// check if the opportunity is still fresh (not stale)
    pub fn is_fresh(&self, max_age_ms: i64) -> bool {
        let now = chrono::Utc::now().timestamp_millis();
        let age = now - self.detected_at;
        age < max_age_ms && self.buy_book_age_ms < max_age_ms && self.sell_book_age_ms < max_age_ms
    }

    /// calculate gross spread percentage
    pub fn spread_percent(&self) -> Decimal {
        if self.buy_price.is_zero() {
            return Decimal::ZERO;
        }
        ((self.sell_price - self.buy_price) / self.buy_price) * dec!(100)
    }
}

/// arbitrage opportunity detector
pub struct ArbitrageDetector {
    /// fee rate per exchange
    fees: HashMap<Exchange, Decimal>,
    /// minimum profit in basis points to consider
    min_profit_bps: Decimal,
    /// minimum trade quantity
    min_quantity: Decimal,
    /// maximum trade quantity
    max_quantity: Decimal,
}

impl ArbitrageDetector {
    /// create a new arbitrage detector
    ///
    /// # arguments
    ///
    /// * `fees` - fee rates per exchange (e.g., 0.001 = 0.1%)
    /// * `min_profit_bps` - minimum profit threshold in basis points
    /// * `min_quantity` - minimum trade quantity
    /// * `max_quantity` - maximum trade quantity
    pub fn new(
        fees: HashMap<Exchange, Decimal>,
        min_profit_bps: Decimal,
        min_quantity: Decimal,
        max_quantity: Decimal,
    ) -> Self {
        Self {
            fees,
            min_profit_bps,
            min_quantity,
            max_quantity,
        }
    }

    /// get fee rate for an exchange, defaulting to exchange's standard fee
    fn get_fee(&self, exchange: &Exchange) -> Decimal {
        self.fees
            .get(exchange)
            .copied()
            .unwrap_or_else(|| exchange.default_fee())
    }

    /// detect arbitrage opportunities across exchanges for a symbol
    ///
    /// # arguments
    ///
    /// * `symbol` - trading pair (e.g., "BTCUSDT")
    /// * `orderbooks` - map of exchange to orderbook
    ///
    /// # returns
    ///
    /// `Some(ArbitrageOpportunity)` if a profitable opportunity exists, `None` otherwise
    pub fn detect(
        &self,
        symbol: &str,
        orderbooks: &HashMap<Exchange, Orderbook>,
    ) -> Option<ArbitrageOpportunity> {
        let now = chrono::Utc::now().timestamp_millis();

        // find best bid (highest) and best ask (lowest) across exchanges
        let mut best_bid: Option<(Exchange, Decimal, Decimal, i64)> = None; // (exchange, price, qty, age)
        let mut best_ask: Option<(Exchange, Decimal, Decimal, i64)> = None;

        for (exchange, book) in orderbooks {
            let book_age = now - book.last_update_time;

            if let Some(bid) = book.best_bid_uncached() {
                match &best_bid {
                    None => best_bid = Some((*exchange, bid.price, bid.quantity, book_age)),
                    Some((_, current_price, _, _)) if bid.price > *current_price => {
                        best_bid = Some((*exchange, bid.price, bid.quantity, book_age));
                    }
                    _ => {}
                }
            }

            if let Some(ask) = book.best_ask_uncached() {
                match &best_ask {
                    None => best_ask = Some((*exchange, ask.price, ask.quantity, book_age)),
                    Some((_, current_price, _, _)) if ask.price < *current_price => {
                        best_ask = Some((*exchange, ask.price, ask.quantity, book_age));
                    }
                    _ => {}
                }
            }
        }

        // Unwrap or return None
        let (bid_exchange, bid_price, bid_qty, bid_age) = best_bid?;
        let (ask_exchange, ask_price, ask_qty, ask_age) = best_ask?;

        // Must be different exchanges
        if bid_exchange == ask_exchange {
            debug!(
                "{}: Best prices on same exchange ({}), no arbitrage",
                symbol, bid_exchange
            );
            return None;
        }

        // Check if profitable (bid > ask means we can buy low, sell high)
        if bid_price <= ask_price {
            debug!(
                "{}: No spread (bid {} <= ask {})",
                symbol, bid_price, ask_price
            );
            return None;
        }

        // Calculate tradeable quantity
        let available_qty = bid_qty.min(ask_qty);
        let trade_qty = available_qty.min(self.max_quantity);

        if trade_qty < self.min_quantity {
            debug!(
                "{}: Insufficient quantity ({} < {})",
                symbol, trade_qty, self.min_quantity
            );
            return None;
        }

        // Get fees
        let buy_fee = self.get_fee(&ask_exchange);
        let sell_fee = self.get_fee(&bid_exchange);

        // Calculate profit after fees
        let profit = calculate_profit(ask_price, bid_price, trade_qty, buy_fee, sell_fee);

        // Convert to basis points
        let cost = ask_price * trade_qty;
        let profit_bps = profit_in_bps(profit, cost);

        if profit_bps < self.min_profit_bps {
            debug!(
                "{}: Profit {:.2} bps below threshold {} bps",
                symbol, profit_bps, self.min_profit_bps
            );
            return None;
        }

        info!(
            "🎯 ARBITRAGE: {} - Buy {} @ {:.2}, Sell {} @ {:.2}, Qty: {:.6}, Profit: {:.4} ({:.2} bps)",
            symbol, ask_exchange, ask_price, bid_exchange, bid_price, trade_qty, profit, profit_bps
        );

        Some(ArbitrageOpportunity {
            symbol: symbol.to_string(),
            buy_exchange: ask_exchange,
            sell_exchange: bid_exchange,
            buy_price: ask_price,
            sell_price: bid_price,
            quantity: trade_qty,
            expected_profit: profit,
            profit_bps,
            detected_at: now,
            buy_book_age_ms: ask_age,
            sell_book_age_ms: bid_age,
        })
    }

    /// Detect all arbitrage opportunities across multiple symbols
    pub fn detect_all(
        &self,
        orderbooks_by_symbol: &HashMap<String, HashMap<Exchange, Orderbook>>,
    ) -> Vec<ArbitrageOpportunity> {
        orderbooks_by_symbol
            .iter()
            .filter_map(|(symbol, books)| self.detect(symbol, books))
            .collect()
    }

    /// Generate buy and sell orders for an arbitrage opportunity
    pub fn generate_orders(&self, opp: &ArbitrageOpportunity) -> (Order, Order) {
        // Create limit orders at the detected prices
        let buy_order = Order::limit(
            opp.buy_exchange,
            &opp.symbol,
            Side::Buy,
            opp.buy_price,
            opp.quantity,
        );

        let sell_order = Order::limit(
            opp.sell_exchange,
            &opp.symbol,
            Side::Sell,
            opp.sell_price,
            opp.quantity,
        );

        (buy_order, sell_order)
    }

    /// Update minimum profit threshold
    pub fn set_min_profit_bps(&mut self, min_profit_bps: Decimal) {
        self.min_profit_bps = min_profit_bps;
    }

    /// Update quantity limits
    pub fn set_quantity_limits(&mut self, min: Decimal, max: Decimal) {
        self.min_quantity = min;
        self.max_quantity = max;
    }

    /// Update fee for an exchange
    pub fn set_fee(&mut self, exchange: Exchange, fee: Decimal) {
        self.fees.insert(exchange, fee);
    }
}

impl Default for ArbitrageDetector {
    fn default() -> Self {
        let mut fees = HashMap::new();
        fees.insert(Exchange::Binance, dec!(0.001));
        fees.insert(Exchange::Coinbase, dec!(0.005));
        fees.insert(Exchange::Kraken, dec!(0.0026));

        Self {
            fees,
            min_profit_bps: dec!(10),
            min_quantity: dec!(0.001),
            max_quantity: dec!(1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_mock_orderbook(symbol: &str, bid: Decimal, ask: Decimal) -> Orderbook {
        let mut book = Orderbook::new(symbol.to_string());
        book.update_bid(bid, dec!(1.0));
        book.update_ask(ask, dec!(1.0));
        book.set_update_info(1, chrono::Utc::now().timestamp_millis());
        book
    }

    #[test]
    fn test_detect_arbitrage() {
        let mut fees = HashMap::new();
        fees.insert(Exchange::Binance, dec!(0.0001)); // 0.01% fee for test
        fees.insert(Exchange::Coinbase, dec!(0.0001)); // 0.01% fee for test

        let detector = ArbitrageDetector::new(fees, dec!(5), dec!(0.01), dec!(1.0));

        let mut orderbooks = HashMap::new();

        // Binance: bid 50000, ask 50010
        orderbooks.insert(
            Exchange::Binance,
            create_mock_orderbook("BTCUSDT", dec!(50000), dec!(50010)),
        );

        // Coinbase: bid 50150, ask 50160 (much higher bid for clear arbitrage)
        // Spread: buy at 50010, sell at 50150 = $140 profit per unit
        // Fees: ~$5 + ~$5 = ~$10 total (with 0.01% fee)
        // Net: ~$130 profit = ~26 bps (well above 5 bps threshold)
        orderbooks.insert(
            Exchange::Coinbase,
            create_mock_orderbook("BTCUSDT", dec!(50150), dec!(50160)),
        );

        // Should find arbitrage: Buy on Binance ask (50010), sell on Coinbase bid (50150)
        let opp = detector.detect("BTCUSDT", &orderbooks);
        assert!(opp.is_some());

        let opp = opp.unwrap();
        assert_eq!(opp.buy_exchange, Exchange::Binance);
        assert_eq!(opp.sell_exchange, Exchange::Coinbase);
        assert_eq!(opp.buy_price, dec!(50010));
        assert_eq!(opp.sell_price, dec!(50150));
        assert!(opp.profit_bps > Decimal::ZERO);
    }

    #[test]
    fn test_no_arbitrage_same_exchange() {
        let detector = ArbitrageDetector::default();

        let mut orderbooks = HashMap::new();
        orderbooks.insert(
            Exchange::Binance,
            create_mock_orderbook("BTCUSDT", dec!(50000), dec!(50010)),
        );

        // Only one exchange - no arbitrage possible
        let opp = detector.detect("BTCUSDT", &orderbooks);
        assert!(opp.is_none());
    }

    #[test]
    fn test_no_arbitrage_fees_eat_profit() {
        // Use default detector with normal fees (0.1% per side = 0.2% total)
        let detector = ArbitrageDetector::default();

        let mut orderbooks = HashMap::new();

        // Binance: bid 50000, ask 50010
        orderbooks.insert(
            Exchange::Binance,
            create_mock_orderbook("BTCUSDT", dec!(50000), dec!(50010)),
        );

        // Coinbase: bid 50020, ask 50030
        // Spread: buy at 50010, sell at 50020 = $10 gross profit
        // But fees with default 0.1% = ~$50 per side = $100 total fees
        // Net profit: $10 - $100 = -$90 (NOT profitable!)
        orderbooks.insert(
            Exchange::Coinbase,
            create_mock_orderbook("BTCUSDT", dec!(50020), dec!(50030)),
        );

        // Should NOT find arbitrage because fees exceed spread
        let opp = detector.detect("BTCUSDT", &orderbooks);
        assert!(opp.is_none());
    }

    #[test]
    fn test_generate_orders() {
        let detector = ArbitrageDetector::default();

        let opp = ArbitrageOpportunity {
            symbol: "BTCUSDT".to_string(),
            buy_exchange: Exchange::Binance,
            sell_exchange: Exchange::Coinbase,
            buy_price: dec!(50000),
            sell_price: dec!(50100),
            quantity: dec!(0.1),
            expected_profit: dec!(8),
            profit_bps: dec!(16),
            detected_at: 0,
            buy_book_age_ms: 0,
            sell_book_age_ms: 0,
        };

        let (buy, sell) = detector.generate_orders(&opp);

        assert_eq!(buy.exchange, Exchange::Binance);
        assert_eq!(buy.side, Side::Buy);
        assert_eq!(buy.price, Some(dec!(50000)));

        assert_eq!(sell.exchange, Exchange::Coinbase);
        assert_eq!(sell.side, Side::Sell);
        assert_eq!(sell.price, Some(dec!(50100)));
    }
}
