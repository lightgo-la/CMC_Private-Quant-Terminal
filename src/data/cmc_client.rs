use crate::data::models::{AssetMarketsSnapshot, CmcKeyInfo, MarketTick};
use crate::data::read_config_env_var;
use crate::stats::liquidity::{MarketQuote, MarketType};
use chrono::Utc;
use reqwest::Client;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tokio::time::timeout;

const CMC_BASE_URL: &str = "https://pro-api.coinmarketcap.com";
const DIRECT_VENUE_TIMEOUT: Duration = Duration::from_millis(4_200);

pub fn load_api_key_from_env_or_dotenv() -> String {
    read_config_env_var("CMC_API_KEY")
}

pub fn build_shared_http_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(15))
        .pool_idle_timeout(Duration::from_secs(60))
        .user_agent("CMCPrivateQuantTerminal/0.2")
        .build()
        .unwrap_or_else(|_| Client::new())
}

#[derive(Debug, Clone)]
pub struct LiveFetchDiagnostics {
    pub elapsed_ms: u128,
    pub partial_warnings: Vec<String>,
}

#[derive(Clone)]
pub struct CmcApiClient {
    http: Client,
    api_key: String,
}

#[derive(Debug, Clone)]
struct DexPoolEntry {
    base_symbol: String,
    pair_name: String,
    dex_slug: String,
    network_slug: String,
    contract_short: String,
    price_usd: f64,
    volume_24h_usd: f64,
    pct_1h: f64,
    pct_24h: f64,
    updated_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SpotReference {
    pub symbol: String,
    pub name: String,
    pub price: f64,
    pub cex_vol: f64,
    pub dex_vol: f64,
    pub total_vol: f64,
    pub platform: String,
}

#[derive(Debug, Clone)]
struct DirectCexQuote {
    canonical_symbol: String,
    exchange: String,
    pair: String,
    price_usd: f64,
    volume_24h_usd: f64,
}

impl CmcApiClient {
    pub fn new(api_key: String) -> Self {
        Self::with_client(build_shared_http_client(), api_key)
    }

    pub fn with_client(http: Client, api_key: String) -> Self {
        Self { http, api_key }
    }

    pub fn has_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    async fn get_cmc_json_with_retry(&self, url: &str, label: &str) -> Result<Value, String> {
        let mut last_err = String::new();
        for attempt in 0..2u8 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(420)).await;
            }
            let send_res = self
                .http
                .get(url)
                .header("X-CMC_PRO_API_KEY", self.api_key.trim())
                .header("Accept", "application/json")
                .send()
                .await;

            let resp = match send_res {
                Ok(r) => r,
                Err(e) => {
                    last_err = format!("{label} 요청 실패: {e}");
                    continue;
                }
            };

