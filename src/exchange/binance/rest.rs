//! binance rest api client for order management and account queries
//!
//! implements hmac-sha256 signing for authenticated endpoints

use async_trait::async_trait;
use hmac::{Hmac, Mac};
use reqwest::Client;
use rust_decimal::Decimal;
use sha2::Sha256;
use std::collections::HashMap;
use tracing::{debug, info};

use super::types::{
    endpoints, AccountInfo, BinanceError, CancelOrderResponse, OrderResponse, QueryOrderResponse,
    ServerTime,
};
use crate::exchange::traits::{
    Balance, Exchange, ExchangeClient, Order, OrderResult, OrderStatus, OrderType,
};
use crate::utils::error::{HftError, Result};

type HmacSha256 = Hmac<Sha256>;

/// Binance REST API client
pub struct BinanceClient {
    /// HTTP client
    client: Client,
    /// API key
    api_key: String,
    /// API secret for signing
    api_secret: String,
    /// Base URL
    base_url: String,
    /// Using testnet
    testnet: bool,
}

impl BinanceClient {
    /// Create a new Binance client
    ///
    /// # Arguments
    ///
    /// * `api_key` - Binance API key
    /// * `api_secret` - Binance API secret
    /// * `testnet` - Use testnet if true
    pub fn new(api_key: String, api_secret: String, testnet: bool) -> Self {
        let base_url = if testnet {
            endpoints::TESTNET_REST
        } else {
            endpoints::MAINNET_REST
        };

        Self {
            client: Client::new(),
            api_key,
            api_secret,
            base_url: base_url.to_string(),
            testnet,
        }
    }

    /// Sign a query string with HMAC-SHA256
    fn sign(&self, query: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(self.api_secret.as_bytes()).expect("HMAC can take any size");
        mac.update(query.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    /// Build URL with signature
    fn signed_url(&self, endpoint: &str, params: &HashMap<&str, String>) -> String {
        let timestamp = chrono::Utc::now().timestamp_millis();

        let mut query_parts: Vec<String> =
            params.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
        query_parts.push(format!("timestamp={}", timestamp));
        query_parts.push(format!("recvWindow={}", 5000));

        let query = query_parts.join("&");
        let signature = self.sign(&query);

        format!(
            "{}/api/v3/{}?{}&signature={}",
            self.base_url, endpoint, query, signature
        )
    }

    /// Make an authenticated GET request
    async fn signed_get<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        params: HashMap<&str, String>,
    ) -> Result<T> {
        let url = self.signed_url(endpoint, &params);

        let response = self
            .client
            .get(&url)
            .header("X-MBX-APIKEY", &self.api_key)
            .send()
            .await?;

        self.handle_response(response).await
    }

    /// Make an authenticated POST request
    async fn signed_post<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        params: HashMap<&str, String>,
    ) -> Result<T> {
        let url = self.signed_url(endpoint, &params);

        let response = self
            .client
            .post(&url)
            .header("X-MBX-APIKEY", &self.api_key)
            .send()
            .await?;

        self.handle_response(response).await
    }

