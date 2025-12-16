//! core execution engine implementation

use async_trait::async_trait;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use tracing::{error, info};

use crate::exchange::traits::{Exchange, ExchangeClient, Order, OrderResult, OrderStatus, Side};
use crate::risk::RiskManager;
use crate::strategy::ArbitrageOpportunity;
use crate::utils::error::{HftError, Result};

/// Execution mode
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    /// Simulated execution, no real orders
    Paper,
    /// Real orders on exchange testnet
    Testnet,
    /// Real orders with real money
    Live,
}

impl ExecutionMode {
    pub fn is_live(&self) -> bool {
        matches!(self, ExecutionMode::Live)
    }

    pub fn is_safe(&self) -> bool {
        matches!(self, ExecutionMode::Paper | ExecutionMode::Testnet)
    }
}

/// Result of executing one or more orders
#[derive(Debug, Clone)]
pub struct ExecutionResult {
    /// Orders that were successfully submitted
    pub submitted: Vec<OrderResult>,
    /// Orders that failed
    pub failed: Vec<(Order, HftError)>,
    /// Total realized P&L (if calculable)
    pub realized_pnl: Option<Decimal>,
    /// Execution latency in milliseconds
    pub latency_ms: u64,
}

impl ExecutionResult {
    pub fn success(results: Vec<OrderResult>, latency_ms: u64) -> Self {
        Self {
            submitted: results,
            failed: vec![],
            realized_pnl: None,
            latency_ms,
        }
    }

    pub fn partial(
        submitted: Vec<OrderResult>,
        failed: Vec<(Order, HftError)>,
        latency_ms: u64,
    ) -> Self {
        Self {
            submitted,
            failed,
            realized_pnl: None,
            latency_ms,
        }
    }

    pub fn is_fully_successful(&self) -> bool {
        self.failed.is_empty()
    }
}

/// Trait for order execution engines
#[async_trait]
pub trait OrderExecutor: Send + Sync {
    /// Execute a single order
    async fn execute_order(&self, order: Order) -> Result<OrderResult>;

    /// Execute multiple orders concurrently
    async fn execute_orders(&self, orders: Vec<Order>) -> ExecutionResult;

    /// Cancel an order
    async fn cancel_order(&self, exchange: Exchange, symbol: &str, order_id: &str) -> Result<()>;

    /// Get current execution mode
    fn mode(&self) -> ExecutionMode;
}

/// Paper trading engine for simulated execution
pub struct PaperTradingEngine {
    /// Simulated fills counter
    fill_counter: std::sync::atomic::AtomicU64,
    /// Simulated latency (ms)
    simulated_latency_ms: u64,
    /// Slippage percentage (0.001 = 0.1%)
    slippage: Decimal,
}

impl PaperTradingEngine {
    pub fn new() -> Self {
        Self {
            fill_counter: std::sync::atomic::AtomicU64::new(1),
            simulated_latency_ms: 50,
            slippage: dec!(0.0005), // 0.05% slippage
        }
    }

    pub fn with_latency(mut self, latency_ms: u64) -> Self {
        self.simulated_latency_ms = latency_ms;
        self
    }

    pub fn with_slippage(mut self, slippage: Decimal) -> Self {
        self.slippage = slippage;
        self
    }

    fn next_order_id(&self) -> String {
        let id = self
            .fill_counter
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("PAPER-{}", id)
    }

    fn simulate_fill(&self, order: &Order) -> OrderResult {
        // Simulate some slippage for market orders
        let fill_price = if let Some(price) = order.price {
            price
        } else {
            // Market order - simulate slippage
            // This is a simplified simulation
            dec!(50000) // Placeholder price
        };

        // Apply slippage
        let actual_price = match order.side {
            Side::Buy => fill_price * (Decimal::ONE + self.slippage),
            Side::Sell => fill_price * (Decimal::ONE - self.slippage),
        };

        // Simulate fee (0.1%)
        let fee = actual_price * order.quantity * dec!(0.001);

        OrderResult {
            order_id: self.next_order_id(),
            client_order_id: order.client_order_id.clone(),
            status: OrderStatus::Filled,
            filled_quantity: order.quantity,
            average_price: actual_price,
            fees: fee,
            fee_asset: "USDT".to_string(),
            updated_at: chrono::Utc::now().timestamp_millis(),
        }
    }
}

impl Default for PaperTradingEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl OrderExecutor for PaperTradingEngine {
    async fn execute_order(&self, order: Order) -> Result<OrderResult> {
        info!(
            "[PAPER] Simulating {} {} {} @ {:?} qty {}",
            order.exchange, order.side, order.symbol, order.price, order.quantity
        );

        // Simulate network latency
        tokio::time::sleep(Duration::from_millis(self.simulated_latency_ms)).await;

        let result = self.simulate_fill(&order);

        info!(
            "[PAPER] Filled: {} {} @ {} (fee: {})",
            order.symbol, order.quantity, result.average_price, result.fees
        );

        Ok(result)
    }

