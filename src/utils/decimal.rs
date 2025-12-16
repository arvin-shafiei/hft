//! precise decimal handling for financial calculations
//!
//! # critical warning
//!
//! **never use `f64` or `f32` for prices, quantities, or any financial calculations**
//!
//! floating point arithmetic causes precision errors that lead to:
//! - incorrect profit calculations
//! - rounding errors that compound over time
//! - failed equality checks (0.1 + 0.2 != 0.3 in f64)
//!
//! always use [`rust_decimal::Decimal`] via these type aliases
//!
//! # example
//!
//! ```
//! use hft::utils::decimal::{Price, Quantity, Fee, calculate_profit};
//! use rust_decimal_macros::dec;
//!
//! let profit = calculate_profit(
//!     dec!(50000.00),  // buy price
//!     dec!(50010.00),  // sell price
//!     dec!(0.1),       // quantity
//!     dec!(0.001),     // buy fee (0.1%)
//!     dec!(0.001),     // sell fee (0.1%)
//! );
//!
//! assert!(profit < rust_decimal::Decimal::ZERO); // not profitable after fees!
//! ```

use rust_decimal::Decimal;
use rust_decimal_macros::dec;

/// price of an asset (e.g., btc price in usdt)
pub type Price = Decimal;

/// quantity/amount of an asset (e.g., 0.5 btc)
pub type Quantity = Decimal;

/// fee rate as a decimal (e.g., 0.001 = 0.1%)
pub type Fee = Decimal;

/// calculate net profit from a trade after fees
///
/// # arguments
///
/// * `buy_price` - price at which we buy
/// * `sell_price` - price at which we sell
/// * `quantity` - amount traded
/// * `buy_fee` - fee rate for buy side (e.g., 0.001 for 0.1%)
/// * `sell_fee` - fee rate for sell side
///
/// # returns
///
/// net profit (can be negative if trade is unprofitable)
///
/// # Example
///
/// ```
/// use hft::utils::decimal::calculate_profit;
/// use rust_decimal_macros::dec;
///
/// // Buy 0.1 BTC at 50000, sell at 50100, 0.1% fees each side
/// let profit = calculate_profit(
///     dec!(50000),
///     dec!(50100),
///     dec!(0.1),
///     dec!(0.001),
///     dec!(0.001),
/// );
/// // Gross: (50100 - 50000) * 0.1 = $10
/// // Buy fee: 50000 * 0.1 * 0.001 = $5
/// // Sell fee: 50100 * 0.1 * 0.001 = $5.01
/// // Net: 10 - 5 - 5.01 = -$0.01 (slightly unprofitable!)
/// ```
#[inline]
pub fn calculate_profit(
    buy_price: Price,
    sell_price: Price,
    quantity: Quantity,
    buy_fee: Fee,
    sell_fee: Fee,
) -> Decimal {
    let gross_profit = (sell_price - buy_price) * quantity;
    let buy_fee_amount = buy_price * quantity * buy_fee;
    let sell_fee_amount = sell_price * quantity * sell_fee;
    gross_profit - buy_fee_amount - sell_fee_amount
}

/// calculate the minimum spread (in price terms) needed for profitability
///
/// # arguments
///
/// * `price` - reference price (e.g., mid price)
/// * `buy_fee` - buy side fee rate
/// * `sell_fee` - sell side fee rate
///
/// # returns
///
/// minimum spread needed to break even
#[inline]
pub fn min_profitable_spread(price: Price, buy_fee: Fee, sell_fee: Fee) -> Price {
    price * (buy_fee + sell_fee)
}

/// calculate profit in basis points (1 bp = 0.01%)
///
/// # arguments
///
/// * `profit` - absolute profit amount
/// * `cost` - cost basis (what we paid)
///
/// # returns
///
/// profit as basis points
#[inline]
pub fn profit_in_bps(profit: Decimal, cost: Decimal) -> Decimal {
    if cost.is_zero() {
        return Decimal::ZERO;
    }
    (profit / cost) * dec!(10000)
}

