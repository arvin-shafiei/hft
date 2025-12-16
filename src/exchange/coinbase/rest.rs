//! coinbase rest api client for order management and account queries
//!
//! implements cb-access-* header authentication for authenticated endpoints

use async_trait::async_trait;
use hmac::{Hmac, Mac};
use reqwest::Client;
use rust_decimal::Decimal;
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::{debug, info};

use super::types::{endpoints, Account, CoinbaseError, OrderResponse, Product, ProductTicker};
use crate::exchange::traits::{
    Balance, Exchange, ExchangeClient, Order, OrderResult, OrderStatus, OrderType,
};
use crate::utils::error::{HftError, Result};

type HmacSha256 = Hmac<Sha256>;

/// Coinbase REST API client
pub struct CoinbaseClient {
    /// HTTP client
    client: Client,
    /// API key
    api_key: String,
    /// API secret for signing
    api_secret: String,
    /// Passphrase
    passphrase: String,
    /// Base URL
    base_url: String,
    /// Using sandbox
    sandbox: bool,
}

impl CoinbaseClient {
    /// Create a new Coinbase client
    ///
    /// # Arguments
    ///
    /// * `api_key` - Coinbase API key
    /// * `api_secret` - Coinbase API secret (base64 encoded)
    /// * `passphrase` - Coinbase API passphrase
    /// * `sandbox` - Use sandbox if true
    pub fn new(api_key: String, api_secret: String, passphrase: String, sandbox: bool) -> Self {
        let base_url = if sandbox {
            endpoints::SANDBOX_REST
        } else {
            endpoints::MAINNET_REST
        };

        Self {
            client: Client::new(),
            api_key,
            api_secret,
            passphrase,
            base_url: base_url.to_string(),
            sandbox,
        }
    }

    /// Generate timestamp for requests
    fn timestamp() -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            .to_string()
    }

    /// Sign a request
    fn sign(&self, timestamp: &str, method: &str, path: &str, body: &str) -> String {
        let message = format!("{}{}{}{}", timestamp, method, path, body);

        // Decode the base64 secret
        let secret_bytes = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            &self.api_secret,
        )
        .unwrap_or_default();

        let mut mac = HmacSha256::new_from_slice(&secret_bytes).expect("HMAC can take any size");
        mac.update(message.as_bytes());

        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, mac.finalize().into_bytes())
    }

    /// Make an authenticated GET request
    async fn auth_get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let timestamp = Self::timestamp();
        let signature = self.sign(&timestamp, "GET", path, "");

        let url = format!("{}{}", self.base_url, path);

        let response = self
            .client
            .get(&url)
            .header("CB-ACCESS-KEY", &self.api_key)
            .header("CB-ACCESS-SIGN", &signature)
            .header("CB-ACCESS-TIMESTAMP", &timestamp)
            .header("CB-ACCESS-PASSPHRASE", &self.passphrase)
            .header("Content-Type", "application/json")
            .send()
            .await?;

        self.handle_response(response).await
    }

    /// Make an authenticated POST request
    async fn auth_post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &impl serde::Serialize,
    ) -> Result<T> {
        let body_json = serde_json::to_string(body)?;
        let timestamp = Self::timestamp();
        let signature = self.sign(&timestamp, "POST", path, &body_json);

        let url = format!("{}{}", self.base_url, path);

        let response = self
            .client
            .post(&url)
            .header("CB-ACCESS-KEY", &self.api_key)
            .header("CB-ACCESS-SIGN", &signature)
            .header("CB-ACCESS-TIMESTAMP", &timestamp)
            .header("CB-ACCESS-PASSPHRASE", &self.passphrase)
            .header("Content-Type", "application/json")
            .body(body_json)
            .send()
            .await?;

        self.handle_response(response).await
    }

    /// Make an authenticated DELETE request
    async fn auth_delete<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let timestamp = Self::timestamp();
        let signature = self.sign(&timestamp, "DELETE", path, "");

        let url = format!("{}{}", self.base_url, path);

        let response = self
            .client
            .delete(&url)
            .header("CB-ACCESS-KEY", &self.api_key)
            .header("CB-ACCESS-SIGN", &signature)
            .header("CB-ACCESS-TIMESTAMP", &timestamp)
            .header("CB-ACCESS-PASSPHRASE", &self.passphrase)
            .header("Content-Type", "application/json")
            .send()
            .await?;

        self.handle_response(response).await
    }

    /// Handle API response
    async fn handle_response<T: serde::de::DeserializeOwned>(
        &self,
        response: reqwest::Response,
    ) -> Result<T> {
        let status = response.status();
        let text = response.text().await?;

        debug!("Coinbase response ({}): {}", status, text);

        if status.is_success() {
            serde_json::from_str(&text).map_err(|e| HftError::MessageParse(e.to_string()))
        } else {
            // Try to parse Coinbase error
            if let Ok(error) = serde_json::from_str::<CoinbaseError>(&text) {
                // Check for rate limiting
                if status.as_u16() == 429 {
                    return Err(HftError::RateLimited {
                        retry_after_ms: 1000,
                    });
                }
                Err(HftError::RestApi {
                    status: status.as_u16(),
                    message: error.to_string(),
                })
            } else {
                Err(HftError::RestApi {
                    status: status.as_u16(),
                    message: text,
                })
            }
        }
    }

    /// Make a public GET request (no auth)
    async fn public_get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base_url, path);
        let response = self.client.get(&url).send().await?;
        self.handle_response(response).await
    }

    /// Convert Coinbase order status to our OrderStatus
    fn convert_status(status: &str) -> OrderStatus {
        match status {
            "pending" => OrderStatus::Pending,
            "open" | "active" => OrderStatus::Acknowledged,
            "done" => OrderStatus::Filled,
            "cancelled" | "canceled" => OrderStatus::Cancelled,
            "rejected" => OrderStatus::Rejected,
            _ => OrderStatus::Pending,
        }
    }

    /// Get all accounts
    pub async fn get_accounts(&self) -> Result<Vec<Account>> {
        self.auth_get("/accounts").await
    }

    /// Get product ticker
    pub async fn get_ticker(&self, product_id: &str) -> Result<ProductTicker> {
        self.public_get(&format!("/products/{}/ticker", product_id))
            .await
    }

    /// Get all products
    pub async fn get_products(&self) -> Result<Vec<Product>> {
        self.public_get("/products").await
    }

    /// Check if using sandbox
    pub fn is_sandbox(&self) -> bool {
        self.sandbox
    }

    /// Convert symbol from Binance format to Coinbase format
    fn convert_symbol(symbol: &str) -> String {
        super::websocket::CoinbaseWebSocket::convert_symbol(symbol)
    }
}