    async fn execute_orders(&self, orders: Vec<Order>) -> ExecutionResult {
        let start = std::time::Instant::now();
        let mut results = Vec::new();

        for order in orders {
            match self.execute_order(order).await {
                Ok(result) => results.push(result),
                Err(e) => {
                    error!("[PAPER] Simulated order failed: {}", e);
                }
            }
        }

        ExecutionResult::success(results, start.elapsed().as_millis() as u64)
    }

    async fn cancel_order(&self, exchange: Exchange, symbol: &str, order_id: &str) -> Result<()> {
        info!(
            "[PAPER] Simulating cancel {} {} {}",
            exchange, symbol, order_id
        );
        tokio::time::sleep(Duration::from_millis(self.simulated_latency_ms / 2)).await;
        Ok(())
    }

    fn mode(&self) -> ExecutionMode {
        ExecutionMode::Paper
    }
}

/// Main execution engine for live/testnet trading
pub struct ExecutionEngine {
    /// Exchange clients
    clients: HashMap<Exchange, Arc<dyn ExchangeClient>>,
    /// Risk manager
    risk_manager: Arc<RiskManager>,
    /// Execution mode
    mode: ExecutionMode,
    /// Order timeout
    timeout: Duration,
    /// Paper trading engine (fallback)
    paper_engine: PaperTradingEngine,
}

impl ExecutionEngine {
    /// Create a new execution engine
    pub fn new(
        clients: HashMap<Exchange, Arc<dyn ExchangeClient>>,
        risk_manager: Arc<RiskManager>,
        mode: ExecutionMode,
    ) -> Self {
        Self {
            clients,
            risk_manager,
            mode,
            timeout: Duration::from_secs(5),
            paper_engine: PaperTradingEngine::new(),
        }
    }

    /// Set order timeout
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Execute an arbitrage opportunity (buy + sell orders)
    pub async fn execute_arbitrage(
        &self,
        opportunity: &ArbitrageOpportunity,
    ) -> Result<ExecutionResult> {
        info!(
            "🚀 Executing arbitrage: Buy {} @ {} on {}, Sell @ {} on {}",
            opportunity.symbol,
            opportunity.buy_price,
            opportunity.buy_exchange,
            opportunity.sell_price,
            opportunity.sell_exchange
        );

        // Generate orders
        let buy_order = Order::limit(
            opportunity.buy_exchange,
            &opportunity.symbol,
            Side::Buy,
            opportunity.buy_price,
            opportunity.quantity,
        );

        let sell_order = Order::limit(
            opportunity.sell_exchange,
            &opportunity.symbol,
            Side::Sell,
            opportunity.sell_price,
            opportunity.quantity,
        );

        // Execute both orders
        Ok(self.execute_orders(vec![buy_order, sell_order]).await)
    }

    /// Get a client for an exchange
    fn get_client(&self, exchange: Exchange) -> Result<Arc<dyn ExchangeClient>> {
        self.clients.get(&exchange).cloned().ok_or_else(|| {
            HftError::UnknownExchange(format!("No client configured for {}", exchange))
        })
    }

    /// Execute a single order with risk checks
    async fn execute_single(&self, order: Order) -> Result<OrderResult> {
        // Run risk checks first
        self.risk_manager.check_order(&order)?;

        // Record the order attempt for rate limiting
        self.risk_manager.record_order();

        // If paper trading, use paper engine
        if self.mode == ExecutionMode::Paper {
            let result = self.paper_engine.execute_order(order.clone()).await?;
            self.risk_manager.record_fill(&order, &result);
            return Ok(result);
        }

        // Get the client and execute
        let client = self.get_client(order.exchange)?;

        let result = timeout(self.timeout, client.place_order(order.clone()))
            .await
            .map_err(|_| HftError::OrderTimeout {
                timeout_ms: self.timeout.as_millis() as u64,
            })??;

        // Record the fill
        self.risk_manager.record_fill(&order, &result);

        info!(
            "Order filled: {} {} @ {} (filled: {}, fees: {})",
            order.symbol, order.side, result.average_price, result.filled_quantity, result.fees
        );

        Ok(result)
    }
}

#[async_trait]
impl OrderExecutor for ExecutionEngine {
    async fn execute_order(&self, order: Order) -> Result<OrderResult> {
        self.execute_single(order).await
    }