/// round a decimal to a specific number of decimal places
///
/// useful for exchange-specific precision requirements
#[inline]
pub fn round_to_precision(value: Decimal, decimal_places: u32) -> Decimal {
    value.round_dp(decimal_places)
}

/// truncate a decimal to a specific number of decimal places (round toward zero)
///
/// use this for quantities to avoid over-ordering
#[inline]
pub fn truncate_to_precision(value: Decimal, decimal_places: u32) -> Decimal {
    value.round_dp_with_strategy(decimal_places, rust_decimal::RoundingStrategy::ToZero)
}

/// check if a value is effectively zero (within tolerance)
#[inline]
pub fn is_negligible(value: Decimal, tolerance: Decimal) -> bool {
    value.abs() < tolerance
}

/// common constants
pub mod constants {
    use rust_decimal::Decimal;
    use rust_decimal_macros::dec;

    /// typical taker fee (0.1%)
    pub const TYPICAL_TAKER_FEE: Decimal = dec!(0.001);

    /// typical maker fee (0.1%)
    pub const TYPICAL_MAKER_FEE: Decimal = dec!(0.001);

    /// binance vip0 fee
    pub const BINANCE_VIP0_FEE: Decimal = dec!(0.001);

    /// coinbase pro fee
    pub const COINBASE_FEE: Decimal = dec!(0.005);

    /// kraken fee
    pub const KRAKEN_FEE: Decimal = dec!(0.0026);

    /// minimum profit threshold (5 basis points)
    pub const MIN_PROFIT_BPS: Decimal = dec!(5);

    /// negligible amount threshold
    pub const NEGLIGIBLE: Decimal = dec!(0.00000001);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calculate_profit_positive() {
        // large spread, should be profitable
        let profit = calculate_profit(
            dec!(50000),
            dec!(50200), // 0.4% spread
            dec!(1),
            dec!(0.001),
            dec!(0.001),
        );
        // gross: $200
        // fees: ~$50 + ~$50.20 = ~$100.20
        // net: ~$99.80
        assert!(profit > Decimal::ZERO);
    }

    #[test]
    fn test_calculate_profit_negative() {
        // tight spread, not profitable after fees
        let profit = calculate_profit(
            dec!(50000),
            dec!(50010), // 0.02% spread
            dec!(0.1),
            dec!(0.001),
            dec!(0.001),
        );
        // gross: $1
        // fees: $5 + $5.001 = $10.001
        // net: -$9.001
        assert!(profit < Decimal::ZERO);
    }

    #[test]
    fn test_calculate_profit_breakeven() {
        // spread exactly covers fees
        let profit = calculate_profit(
            dec!(50000),
            dec!(50100), // 0.2% spread = fees
            dec!(1),
            dec!(0.001),
            dec!(0.001),
        );
        // gross: $100
        // fees: $50 + $50.10 = $100.10
        // net: -$0.10 (slightly negative due to sell price fee)
        assert!(profit.abs() < dec!(1)); // Close to breakeven
    }

    #[test]
    fn test_profit_in_bps() {
        let bps = profit_in_bps(dec!(10), dec!(10000));
        assert_eq!(bps, dec!(10)); // 10 bps = 0.1%
    }

    #[test]
    fn test_min_profitable_spread() {
        let spread = min_profitable_spread(dec!(50000), dec!(0.001), dec!(0.001));
        assert_eq!(spread, dec!(100)); // Need $100 spread to cover 0.2% total fees
    }

    #[test]
    fn test_round_to_precision() {
        let value = dec!(1.23456789);
        assert_eq!(round_to_precision(value, 2), dec!(1.23));
        assert_eq!(round_to_precision(value, 4), dec!(1.2346));
    }

    #[test]
    fn test_truncate_to_precision() {
        let value = dec!(1.23999);
        assert_eq!(truncate_to_precision(value, 2), dec!(1.23));
    }

    #[test]
    fn test_is_negligible() {
        assert!(is_negligible(dec!(0.000000001), dec!(0.00000001)));
        assert!(!is_negligible(dec!(0.0001), dec!(0.00000001)));
    }
}