            let status = resp.status();
            let code = status.as_u16();
            if (code == 429 || code >= 500) && attempt == 0 {
                last_err = format!("{label} 일시 지연 (HTTP {code})");
                continue;
            }

            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("{label} JSON 파싱 실패: {e}"))?;

            if !status.is_success() {
                let msg = body
                    .pointer("/status/error_message")
                    .and_then(Value::as_str)
                    .unwrap_or("API error");
                return Err(format!("{label} 오류 ({code}): {msg}"));
            }
            return Ok(body);
        }
        Err(last_err)
    }

    pub async fn fetch_key_info(&self) -> Result<(CmcKeyInfo, u128), String> {
        if !self.has_key() {
            return Err("CMC API Key가 설정되어 있지 않습니다.".into());
        }
        let start = Instant::now();
        let url = format!("{CMC_BASE_URL}/v1/key/info");
        let body = self.get_cmc_json_with_retry(&url, "Key info").await?;
        let elapsed_ms = start.elapsed().as_millis();

        let info = CmcKeyInfo {
            credit_limit_monthly: body
                .pointer("/data/plan/credit_limit_monthly")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            credits_used_month: body
                .pointer("/data/usage/current_month/credits_used")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            credits_left_month: body
                .pointer("/data/usage/current_month/credits_left")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            rate_limit_minute: body
                .pointer("/data/plan/rate_limit_minute")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            requests_left_minute: body
                .pointer("/data/usage/current_minute/requests_left")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        };
        Ok((info, elapsed_ms))
    }

    pub async fn fetch_latest_ticks(&self, limit: usize) -> Result<(Vec<MarketTick>, u128), String> {
        let (ticks, diag) = self.fetch_latest_ticks_with_diagnostics(limit).await?;
        Ok((ticks, diag.elapsed_ms))
    }

    pub async fn fetch_latest_ticks_with_diagnostics(
        &self,
        limit: usize,
    ) -> Result<(Vec<MarketTick>, LiveFetchDiagnostics), String> {
        if !self.has_key() {
            return Err("CMC API Key가 비어 있습니다.".into());
        }

        let start = Instant::now();
        let now = Utc::now().to_rfc3339();
        let spot_url = format!(
            "{CMC_BASE_URL}/v1/cryptocurrency/listings/latest?limit={limit}&convert=USD"
        );

        // Execute CMC Spot and multi-chain DEX requests concurrently instead of serially
        let (spot_res, eth_dex_res, sol_dex_res) = tokio::join!(
            self.get_cmc_json_with_retry(&spot_url, "CMC Spot"),
            self.fetch_dex_pools("uniswap-v3", "ethereum"),
            self.fetch_dex_pools("raydium", "solana"),
        );

        let body = spot_res?;
        let mut ticks = Vec::new();
        let mut partial_warnings = Vec::new();

        if let Some(arr) = body.get("data").and_then(Value::as_array) {
            for item in arr {
                let symbol = item
                    .get("symbol")
                    .and_then(Value::as_str)
                    .unwrap_or("UNKNOWN")
                    .to_string();
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(&symbol)
                    .to_string();
                let usd = item.pointer("/quote/USD");
                let price = usd
                    .and_then(|q| q.get("price"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let vol = usd
                    .and_then(|q| q.get("volume_24h"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let chg_1h = usd
                    .and_then(|q| q.get("percent_change_1h"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let chg_24h = usd
                    .and_then(|q| q.get("percent_change_24h"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let updated_at = usd
                    .and_then(|q| q.get("last_updated"))
                    .and_then(Value::as_str)
                    .map(str::to_string);

                if price.is_finite() && price > 0.0 && vol.is_finite() && vol > 0.0 {
                    ticks.push(MarketTick {
                        symbol,
                        name,
                        source: "CMC Spot".into(),
                        price_usd: price,
                        volume_24h_usd: vol,
                        percent_change_1h: chg_1h,
                        percent_change_24h: chg_24h,
                        timestamp_utc: now.clone(),
                        upstream_updated_at: updated_at,
                    });
                }
            }
        }

        for (label, dex_res) in [("Ethereum DEX", eth_dex_res), ("Solana DEX", sol_dex_res)] {
            match dex_res {
                Ok(pools) => {
                    let mut added = 0usize;
                    for pool in pools {
                        if added >= 3 {
                            break;
                        }
                        if pool.price_usd > 0.0 && pool.volume_24h_usd > 100_000.0 {
                            ticks.push(MarketTick {
                                symbol: format!("{} [{}]", pool.pair_name, pool.contract_short),
                                name: format!("{} ({})", pool.pair_name, pool.network_slug),
                                source: format!("DEX {} · {}", pool.dex_slug, pool.network_slug),
                                price_usd: pool.price_usd,
                                volume_24h_usd: pool.volume_24h_usd,
                                percent_change_1h: pool.pct_1h,
                                percent_change_24h: pool.pct_24h,
                                timestamp_utc: now.clone(),
                                upstream_updated_at: pool.updated_at,
                            });
                            added += 1;
                        }
                    }
                }
                Err(err) => {
                    partial_warnings.push(format!("{label}: {err}"));
                }
            }
        }

        let elapsed_ms = start.elapsed().as_millis();
        Ok((
            ticks,
            LiveFetchDiagnostics {
                elapsed_ms,
                partial_warnings,
            },
        ))
    }

    async fn fetch_dex_pools(
        &self,
        dex_slug: &str,
        network_slug: &str,
    ) -> Result<Vec<DexPoolEntry>, String> {
        let url = format!(
            "{CMC_BASE_URL}/v4/dex/spot-pairs/latest?dex_slug={dex_slug}&network_slug={network_slug}"
        );
        let body = self
            .get_cmc_json_with_retry(&url, &format!("DEX {dex_slug}"))
            .await?;
        Ok(parse_cmc_dex_pool_items(&body, Some(dex_slug), Some(network_slug)))
    }

    async fn fetch_targeted_asset_dex_pools(
        &self,
        network_slug: &str,
        base_symbol: &str,
    ) -> Result<Vec<DexPoolEntry>, String> {
        let url = format!(
            "{CMC_BASE_URL}/v4/dex/spot-pairs/latest?network_slug={network_slug}&base_asset_symbol={base_symbol}&limit=10"
        );
        let body = self
            .get_cmc_json_with_retry(&url, &format!("DEX {base_symbol}/{network_slug}"))
            .await?;
        Ok(parse_cmc_dex_pool_items(&body, None, Some(network_slug)))
    }

    pub async fn fetch_live_liquidity_snapshots(
        &self,
    ) -> Result<(Vec<AssetMarketsSnapshot>, u128), String> {
        let (snaps, diag) = self.fetch_live_liquidity_with_diagnostics().await?;
        Ok((snaps, diag.elapsed_ms))
    }

    pub async fn fetch_live_liquidity_with_diagnostics(
        &self,
    ) -> Result<(Vec<AssetMarketsSnapshot>, LiveFetchDiagnostics), String> {
        if !self.has_key() {
            return Err("CMC API Key가 비어 있습니다.".into());
        }
        let start = Instant::now();
        let now = Utc::now().to_rfc3339();

        let symbols_param = "PAXG,XAUT,ONDO,USDY,ETH,BTC,SOL,USDC";
        let quote_url = format!(
            "{CMC_BASE_URL}/v1/cryptocurrency/quotes/latest?symbol={symbols_param}&convert=USD"
        );

        // Fire CMC reference quotes, multi-chain + targeted RWA DEX pools, and direct CEX exchange
        // books concurrently for real venue-level dispersion without serial RTT buildup.
        let (
            q_res,
            eth_uni_res,
            arb_uni_res,
            sol_ray_res,
            rwa_paxg_dex_res,
            rwa_ondo_dex_res,
            rwa_usdy_dex_res,
            binance_res,
            bybit_res,
            okx_res,
            kraken_res,
            bitfinex_res,
        ) = tokio::join!(
            self.get_cmc_json_with_retry(&quote_url, "CMC Quotes"),
            self.fetch_dex_pools("uniswap-v3", "ethereum"),
            self.fetch_dex_pools("uniswap-v3", "arbitrum"),
            self.fetch_dex_pools("raydium", "solana"),
            self.fetch_targeted_asset_dex_pools("ethereum", "PAXG"),
            self.fetch_targeted_asset_dex_pools("ethereum", "ONDO"),
            self.fetch_targeted_asset_dex_pools("solana", "USDY"),
            fetch_binance_spot_quotes(&self.http),
            fetch_bybit_spot_quotes(&self.http),
            fetch_okx_spot_quotes(&self.http),
            fetch_kraken_spot_quotes(&self.http),
            fetch_bitfinex_spot_quotes(&self.http),
        );

        let q_body = q_res?;
        let mut partial_warnings = Vec::new();

        let mut spot_map: HashMap<String, SpotReference> = HashMap::new();
        if let Some(obj) = q_body.get("data").and_then(Value::as_object) {
            for (_k, item) in obj {
                // Handle both object-per-symbol and array-per-symbol shapes cleanly
                let node = if let Some(first) = item.as_array().and_then(|a| a.first()) {
                    first
                } else {
                    item
                };
                let sym = node
                    .get("symbol")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = node
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(&sym)
                    .to_string();
                let platform = node
                    .pointer("/platform/name")
                    .and_then(Value::as_str)
                    .unwrap_or("Multi-Chain")
                    .to_string();
                let usd = node.pointer("/quote/USD");
                let price = usd
                    .and_then(|q| q.get("price"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let total_vol = usd
                    .and_then(|q| q.get("volume_24h"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let cex_vol = usd
                    .and_then(|q| q.get("cex_volume_24h"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let dex_vol = usd
                    .and_then(|q| q.get("dex_volume_24h"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);

                if price.is_finite() && price > 0.0 && total_vol > 0.0 {
                    spot_map.insert(
                        sym.to_uppercase(),
                        SpotReference {
                            symbol: sym,
                            name,
                            price,
                            cex_vol,
                            dex_vol,
                            total_vol,
                            platform,
                        },
                    );
                }
            }
        }

        let mut all_pools: Vec<DexPoolEntry> = Vec::new();
        for (label, res, is_optional_targeted) in [
            ("Uniswap-Eth", eth_uni_res, false),
            ("Uniswap-Arb", arb_uni_res, false),
            ("Raydium-Sol", sol_ray_res, false),
            ("DEX-PAXG", rwa_paxg_dex_res, true),
            ("DEX-ONDO", rwa_ondo_dex_res, true),
            ("DEX-USDY", rwa_usdy_dex_res, true),
        ] {
            match res {
                Ok(mut pools) => all_pools.append(&mut pools),
                Err(e) if !is_optional_targeted => partial_warnings.push(format!("{label}: {e}")),
                Err(_) => {}
            }
        }

        let mut direct_cex: Vec<DirectCexQuote> = Vec::new();
        for (venue_name, res) in [
            ("Binance", binance_res),
            ("Bybit", bybit_res),
            ("OKX", okx_res),
            ("Kraken", kraken_res),
            ("Bitfinex", bitfinex_res),
        ] {
            match res {
                Ok(mut rows) => direct_cex.append(&mut rows),
                Err(e) => partial_warnings.push(format!("{venue_name}: {e}")),
            }
        }

        let specs: [(&str, &str, &[&str]); 8] = [
            ("PAXG", "RWA · Tokenized Gold", &["PAXG"]),
            ("XAUT", "RWA · Tokenized Gold", &["XAUT"]),
            ("USDY", "RWA · Tokenized Treasury", &["USDY"]),
            ("ONDO", "RWA · Governance", &["ONDO"]),
            ("ETH", "Cross-Chain Benchmark", &["ETH", "WETH"]),
            ("BTC", "Cross-Chain Benchmark", &["BTC", "WBTC"]),
            ("SOL", "Cross-Chain Benchmark", &["SOL", "WSOL"]),
            ("USDC", "Stablecoin Peg Benchmark", &["USDC", "USDC.E"]),
        ];

        let mut snapshots = Vec::new();
        for (canon, category, aliases) in specs {
            let spot_opt = spot_map.get(canon);
            let cex_for_asset: Vec<MarketQuote> = direct_cex
                .iter()
                .filter(|c| c.canonical_symbol == canon)
                .map(|c| MarketQuote {
                    exchange: c.exchange.clone(),
                    chain: "CEX".into(),
                    pair: c.pair.clone(),
                    market_type: MarketType::Cex,
                    price_usd: c.price_usd,
                    volume_24h_usd: c.volume_24h_usd,
                })
                .collect();

            let mut seen_pool_keys: HashSet<String> = HashSet::new();
            let mut dex_for_asset: Vec<MarketQuote> = Vec::new();
            for pool in &all_pools {
                let upper = pool.base_symbol.to_uppercase();
                if aliases.contains(&upper.as_str()) {
                    let dedup_key = format!(
                        "{}:{}:{}",
                        pool.network_slug, pool.dex_slug, pool.contract_short
                    );
                    if !seen_pool_keys.insert(dedup_key) {
                        continue;
                    }
                    dex_for_asset.push(MarketQuote {
                        exchange: format!("{} ({})", pool.dex_slug, pool.contract_short),
                        chain: pool.network_slug.clone(),
                        pair: pool.pair_name.clone(),
                        market_type: MarketType::Dex,
                        price_usd: pool.price_usd,
                        volume_24h_usd: pool.volume_24h_usd,
                    });
                }
            }

            let quotes = reconcile_asset_venue_quotes(spot_opt, &cex_for_asset, &dex_for_asset);

            if !quotes.is_empty() {
                let display_name = spot_opt
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| canon.to_string());
                snapshots.push(AssetMarketsSnapshot {
                    symbol: canon.to_string(),
                    name: display_name,
                    category: category.to_string(),
                    quotes,
                    timestamp_utc: now.clone(),
                });
            }
        }

        let elapsed_ms = start.elapsed().as_millis();
        if snapshots.is_empty() {
            Err("CMC Live 유동성 스냅샷을 생성하지 못했습니다.".into())
        } else {
            Ok((
                snapshots,
                LiveFetchDiagnostics {
                    elapsed_ms,
                    partial_warnings,
                },
            ))
        }
    }
}

/// Combines individual CEX venue quotes, deduplicated on-chain DEX pools, and unaccounted
/// global CEX/DEX residual liquidity from CMC Spot reference without dropping CEX volume
/// when `>= 3` DEX pools match and without double-counting matched venues.
pub fn reconcile_asset_venue_quotes(
    spot_opt: Option<&SpotReference>,
    direct_cex_quotes: &[MarketQuote],
    dex_pool_quotes: &[MarketQuote],
) -> Vec<MarketQuote> {
    let mut quotes: Vec<MarketQuote> = Vec::new();
    let mut matched_cex_vol = 0.0;
    let mut matched_dex_vol = 0.0;

    for cq in direct_cex_quotes {
        if !cq.price_usd.is_finite()
            || cq.price_usd <= 0.0
            || !cq.volume_24h_usd.is_finite()
            || cq.volume_24h_usd < 5_000.0
        {
            continue;
        }
        if let Some(sp) = spot_opt {
            let rel = ((cq.price_usd - sp.price) / sp.price).abs();
            if rel > 0.30 {
                continue;
            }
        }
        matched_cex_vol += cq.volume_24h_usd;
        quotes.push(cq.clone());
    }

    for dq in dex_pool_quotes {
        if !dq.price_usd.is_finite()
            || dq.price_usd <= 0.0
            || !dq.volume_24h_usd.is_finite()
            || dq.volume_24h_usd < 15_000.0
        {
            continue;
        }
        if let Some(sp) = spot_opt {
            let rel = ((dq.price_usd - sp.price) / sp.price).abs();
            let max_drift = if dq.volume_24h_usd >= 250_000.0 {
                0.35
            } else {
                0.08
            };
            if rel > max_drift {
                continue;
            }
        }
        matched_dex_vol += dq.volume_24h_usd;
        quotes.push(dq.clone());
    }

    if let Some(sp) = spot_opt {
        let effective_cex_total = if sp.cex_vol > 0.0 {
            sp.cex_vol
        } else {
            (sp.total_vol - sp.dex_vol.max(matched_dex_vol)).max(0.0)
        };

        let residual_cex = (effective_cex_total - matched_cex_vol).max(0.0);
        if matched_cex_vol <= 0.0 && effective_cex_total > 1_000.0 {
            quotes.push(MarketQuote {
                exchange: "CMC CEX Aggregate".into(),
                chain: "CEX".into(),
                pair: format!("{}/USD (Spot)", sp.symbol),
                market_type: MarketType::Cex,
                price_usd: sp.price,
                volume_24h_usd: effective_cex_total,
            });
        } else if residual_cex > 25_000.0 && residual_cex > effective_cex_total * 0.05 {
            quotes.push(MarketQuote {
                exchange: "Other Global CEXs".into(),
                chain: "CEX".into(),
                pair: format!("{}/USD (CEX Residual)", sp.symbol),
                market_type: MarketType::Cex,
                price_usd: sp.price,
                volume_24h_usd: residual_cex,
            });
        }

        let residual_dex = (sp.dex_vol - matched_dex_vol).max(0.0);
        if residual_dex > 10_000.0 {
            quotes.push(MarketQuote {
                exchange: "Other On-Chain DEXs".into(),
                chain: sp.platform.clone(),
                pair: format!("{}/DEX Residual", sp.symbol),
                market_type: MarketType::Dex,
                price_usd: sp.price,
                volume_24h_usd: residual_dex,
            });
        }

        if quotes.is_empty() && sp.total_vol > 0.0 {
            quotes.push(MarketQuote {
                exchange: "CMC Global Spot".into(),
                chain: sp.platform.clone(),
                pair: format!("{}/USD", sp.symbol),
                market_type: MarketType::Cex,
                price_usd: sp.price,
                volume_24h_usd: sp.total_vol,
            });
        }
    }

    quotes
}

fn parse_cmc_dex_pool_items(
    body: &Value,
    fallback_dex: Option<&str>,
    fallback_net: Option<&str>,
) -> Vec<DexPoolEntry> {
    let mut pools = Vec::new();
    let Some(arr) = body.get("data").and_then(Value::as_array) else {
        return pools;
    };

    for item in arr {
        let base_sym = item
            .get("base_asset_symbol")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let pair_name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&base_sym)
            .to_string();
        let dex_slug = item
            .get("dex_slug")
            .and_then(Value::as_str)
            .or(fallback_dex)
            .unwrap_or("dex")
            .to_string();
        let net = item
            .get("network_slug")
            .and_then(Value::as_str)
            .or(fallback_net)
            .unwrap_or("chain")
            .to_string();
        let contract = item
            .get("contract_address")
            .and_then(Value::as_str)
            .unwrap_or("pool");
        let contract_short = extract_char_tail(contract, 4);

        if let Some(q0) = item
            .get("quote")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
        {
            let price = q0.get("price").and_then(Value::as_f64).unwrap_or(0.0);
            let vol = q0.get("volume_24h").and_then(Value::as_f64).unwrap_or(0.0);
            let raw_1h = q0
                .get("percent_change_price_1h")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let raw_24h = q0
                .get("percent_change_price_24h")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let updated_at = q0
                .get("last_updated")
                .and_then(Value::as_str)
                .map(str::to_string);

            if price.is_finite() && price > 0.0 && vol.is_finite() && vol > 0.0 {
                pools.push(DexPoolEntry {
                    base_symbol: base_sym,
                    pair_name,
                    dex_slug,
                    network_slug: net,
                    contract_short,
                    price_usd: price,
                    volume_24h_usd: vol,
                    pct_1h: normalize_dex_pct(raw_1h),
                    pct_24h: normalize_dex_pct(raw_24h),
                    updated_at,
                });
            }
        }
    }
    pools
}

async fn fetch_binance_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://api.binance.com/api/v3/ticker/24hr?symbols=%5B%22PAXGUSDT%22,%22BTCUSDT%22,%22ETHUSDT%22,%22SOLUSDT%22,%22ONDOUSDT%22%5D";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("연결 실패 ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let arr: Vec<Value> = resp.json().await.map_err(|e| format!("파싱 실패 ({e})"))?;
        let mut out = Vec::new();
        for item in arr {
            let sym = item.get("symbol").and_then(Value::as_str).unwrap_or("");
            let (canon, pair) = match sym {
                "PAXGUSDT" => ("PAXG", "PAXG/USDT"),
                "BTCUSDT" => ("BTC", "BTC/USDT"),
                "ETHUSDT" => ("ETH", "ETH/USDT"),
                "SOLUSDT" => ("SOL", "SOL/USDT"),
                "ONDOUSDT" => ("ONDO", "ONDO/USDT"),
                _ => continue,
            };
            let price = item
                .get("lastPrice")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            let quote_vol = item
                .get("quoteVolume")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            if price > 0.0 && quote_vol > 0.0 {
                out.push(DirectCexQuote {
                    canonical_symbol: canon.into(),
                    exchange: "Binance".into(),
                    pair: pair.into(),
                    price_usd: price,
                    volume_24h_usd: quote_vol,
                });
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "타임아웃".to_string())?
}

async fn fetch_bybit_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://api.bybit.com/v5/market/tickers?category=spot";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("연결 실패 ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let body: Value = resp.json().await.map_err(|e| format!("파싱 실패 ({e})"))?;
        let mut out = Vec::new();
        if let Some(arr) = body.pointer("/result/list").and_then(Value::as_array) {
            for item in arr {
                let sym = item.get("symbol").and_then(Value::as_str).unwrap_or("");
                let (canon, pair) = match sym {
                    "PAXGUSDT" => ("PAXG", "PAXG/USDT"),
                    "XAUTUSDT" => ("XAUT", "XAUT/USDT"),
                    "USDYUSDT" => ("USDY", "USDY/USDT"),
                    "ONDOUSDT" => ("ONDO", "ONDO/USDT"),
                    "BTCUSDT" => ("BTC", "BTC/USDT"),
                    "ETHUSDT" => ("ETH", "ETH/USDT"),
                    "SOLUSDT" => ("SOL", "SOL/USDT"),
                    "USDCUSDT" => ("USDC", "USDC/USDT"),
                    _ => continue,
                };
                let price = item
                    .get("lastPrice")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let turnover = item
                    .get("turnover24h")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                if price > 0.0 && turnover > 0.0 {
                    out.push(DirectCexQuote {
                        canonical_symbol: canon.into(),
                        exchange: "Bybit".into(),
                        pair: pair.into(),
                        price_usd: price,
                        volume_24h_usd: turnover,
                    });
                }
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "타임아웃".to_string())?
}

async fn fetch_okx_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://www.okx.com/api/v5/market/tickers?instType=SPOT";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("연결 실패 ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let body: Value = resp.json().await.map_err(|e| format!("파싱 실패 ({e})"))?;
        let mut out = Vec::new();
        if let Some(arr) = body.get("data").and_then(Value::as_array) {
            for item in arr {
                let inst = item.get("instId").and_then(Value::as_str).unwrap_or("");
                let (canon, pair) = match inst {
                    "PAXG-USDT" => ("PAXG", "PAXG/USDT"),
                    "XAUT-USDT" => ("XAUT", "XAUT/USDT"),
                    "ONDO-USDT" => ("ONDO", "ONDO/USDT"),
                    "BTC-USDT" => ("BTC", "BTC/USDT"),
                    "ETH-USDT" => ("ETH", "ETH/USDT"),
                    "SOL-USDT" => ("SOL", "SOL/USDT"),
                    "USDC-USDT" => ("USDC", "USDC/USDT"),
                    _ => continue,
                };
                let price = item
                    .get("last")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let base_vol = item
                    .get("vol24h")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let vol_usd = base_vol * price;
                if price > 0.0 && vol_usd > 0.0 {
                    out.push(DirectCexQuote {
                        canonical_symbol: canon.into(),
                        exchange: "OKX".into(),
                        pair: pair.into(),
                        price_usd: price,
                        volume_24h_usd: vol_usd,
                    });
                }
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "타임아웃".to_string())?
}

async fn fetch_kraken_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://api.kraken.com/0/public/Ticker?pair=PAXGUSD,XBTUSD,ETHUSD,SOLUSD,ONDOUSD,USDCUSD";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("연결 실패 ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let body: Value = resp.json().await.map_err(|e| format!("파싱 실패 ({e})"))?;
        let mut out = Vec::new();
        if let Some(obj) = body.get("result").and_then(Value::as_object) {
            for (k, item) in obj {
                let ku = k.to_uppercase();
                let (canon, pair) = if ku.contains("PAXG") {
                    ("PAXG", "PAXG/USD")
                } else if ku.contains("XBT") || ku.contains("BTC") {
                    ("BTC", "BTC/USD")
                } else if ku.contains("ETH") {
                    ("ETH", "ETH/USD")
                } else if ku.contains("SOL") {
                    ("SOL", "SOL/USD")
                } else if ku.contains("ONDO") {
                    ("ONDO", "ONDO/USD")
                } else if ku.contains("USDC") {
                    ("USDC", "USDC/USD")
                } else {
                    continue;
                };
                let price = item
                    .get("c")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let base_vol_24h = item
                    .get("v")
                    .and_then(Value::as_array)
                    .and_then(|a| a.get(1))
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let vol_usd = base_vol_24h * price;
                if price > 0.0 && vol_usd > 0.0 {
                    out.push(DirectCexQuote {
                        canonical_symbol: canon.into(),
                        exchange: "Kraken".into(),
                        pair: pair.into(),
                        price_usd: price,
                        volume_24h_usd: vol_usd,
                    });
                }
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "타임아웃".to_string())?
}

async fn fetch_bitfinex_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://api-pub.bitfinex.com/v2/tickers?symbols=tPAXG:USD,tXAUT:USD,tBTCUSD,tETHUSD,tSOLUSD,tUSTUSD";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("연결 실패 ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let rows: Vec<Value> = resp.json().await.map_err(|e| format!("파싱 실패 ({e})"))?;
        let mut out = Vec::new();
        for row in rows {
            let Some(arr) = row.as_array() else {
                continue;
            };
            if arr.len() < 9 {
                continue;
            }
            let sym = arr[0].as_str().unwrap_or("");
            let (canon, pair) = match sym {
                "tPAXG:USD" => ("PAXG", "PAXG/USD"),
                "tXAUT:USD" => ("XAUT", "XAUT/USD"),
                "tBTCUSD" => ("BTC", "BTC/USD"),
                "tETHUSD" => ("ETH", "ETH/USD"),
                "tSOLUSD" => ("SOL", "SOL/USD"),
                _ => continue,
            };
            let last_price = arr[7].as_f64().unwrap_or(0.0);
            let base_vol = arr[8].as_f64().unwrap_or(0.0);
            let vol_usd = base_vol * last_price;
            if last_price > 0.0 && vol_usd > 0.0 {
                out.push(DirectCexQuote {
                    canonical_symbol: canon.into(),
                    exchange: "Bitfinex".into(),
                    pair: pair.into(),
                    price_usd: last_price,
                    volume_24h_usd: vol_usd,
                });
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "타임아웃".to_string())?
}

/// UTF-8 safe tail character extractor (prevents multi-byte boundary panics).
fn extract_char_tail(s: &str, tail_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() > tail_chars + 1 {
        chars[chars.len() - tail_chars..].iter().collect()
    } else {
        s.to_string()
    }
}

fn normalize_dex_pct(raw: f64) -> f64 {
    if !raw.is_finite() {
        0.0
    } else if raw.abs() <= 1.0 {
        raw * 100.0
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_char_tail_handles_multibyte_utf8_safely() {
        assert_eq!(extract_char_tail("0x9988aabb12cd", 4), "12cd");
        assert_eq!(extract_char_tail("풀주소_가나다라마바", 4), "다라마바");
        assert_eq!(extract_char_tail("abc", 4), "abc");
    }

    #[test]
    fn test_reconcile_preserves_cex_volume_even_when_three_or_more_dex_pools_match() {
        let spot = SpotReference {
            symbol: "ETH".into(),
            name: "Ethereum".into(),
            price: 3400.0,
            cex_vol: 15_000_000_000.0,
            dex_vol: 1_500_000_000.0,
            total_vol: 16_500_000_000.0,
            platform: "Ethereum".into(),
        };
        let direct_cex = vec![
            MarketQuote {
                exchange: "Binance".into(),
                chain: "CEX".into(),
                pair: "ETH/USDT".into(),
                market_type: MarketType::Cex,
                price_usd: 3401.2,
                volume_24h_usd: 6_000_000_000.0,
            },
            MarketQuote {
                exchange: "Bybit".into(),
                chain: "CEX".into(),
                pair: "ETH/USDT".into(),
                market_type: MarketType::Cex,
                price_usd: 3399.4,
                volume_24h_usd: 3_000_000_000.0,
            },
        ];
        let dex_pools = vec![
            MarketQuote {
                exchange: "uniswap-v3 (11aa)".into(),
                chain: "ethereum".into(),
                pair: "WETH/USDC".into(),
                market_type: MarketType::Dex,
                price_usd: 3402.5,
                volume_24h_usd: 400_000_000.0,
            },
            MarketQuote {
                exchange: "uniswap-v3 (22bb)".into(),
                chain: "arbitrum".into(),
                pair: "WETH/USDC".into(),
                market_type: MarketType::Dex,
                price_usd: 3403.0,
                volume_24h_usd: 250_000_000.0,
            },
            MarketQuote {
                exchange: "uniswap-v3 (33cc)".into(),
                chain: "ethereum".into(),
                pair: "WETH/USDT".into(),
                market_type: MarketType::Dex,
                price_usd: 3398.8,
                volume_24h_usd: 200_000_000.0,
            },
        ];

        let reconciled = reconcile_asset_venue_quotes(Some(&spot), &direct_cex, &dex_pools);
        let total_reconciled: f64 = reconciled.iter().map(|q| q.volume_24h_usd).sum();
        // 6B + 3B + 6B(residual CEX) + 0.85B(DEX) + 0.65B(residual DEX) == 16.5B exact conservation!
        assert!((total_reconciled - 16_500_000_000.0).abs() < 1.0);
        assert!(reconciled.iter().any(|q| q.exchange == "Binance"));
        assert!(reconciled.iter().any(|q| q.exchange == "Other Global CEXs"));
        assert!(reconciled.iter().any(|q| q.exchange == "Other On-Chain DEXs"));
    }
}