#[async_trait]
impl ExchangeClient for CoinbaseClient {
    fn exchange(&self) -> Exchange {
        Exchange::Coinbase
    }

    async fn server_time(&self) -> Result<i64> {
        #[derive(serde::Deserialize)]
        struct TimeResponse {
            #[allow(dead_code)]
            iso: String,
            epoch: f64,
        }

        let response: TimeResponse = self.public_get("/time").await?;
        Ok((response.epoch * 1000.0) as i64)
    }

    async fn get_balance(&self, asset: &str) -> Result<Balance> {
        let accounts = self.get_accounts().await?;

        for account in accounts {
            if account.currency == asset {
                return Ok(Balance {
                    asset: account.currency,
                    total: account.balance,
                    free: account.available,
                    locked: account.hold,
                });
            }
        }

        Ok(Balance {
            asset: asset.to_string(),
            total: Decimal::ZERO,
            free: Decimal::ZERO,
            locked: Decimal::ZERO,
        })
    }

    async fn get_all_balances(&self) -> Result<Vec<Balance>> {
        let accounts = self.get_accounts().await?;

        Ok(accounts
            .into_iter()
            .filter(|a| !a.balance.is_zero())
            .map(|a| Balance {
                asset: a.currency,
                total: a.balance,
                free: a.available,
                locked: a.hold,
            })
            .collect())
    }