    /// Make an authenticated DELETE request
    async fn signed_delete<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        params: HashMap<&str, String>,
    ) -> Result<T> {
        let url = self.signed_url(endpoint, &params);

        let response = self
            .client
            .delete(&url)
            .header("X-MBX-APIKEY", &self.api_key)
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

        debug!("Binance response ({}): {}", status, text);

        if status.is_success() {
            serde_json::from_str(&text).map_err(|e| HftError::MessageParse(e.to_string()))
        } else {
            // Try to parse Binance error
            if let Ok(error) = serde_json::from_str::<BinanceError>(&text) {
                // Check for rate limiting
                if error.code == -1015 {
                    return Err(HftError::RateLimited {
                        retry_after_ms: 60000,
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

    /// Convert Binance order status to our OrderStatus
    fn convert_status(status: &str) -> OrderStatus {
        match status {
            "NEW" => OrderStatus::Acknowledged,
            "PARTIALLY_FILLED" => OrderStatus::PartiallyFilled,
            "FILLED" => OrderStatus::Filled,
            "CANCELED" => OrderStatus::Cancelled,
            "PENDING_CANCEL" => OrderStatus::Cancelled,
            "REJECTED" => OrderStatus::Rejected,
            "EXPIRED" => OrderStatus::Expired,
            _ => OrderStatus::Pending,
        }
    }

    /// Convert OrderResponse to our OrderResult
    fn convert_order_response(response: OrderResponse) -> OrderResult {
        let mut total_fees = Decimal::ZERO;
        let mut fee_asset = String::new();

        for fill in &response.fills {
            total_fees += fill.commission;
            if fee_asset.is_empty() {
                fee_asset = fill.commission_asset.clone();
            }
        }

        let avg_price = if response.executed_qty.is_zero() {
            response.price
        } else {
            response.cummulative_quote_qty / response.executed_qty
        };

        OrderResult {
            order_id: response.order_id.to_string(),
            client_order_id: response.client_order_id,
            status: Self::convert_status(&response.status),
            filled_quantity: response.executed_qty,
            average_price: avg_price,
            fees: total_fees,
            fee_asset,
            updated_at: response.transact_time,
        }
    }

    /// Get account information
    pub async fn get_account_info(&self) -> Result<AccountInfo> {
        self.signed_get("account", HashMap::new()).await
    }

    /// Check if using testnet
    pub fn is_testnet(&self) -> bool {
        self.testnet
    }
}

#[async_trait]
impl ExchangeClient for BinanceClient {
    fn exchange(&self) -> Exchange {
        Exchange::Binance
    }

    async fn server_time(&self) -> Result<i64> {
        let url = format!("{}/api/v3/time", self.base_url);
        let response: ServerTime = self.client.get(&url).send().await?.json().await?;
        Ok(response.server_time)
    }

    async fn get_balance(&self, asset: &str) -> Result<Balance> {
        let account = self.get_account_info().await?;

        for balance in account.balances {
            if balance.asset == asset {
                return Ok(Balance {
                    asset: balance.asset,
                    total: balance.free + balance.locked,
                    free: balance.free,
                    locked: balance.locked,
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
        let account = self.get_account_info().await?;

        Ok(account
            .balances
            .into_iter()
            .filter(|b| !b.free.is_zero() || !b.locked.is_zero())
            .map(|b| Balance {
                asset: b.asset,
                total: b.free + b.locked,
                free: b.free,
                locked: b.locked,
            })
            .collect())
    }

    async fn place_order(&self, order: Order) -> Result<OrderResult> {
        let mut params = HashMap::new();
        params.insert("symbol", order.symbol.clone());
        params.insert("side", order.side.to_string());
        params.insert("quantity", order.quantity.to_string());
        params.insert("newClientOrderId", order.client_order_id.clone());
        params.insert("newOrderRespType", "FULL".to_string());

        match order.order_type {
            OrderType::Market => {
                params.insert("type", "MARKET".to_string());
            }
            OrderType::Limit => {
                params.insert("type", "LIMIT".to_string());
                params.insert("timeInForce", "GTC".to_string());
                if let Some(price) = order.price {
                    params.insert("price", price.to_string());
                }
            }
            OrderType::LimitFok => {
                params.insert("type", "LIMIT".to_string());
                params.insert("timeInForce", "FOK".to_string());
                if let Some(price) = order.price {
                    params.insert("price", price.to_string());
                }
            }
            OrderType::LimitIoc => {
                params.insert("type", "LIMIT".to_string());
                params.insert("timeInForce", "IOC".to_string());
                if let Some(price) = order.price {
                    params.insert("price", price.to_string());
                }
            }
        }

        info!(
            "Placing {} {} {} @ {:?} qty {}",
            order.exchange, order.side, order.symbol, order.price, order.quantity
        );

        let response: OrderResponse = self.signed_post("order", params).await?;

        Ok(Self::convert_order_response(response))
    }

    async fn cancel_order(&self, symbol: &str, order_id: &str) -> Result<()> {
        let mut params = HashMap::new();
        params.insert("symbol", symbol.to_string());
        params.insert("orderId", order_id.to_string());

        let _: CancelOrderResponse = self.signed_delete("order", params).await?;

        Ok(())
    }

    async fn get_order_status(&self, symbol: &str, order_id: &str) -> Result<OrderResult> {
        let mut params = HashMap::new();
        params.insert("symbol", symbol.to_string());
        params.insert("orderId", order_id.to_string());

        let response: QueryOrderResponse = self.signed_get("order", params).await?;

        let avg_price = if response.executed_qty.is_zero() {
            response.price
        } else {
            response.cummulative_quote_qty / response.executed_qty
        };

        Ok(OrderResult {
            order_id: response.order_id.to_string(),
            client_order_id: response.client_order_id,
            status: Self::convert_status(&response.status),
            filled_quantity: response.executed_qty,
            average_price: avg_price,
            fees: Decimal::ZERO, // Not available in query response
            fee_asset: String::new(),
            updated_at: response.update_time,
        })
    }

    async fn get_open_orders(&self, symbol: &str) -> Result<Vec<OrderResult>> {
        let mut params = HashMap::new();
        params.insert("symbol", symbol.to_string());

        let orders: Vec<QueryOrderResponse> = self.signed_get("openOrders", params).await?;

        Ok(orders
            .into_iter()
            .map(|o| {
                let avg_price = if o.executed_qty.is_zero() {
                    o.price
                } else {
                    o.cummulative_quote_qty / o.executed_qty
                };

                OrderResult {
                    order_id: o.order_id.to_string(),
                    client_order_id: o.client_order_id,
                    status: Self::convert_status(&o.status),
                    filled_quantity: o.executed_qty,
                    average_price: avg_price,
                    fees: Decimal::ZERO,
                    fee_asset: String::new(),
                    updated_at: o.update_time,
                }
            })
            .collect())
    }

    async fn cancel_all_orders(&self, symbol: &str) -> Result<u32> {
        let mut params = HashMap::new();
        params.insert("symbol", symbol.to_string());

        let cancelled: Vec<CancelOrderResponse> = self.signed_delete("openOrders", params).await?;

        Ok(cancelled.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sign() {
        // Example from Binance API docs
        let client = BinanceClient::new(
            "vmPUZE6mv9SD5VNHk4HlWFsOr6aKE2zvsw0MuIgwCIPy6utIco14y7Ju91duEh8A".to_string(),
            "NhqPtmdSJYdKjVHjA7PZj4Mge3R5YNiP1e3UZjInClVN65XAbvqqM6A7H5fATj0j".to_string(),
            false,
        );

        let signature = client.sign("symbol=LTCBTC&side=BUY&type=LIMIT&timeInForce=GTC&quantity=1&price=0.1&recvWindow=5000&timestamp=1499827319559");
        assert_eq!(
            signature,
            "c8db56825ae71d6d79447849e617115f4a920fa2acdcab2b053c4b2838bd6b71"
        );
    }

    #[test]
    fn test_convert_status() {
        assert_eq!(
            BinanceClient::convert_status("NEW"),
            OrderStatus::Acknowledged
        );
        assert_eq!(BinanceClient::convert_status("FILLED"), OrderStatus::Filled);
        assert_eq!(
            BinanceClient::convert_status("PARTIALLY_FILLED"),
            OrderStatus::PartiallyFilled
        );
        assert_eq!(
            BinanceClient::convert_status("CANCELED"),
            OrderStatus::Cancelled
        );
        assert_eq!(
            BinanceClient::convert_status("REJECTED"),
            OrderStatus::Rejected
        );
    }
}
