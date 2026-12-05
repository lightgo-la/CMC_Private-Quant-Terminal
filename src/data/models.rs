use crate::stats::liquidity::MarketQuote;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CmcKeyInfo {
    pub credit_limit_monthly: u64,
    pub credits_used_month: u64,
    pub credits_left_month: u64,
    pub rate_limit_minute: u64,
    pub requests_left_minute: u64,
    /// RFC 3339 instant when the monthly credit quota resets (`plan.credit_limit_monthly_reset_timestamp`).
    #[serde(default)]
    pub credit_reset_utc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketTick {
    pub symbol: String,
    pub name: String,
    pub source: String,
    pub price_usd: f64,
    pub volume_24h_usd: f64,
    pub percent_change_1h: f64,
    pub percent_change_24h: f64,
    pub timestamp_utc: String,
    #[serde(default)]
    pub upstream_updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetMarketsSnapshot {
    pub symbol: String,
    pub name: String,
    pub category: String,
    pub quotes: Vec<MarketQuote>,
    pub timestamp_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnomalyEvent {
    pub id: u64,
    pub timestamp_utc: String,
    pub symbol: String,
    pub name: String,
    pub source: String,
    pub price_usd: f64,
    pub volume_24h_usd: f64,
    pub welford_vol_z: f64,
    pub rolling_vol_z: f64,
    pub welford_price_z: f64,
    pub rolling_price_z: f64,
    pub max_abs_z: f64,
    pub volume_vs_mean_ratio: f64,
    pub trigger_reason: String,
}

/// Whole-market context from `/v1/global-metrics/quotes/latest` (Tab 01 banner).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GlobalMarketSnapshot {
    pub total_market_cap_usd: f64,
    pub total_volume_24h_usd: f64,
    /// Total market cap change versus yesterday, in percent.
    pub market_cap_change_24h_pct: f64,
    pub btc_dominance_pct: f64,
    pub eth_dominance_pct: f64,
    pub stablecoin_market_cap_usd: f64,
    pub last_updated: Option<String>,
}