    async fn place_order(&self, order: Order) -> Result<OrderResult> {
        let product_id = Self::convert_symbol(&order.symbol);

        let request = super::types::NewOrderRequest {
            client_oid: Some(order.client_order_id.clone()),
            product_id: product_id.clone(),
            side: match order.side {
                crate::exchange::traits::Side::Buy => "buy".to_string(),
                crate::exchange::traits::Side::Sell => "sell".to_string(),
            },
            order_type: match order.order_type {
                OrderType::Market => "market".to_string(),
                OrderType::Limit | OrderType::LimitFok | OrderType::LimitIoc => "limit".to_string(),
            },
            price: order.price.map(|p| p.to_string()),
            size: Some(order.quantity.to_string()),
            funds: None,
            time_in_force: match order.order_type {
                OrderType::Limit => Some("GTC".to_string()),
                OrderType::LimitFok => Some("FOK".to_string()),
                OrderType::LimitIoc => Some("IOC".to_string()),
                _ => None,
            },
            post_only: None,
        };

        info!(
            "Placing Coinbase {} {} {} @ {:?} qty {}",
            order.exchange, order.side, product_id, order.price, order.quantity
        );

        let response: OrderResponse = self.auth_post("/orders", &request).await?;

        Ok(OrderResult {
            order_id: response.id,
            client_order_id: order.client_order_id,
            status: Self::convert_status(&response.status),
            filled_quantity: response.filled_size.unwrap_or(Decimal::ZERO),
            average_price: if let (Some(executed), Some(filled)) =
                (response.executed_value, response.filled_size)
            {
                if !filled.is_zero() {
                    executed / filled
                } else {
                    Decimal::ZERO
                }
            } else {
                Decimal::ZERO
            },
            fees: response.fill_fees.unwrap_or(Decimal::ZERO),
            fee_asset: "USD".to_string(),
            updated_at: chrono::Utc::now().timestamp_millis(),
        })
    }

    async fn cancel_order(&self, _symbol: &str, order_id: &str) -> Result<()> {
        let _: serde_json::Value = self
            .auth_delete(&format!("/orders/{}", order_id))
            .await?;
        Ok(())
    }

    async fn get_order_status(&self, _symbol: &str, order_id: &str) -> Result<OrderResult> {
        let response: OrderResponse = self.auth_get(&format!("/orders/{}", order_id)).await?;

        Ok(OrderResult {
            order_id: response.id.clone(),
            client_order_id: response.id,
            status: Self::convert_status(&response.status),
            filled_quantity: response.filled_size.unwrap_or(Decimal::ZERO),
            average_price: if let (Some(executed), Some(filled)) =
                (response.executed_value, response.filled_size)
            {
                if !filled.is_zero() {
                    executed / filled
                } else {
                    Decimal::ZERO
                }
            } else {
                Decimal::ZERO
            },
            fees: response.fill_fees.unwrap_or(Decimal::ZERO),
            fee_asset: "USD".to_string(),
            updated_at: chrono::Utc::now().timestamp_millis(),
        })
    }

    async fn get_open_orders(&self, symbol: &str) -> Result<Vec<OrderResult>> {
        let product_id = Self::convert_symbol(symbol);
        let orders: Vec<OrderResponse> = self
            .auth_get(&format!("/orders?product_id={}&status=open", product_id))
            .await?;

        Ok(orders
            .into_iter()
            .map(|o| OrderResult {
                order_id: o.id.clone(),
                client_order_id: o.id,
                status: Self::convert_status(&o.status),
                filled_quantity: o.filled_size.unwrap_or(Decimal::ZERO),
                average_price: Decimal::ZERO,
                fees: o.fill_fees.unwrap_or(Decimal::ZERO),
                fee_asset: "USD".to_string(),
                updated_at: chrono::Utc::now().timestamp_millis(),
            })
            .collect())
    }

    async fn cancel_all_orders(&self, symbol: &str) -> Result<u32> {
        let product_id = Self::convert_symbol(symbol);
        let cancelled: Vec<String> = self
            .auth_delete(&format!("/orders?product_id={}", product_id))
            .await?;
        Ok(cancelled.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_convert_status() {
        assert_eq!(CoinbaseClient::convert_status("pending"), OrderStatus::Pending);
        assert_eq!(CoinbaseClient::convert_status("open"), OrderStatus::Acknowledged);
        assert_eq!(CoinbaseClient::convert_status("done"), OrderStatus::Filled);
        assert_eq!(CoinbaseClient::convert_status("cancelled"), OrderStatus::Cancelled);
    }

    #[test]
    fn test_convert_symbol() {
        assert_eq!(CoinbaseClient::convert_symbol("BTCUSDT"), "BTC-USD");
        assert_eq!(CoinbaseClient::convert_symbol("ETHUSDT"), "ETH-USD");
    }
}