    async fn execute_orders(&self, orders: Vec<Order>) -> ExecutionResult {
        let start = std::time::Instant::now();

        // Execute all orders concurrently
        let futures: Vec<_> = orders
            .into_iter()
            .map(|order| {
                let order_clone = order.clone();
                async move { (order_clone, self.execute_single(order).await) }
            })
            .collect();

        let results = futures_util::future::join_all(futures).await;

        let mut submitted = Vec::new();
        let mut failed = Vec::new();

        for (order, result) in results {
            match result {
                Ok(order_result) => submitted.push(order_result),
                Err(e) => {
                    error!("Order failed: {} - {}", order.symbol, e);
                    failed.push((order, e));
                }
            }
        }

        let latency = start.elapsed().as_millis() as u64;

        // Calculate realized P&L if we have both a buy and sell
        let realized_pnl = if submitted.len() == 2 {
            let (buy, sell) = if submitted[0].average_price < submitted[1].average_price {
                (&submitted[0], &submitted[1])
            } else {
                (&submitted[1], &submitted[0])
            };

            // Gross profit
            let gross = (sell.average_price - buy.average_price) * buy.filled_quantity;
            // Net profit after fees
            let net = gross - buy.fees - sell.fees;

            info!(
                "Trade completed: Gross P&L = {}, Net P&L = {} (fees: {} + {})",
                gross, net, buy.fees, sell.fees
            );

            // Record P&L for risk management
            self.risk_manager.record_pnl(net);

            Some(net)
        } else {
            None
        };

        ExecutionResult {
            submitted,
            failed,
            realized_pnl,
            latency_ms: latency,
        }
    }

    async fn cancel_order(&self, exchange: Exchange, symbol: &str, order_id: &str) -> Result<()> {
        if self.mode == ExecutionMode::Paper {
            return self
                .paper_engine
                .cancel_order(exchange, symbol, order_id)
                .await;
        }

        let client = self.get_client(exchange)?;
        client.cancel_order(symbol, order_id).await
    }

    fn mode(&self) -> ExecutionMode {
        self.mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_paper_trading_engine() {
        let engine = PaperTradingEngine::new();

        let order = Order::limit(
            Exchange::Binance,
            "BTCUSDT",
            Side::Buy,
            dec!(50000),
            dec!(0.1),
        );

        let result = engine.execute_order(order).await.unwrap();

        assert_eq!(result.status, OrderStatus::Filled);
        assert_eq!(result.filled_quantity, dec!(0.1));
        assert!(result.fees > Decimal::ZERO);
    }

    #[tokio::test]
    async fn test_paper_trading_orders() {
        let engine = PaperTradingEngine::new();

        let orders = vec![
            Order::limit(
                Exchange::Binance,
                "BTCUSDT",
                Side::Buy,
                dec!(50000),
                dec!(0.1),
            ),
            Order::limit(
                Exchange::Coinbase,
                "BTCUSDT",
                Side::Sell,
                dec!(50100),
                dec!(0.1),
            ),
        ];

        let result = engine.execute_orders(orders).await;

        assert_eq!(result.submitted.len(), 2);
        assert!(result.failed.is_empty());
    }

    #[tokio::test]
    async fn test_paper_trading_market_order() {
        let engine = PaperTradingEngine::new();

        let order = Order::market(
            Exchange::Binance,
            "BTCUSDT",
            Side::Buy,
            dec!(0.1),
        );

        let result = engine.execute_order(order).await.unwrap();
        assert_eq!(result.status, OrderStatus::Filled);
        assert_eq!(result.filled_quantity, dec!(0.1));
    }

    #[tokio::test]
    async fn test_paper_trading_cancel() {
        let engine = PaperTradingEngine::new();

        let result = engine
            .cancel_order(Exchange::Binance, "BTCUSDT", "test-order-id")
            .await;

        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_execution_result_helpers() {
        let results = vec![
            OrderResult {
                order_id: "1".to_string(),
                client_order_id: "c1".to_string(),
                status: OrderStatus::Filled,
                filled_quantity: dec!(0.1),
                average_price: dec!(50000),
                fees: dec!(5),
                fee_asset: "USDT".to_string(),
                updated_at: 0,
            },
        ];

        let exec_result = ExecutionResult::success(results, 100);
        assert!(exec_result.is_fully_successful());
        assert_eq!(exec_result.submitted.len(), 1);
        assert_eq!(exec_result.latency_ms, 100);

        let partial = ExecutionResult::partial(
            exec_result.submitted.clone(),
            vec![(Order::market(Exchange::Binance, "BTCUSDT", Side::Buy, dec!(0.1)), HftError::OrderTimeout { timeout_ms: 5000 })],
            200,
        );
        assert!(!partial.is_fully_successful());
    }
}
