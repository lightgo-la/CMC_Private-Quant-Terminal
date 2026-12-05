use crate::data::models::{AssetMarketsSnapshot, CmcKeyInfo, GlobalMarketSnapshot, MarketTick};
use crate::data::read_config_env_var;
use crate::stats::liquidity::{MarketQuote, MarketType};
use chrono::Utc;
use reqwest::Client;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::timeout;

const CMC_BASE_URL: &str = "https://pro-api.coinmarketcap.com";
const DIRECT_VENUE_TIMEOUT: Duration = Duration::from_millis(4_200);
/// Max relative deviation from the CMC reference before a venue quote is treated as bad data.
const MAX_CEX_REFERENCE_DRIFT: f64 = 0.10;
const MAX_DEX_REFERENCE_DRIFT_DEEP: f64 = 0.05;
const MAX_DEX_REFERENCE_DRIFT_THIN: f64 = 0.03;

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
    /// CMC credits actually charged for this fetch (sum of `status.credit_count`).
    pub credits_used: u64,
}

#[derive(Clone)]
pub struct CmcApiClient {
    http: Client,
    api_key: String,
    credits_used: Arc<AtomicU64>,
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
    quote_ccy: QuoteCcy,
    /// Last price in `quote_ccy` units.
    price_quote: f64,
    /// 24h turnover in `quote_ccy` units.
    volume_24h_quote: f64,
}

impl CmcApiClient {
    pub fn new(api_key: String) -> Self {
        Self::with_client(build_shared_http_client(), api_key)
    }

    pub fn with_client(http: Client, api_key: String) -> Self {
        Self {
            http,
            api_key,
            credits_used: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Total CMC credits charged so far through this client instance.
    pub fn credits_used(&self) -> u64 {
        self.credits_used.load(Ordering::Relaxed)
    }

    pub fn has_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    async fn get_cmc_json_with_retry(&self, url: &str, label: &str) -> Result<Value, String> {
        let mut last_err = String::new();
        for attempt in 0..2u8 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(800)).await;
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
                    last_err = format!("{label} request failed: {}", e.without_url());
                    continue;
                }
            };

            let status = resp.status();
            let code = status.as_u16();
            // 5xx is transient; 429 is a per-minute quota, so an immediate retry only burns quota.
            if code >= 500 && attempt == 0 {
                last_err = format!("{label} transient error (HTTP {code})");
                continue;
            }

            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("{label} JSON parse failed: {}", e.without_url()))?;

            if let Some(c) = body.pointer("/status/credit_count").and_then(Value::as_u64) {
                self.credits_used.fetch_add(c, Ordering::Relaxed);
            }

            if !status.is_success() {
                let msg = body
                    .pointer("/status/error_message")
                    .and_then(Value::as_str)
                    .unwrap_or("API error");
                if code == 429 {
                    return Err(format!("{label} per-minute rate limit exceeded (HTTP 429): {msg}"));
                }
                return Err(format!("{label} error ({code}): {msg}"));
            }
            return Ok(body);
        }
        Err(last_err)
    }

    pub async fn fetch_key_info(&self) -> Result<(CmcKeyInfo, u128), String> {
        if !self.has_key() {
            return Err("CMC API key is not configured.".into());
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
            credit_reset_utc: body
                .pointer("/data/plan/credit_limit_monthly_reset_timestamp")
                .and_then(Value::as_str)
                .map(str::to_string),
        };
        Ok((info, elapsed_ms))
    }

    /// Whole-market metrics (1 credit). Returns the snapshot and the credits CMC charged.
    pub async fn fetch_global_metrics(&self) -> Result<(GlobalMarketSnapshot, u64), String> {
        if !self.has_key() {
            return Err("CMC API key is not configured.".into());
        }
        let before = self.credits_used();
        let url = format!("{CMC_BASE_URL}/v1/global-metrics/quotes/latest?convert=USD");
        let body = self.get_cmc_json_with_retry(&url, "Global metrics").await?;
        let snap = parse_global_metrics(&body)
            .ok_or_else(|| "Global metrics: response had no USD quote".to_string())?;
        Ok((snap, self.credits_used().saturating_sub(before)))
    }

    pub async fn fetch_latest_ticks(&self, limit: usize) -> Result<(Vec<MarketTick>, u128), String> {
        let (ticks, diag) = self.fetch_latest_ticks_with_diagnostics(limit).await?;
        Ok((ticks, diag.elapsed_ms))
    }

    pub async fn fetch_latest_ticks_with_diagnostics(
        &self,
        limit: usize,
    ) -> Result<(Vec<MarketTick>, LiveFetchDiagnostics), String> {
        self.fetch_latest_ticks_with_extras(limit, &[]).await
    }

    /// Top-`limit` listings plus the user's extra watchlist symbols (one
    /// `/v1/cryptocurrency/quotes/latest` call, 1 credit per 100 symbols, unknown symbols skipped)
    /// plus the tracked DEX pools. Extra symbols already in the listings are not duplicated.
    pub async fn fetch_latest_ticks_with_extras(
        &self,
        limit: usize,
        extra_symbols: &[String],
    ) -> Result<(Vec<MarketTick>, LiveFetchDiagnostics), String> {
        if !self.has_key() {
            return Err("CMC API key is empty.".into());
        }

        let start = Instant::now();
        let now = Utc::now().to_rfc3339();
        let spot_url = format!(
            "{CMC_BASE_URL}/v1/cryptocurrency/listings/latest?limit={limit}&convert=USD"
        );

        let extras_url = extra_quotes_url(extra_symbols);
        let extras_fut = async {
            match &extras_url {
                Some(url) => Some(self.get_cmc_json_with_retry(url, "CMC Watchlist").await),
                None => None,
            }
        };
        let (spot_res, eth_dex_res, sol_dex_res, extras_res) = tokio::join!(
            self.get_cmc_json_with_retry(&spot_url, "CMC Spot"),
            self.fetch_dex_pools("uniswap-v3", "ethereum"),
            self.fetch_dex_pools("raydium", "solana"),
            extras_fut,
        );

        let body = spot_res?;
        let mut ticks = Vec::new();
        let mut partial_warnings = Vec::new();

        if let Some(arr) = body.get("data").and_then(Value::as_array) {
            ticks.extend(arr.iter().filter_map(|item| spot_tick_from_cmc_item(item, &now)));
        }
        match extras_res {
            Some(Ok(extra_body)) => {
                let extra_ticks: Vec<MarketTick> = quotes_latest_items(&extra_body)
                    .into_iter()
                    .filter_map(|item| spot_tick_from_cmc_item(item, &now))
                    .collect();
                let missing = missing_watch_symbols(extra_symbols, &extra_ticks);
                if !missing.is_empty() {
                    partial_warnings.push(format!(
                        "Watchlist: no CMC quote for {}",
                        missing.join(", ")
                    ));
                }
                merge_extra_ticks(&mut ticks, extra_ticks);
            }
            Some(Err(err)) => partial_warnings.push(format!("Watchlist: {err}")),
            None => {}
        }

        for (label, dex_res) in [("Ethereum DEX", eth_dex_res), ("Solana DEX", sol_dex_res)] {
            match dex_res {
                Ok(mut pools) => {
                    // Highest-volume pools first so the tracked pool set stays stable across polls
                    pools.sort_by(|a, b| b.volume_24h_usd.total_cmp(&a.volume_24h_usd));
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
                credits_used: self.credits_used(),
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

    /// Pools of one base asset on one DEX. CMC requires `dex_slug` (or `dex_id`) here: without
    /// it the endpoint answers 400 "Please provide either a dex id or dex slug." (observed
    /// 2026-12-05 — the earlier query without it never returned a pool).
    async fn fetch_targeted_asset_dex_pools(
        &self,
        dex_slug: &str,
        network_slug: &str,
        base_symbol: &str,
    ) -> Result<Vec<DexPoolEntry>, String> {
        let url = targeted_dex_url(dex_slug, network_slug, base_symbol);
        let body = self
            .get_cmc_json_with_retry(&url, &format!("DEX {base_symbol}/{network_slug}"))
            .await?;
        Ok(parse_cmc_dex_pool_items(&body, Some(dex_slug), Some(network_slug)))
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
            return Err("CMC API key is empty.".into());
        }
        let start = Instant::now();
        let now = Utc::now().to_rfc3339();

        // USDT is requested only as the USDT->USD conversion reference (same credit cost).
        let symbols_param = "PAXG,XAUT,ONDO,USDY,ETH,BTC,SOL,USDC,USDT";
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
            // USDY on solana/raydium returned no pools (2026-12-05) while costing a credit.
            self.fetch_targeted_asset_dex_pools("uniswap-v3", "ethereum", "PAXG"),
            self.fetch_targeted_asset_dex_pools("uniswap-v3", "ethereum", "ONDO"),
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
        // Every DEX failure is reported: silently dropping the targeted ones hid that they
        // had never worked.
        for (label, res) in [
            ("Uniswap-Eth", eth_uni_res),
            ("Uniswap-Arb", arb_uni_res),
            ("Raydium-Sol", sol_ray_res),
            ("DEX-PAXG", rwa_paxg_dex_res),
            ("DEX-ONDO", rwa_ondo_dex_res),
        ] {
            match res {
                Ok(mut pools) => all_pools.append(&mut pools),
                Err(e) => partial_warnings.push(format!("{label}: {e}")),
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

        let (usdt_usd, usdt_src) = resolve_usdt_usd_rate(spot_map.get("USDT"), &direct_cex);
        if usdt_src == UsdtRateSource::AssumedPar {
            partial_warnings.push(
                "USDT/USD reference unavailable; assumed 1.00 (USDT peg deviation may enter spread)"
                    .into(),
            );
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
                .map(|c| direct_quote_in_usd(c, usdt_usd))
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
                        aggregate: false,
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
            Err("Failed to build CMC live liquidity snapshots.".into())
        } else {
            Ok((
                snapshots,
                LiveFetchDiagnostics {
                    elapsed_ms,
                    partial_warnings,
                    credits_used: self.credits_used(),
                },
            ))
        }
    }
}

/// Parses `/v1/global-metrics/quotes/latest`; `None` without a positive total market cap.
pub fn parse_global_metrics(body: &Value) -> Option<GlobalMarketSnapshot> {
    let data = body.get("data")?;
    let usd = data.pointer("/quote/USD")?;
    let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let total = num(usd, "total_market_cap");
    (total.is_finite() && total > 0.0).then(|| GlobalMarketSnapshot {
        total_market_cap_usd: total,
        total_volume_24h_usd: num(usd, "total_volume_24h"),
        market_cap_change_24h_pct: num(usd, "total_market_cap_yesterday_percentage_change"),
        btc_dominance_pct: num(data, "btc_dominance"),
        eth_dominance_pct: num(data, "eth_dominance"),
        stablecoin_market_cap_usd: num(usd, "stablecoin_market_cap"),
        last_updated: usd
            .get("last_updated")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Most extra watchlist symbols accepted (one quotes call covers 100 per credit; the tracker
/// cap of 64 is the real limit).
pub const MAX_EXTRA_WATCH_SYMBOLS: usize = 20;

/// Parses the user's comma/space separated watchlist ("paxg, xaut ONDO") into upper-case CMC
/// symbols: ASCII letters/digits only, 1-12 characters, de-duplicated, at most
/// `MAX_EXTRA_WATCH_SYMBOLS`.
pub fn normalize_watch_symbols(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tok in raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let sym: String = tok
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if sym.is_empty() || sym.len() > 12 || out.contains(&sym) {
            continue;
        }
        out.push(sym);
        if out.len() >= MAX_EXTRA_WATCH_SYMBOLS {
            break;
        }
    }
    out
}

/// `quotes/latest` URL for the extra symbols (`None` when there are none). `skip_invalid`
/// keeps one unknown ticker from failing the whole request.
fn extra_quotes_url(symbols: &[String]) -> Option<String> {
    (!symbols.is_empty()).then(|| {
        format!(
            "{CMC_BASE_URL}/v1/cryptocurrency/quotes/latest?symbol={}&convert=USD&skip_invalid=true",
            symbols.join(",")
        )
    })
}

/// Coin objects of a `quotes/latest` response. v1 keys `data` by symbol with one object each;
/// some symbols (and v2) map to an array of coins sharing the ticker, in which case the first
/// (CMC lists the highest-ranked first) is used.
fn quotes_latest_items(body: &Value) -> Vec<&Value> {
    let Some(map) = body.get("data").and_then(Value::as_object) else {
        return Vec::new();
    };
    map.values()
        .filter_map(|v| match v {
            Value::Array(a) => a.first(),
            Value::Object(_) => Some(v),
            _ => None,
        })
        .collect()
}

/// One CMC spot coin (`listings/latest` or `quotes/latest` item) as a tick; `None` without a
/// positive price and 24h volume.
fn spot_tick_from_cmc_item(item: &Value, now: &str) -> Option<MarketTick> {
    let symbol = item.get("symbol").and_then(Value::as_str).unwrap_or("UNKNOWN").to_string();
    let name = item.get("name").and_then(Value::as_str).unwrap_or(&symbol).to_string();
    let usd = item.pointer("/quote/USD");
    let num = |k: &str| usd.and_then(|q| q.get(k)).and_then(Value::as_f64).unwrap_or(0.0);
    let price = num("price");
    let vol = num("volume_24h");
    if !(price.is_finite() && price > 0.0 && vol.is_finite() && vol > 0.0) {
        return None;
    }
    Some(MarketTick {
        symbol,
        name,
        source: "CMC Spot".into(),
        price_usd: price,
        volume_24h_usd: vol,
        percent_change_1h: num("percent_change_1h"),
        percent_change_24h: num("percent_change_24h"),
        timestamp_utc: now.to_string(),
        upstream_updated_at: usd
            .and_then(|q| q.get("last_updated"))
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Requested symbols with no returned coin. CMC symbols are not always upper case (Tether Gold
/// is `XAUt`), so the comparison ignores case.
fn missing_watch_symbols<'a>(requested: &'a [String], got: &[MarketTick]) -> Vec<&'a str> {
    requested
        .iter()
        .map(String::as_str)
        .filter(|r| !got.iter().any(|t| t.symbol.eq_ignore_ascii_case(r)))
        .collect()
}

/// Appends watchlist ticks whose symbol is not already present as a CMC spot tick.
fn merge_extra_ticks(ticks: &mut Vec<MarketTick>, extras: Vec<MarketTick>) {
    for t in extras {
        let dup = ticks
            .iter()
            .any(|x| x.source == "CMC Spot" && x.symbol.eq_ignore_ascii_case(&t.symbol));
        if !dup {
            ticks.push(t);
        }
    }
}

fn targeted_dex_url(dex_slug: &str, network_slug: &str, base_symbol: &str) -> String {
    format!(
        "{CMC_BASE_URL}/v4/dex/spot-pairs/latest?dex_slug={dex_slug}&network_slug={network_slug}&base_asset_symbol={base_symbol}&limit=10"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuoteCcy {
    Usd,
    Usdt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsdtRateSource {
    CmcReference,
    DirectVenues,
    AssumedPar,
}

/// Converts a direct CEX quote into a USD `MarketQuote` (USDT books scaled by `usdt_usd`).
fn direct_quote_in_usd(c: &DirectCexQuote, usdt_usd: f64) -> MarketQuote {
    let fx = match c.quote_ccy {
        QuoteCcy::Usd => 1.0,
        QuoteCcy::Usdt => usdt_usd,
    };
    MarketQuote {
        exchange: c.exchange.clone(),
        chain: "CEX".into(),
        pair: c.pair.clone(),
        market_type: MarketType::Cex,
        price_usd: c.price_quote * fx,
        volume_24h_usd: c.volume_24h_quote * fx,
        aggregate: false,
    }
}

/// USDT->USD rate used to convert USDT-quoted CEX books (Binance/Bybit/OKX) into true USD,
/// so a USDT premium/discount is not mistaken for cross-venue price dispersion.
/// Prefers the CMC USDT reference, then the median of direct USD venues (Kraken/Bitfinex).
fn resolve_usdt_usd_rate(
    cmc_usdt: Option<&SpotReference>,
    direct_cex: &[DirectCexQuote],
) -> (f64, UsdtRateSource) {
    let plausible = |r: f64| r.is_finite() && (0.90..=1.10).contains(&r);
    if let Some(sp) = cmc_usdt {
        if plausible(sp.price) {
            return (sp.price, UsdtRateSource::CmcReference);
        }
    }
    let mut direct: Vec<f64> = direct_cex
        .iter()
        .filter(|c| c.canonical_symbol == "USDT" && c.quote_ccy == QuoteCcy::Usd)
        .map(|c| c.price_quote)
        .filter(|&r| plausible(r))
        .collect();
    if direct.is_empty() {
        return (1.0, UsdtRateSource::AssumedPar);
    }
    direct.sort_by(|a, b| a.total_cmp(b));
    let n = direct.len();
    let med = if n % 2 == 1 {
        direct[n / 2]
    } else {
        0.5 * (direct[n / 2 - 1] + direct[n / 2])
    };
    (med, UsdtRateSource::DirectVenues)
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
            if rel > MAX_CEX_REFERENCE_DRIFT {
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
            // Thin pools get the tighter band: they are the ones most likely to be stale,
            // inverted (base/quote swapped) or manipulated.
            let max_drift = if dq.volume_24h_usd >= 250_000.0 {
                MAX_DEX_REFERENCE_DRIFT_DEEP
            } else {
                MAX_DEX_REFERENCE_DRIFT_THIN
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
                aggregate: true,
            });
        } else if residual_cex > 25_000.0 && residual_cex > effective_cex_total * 0.05 {
            quotes.push(MarketQuote {
                exchange: "Other Global CEXs".into(),
                chain: "CEX".into(),
                pair: format!("{}/USD (CEX Residual)", sp.symbol),
                market_type: MarketType::Cex,
                price_usd: sp.price,
                volume_24h_usd: residual_cex,
                aggregate: true,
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
                aggregate: true,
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
                aggregate: true,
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
            .map_err(|e| format!("connection failed ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let arr: Vec<Value> = resp.json().await.map_err(|e| format!("parse failed ({e})"))?;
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
                    quote_ccy: QuoteCcy::Usdt,
                    price_quote: price,
                    volume_24h_quote: quote_vol,
                });
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "timeout".to_string())?
}

async fn fetch_bybit_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://api.bybit.com/v5/market/tickers?category=spot";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("connection failed ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let body: Value = resp.json().await.map_err(|e| format!("parse failed ({e})"))?;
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
                        quote_ccy: QuoteCcy::Usdt,
                        price_quote: price,
                        volume_24h_quote: turnover,
                    });
                }
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "timeout".to_string())?
}

async fn fetch_okx_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://www.okx.com/api/v5/market/tickers?instType=SPOT";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("connection failed ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let body: Value = resp.json().await.map_err(|e| format!("parse failed ({e})"))?;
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
                        quote_ccy: QuoteCcy::Usdt,
                        price_quote: price,
                        volume_24h_quote: vol_usd,
                    });
                }
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "timeout".to_string())?
}

async fn fetch_kraken_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://api.kraken.com/0/public/Ticker?pair=PAXGUSD,XBTUSD,ETHUSD,SOLUSD,ONDOUSD,USDCUSD,USDTUSD";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("connection failed ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let body: Value = resp.json().await.map_err(|e| format!("parse failed ({e})"))?;
        let mut out = Vec::new();
        if let Some(obj) = body.get("result").and_then(Value::as_object) {
            for (k, item) in obj {
                let ku = k.to_uppercase();
                let (canon, pair) = if ku.starts_with("USDT") {
                    ("USDT", "USDT/USD")
                } else if ku.contains("PAXG") {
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
                        quote_ccy: QuoteCcy::Usd,
                        price_quote: price,
                        volume_24h_quote: vol_usd,
                    });
                }
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "timeout".to_string())?
}

async fn fetch_bitfinex_spot_quotes(http: &Client) -> Result<Vec<DirectCexQuote>, String> {
    let url = "https://api-pub.bitfinex.com/v2/tickers?symbols=tPAXG:USD,tXAUT:USD,tBTCUSD,tETHUSD,tSOLUSD,tUSTUSD";
    let fut = async {
        let resp = http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("connection failed ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let rows: Vec<Value> = resp.json().await.map_err(|e| format!("parse failed ({e})"))?;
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
                "tUSTUSD" => ("USDT", "USDT/USD"),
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
                    quote_ccy: QuoteCcy::Usd,
                    price_quote: last_price,
                    volume_24h_quote: vol_usd,
                });
            }
        }
        Ok(out)
    };
    timeout(DIRECT_VENUE_TIMEOUT, fut)
        .await
        .map_err(|_| "timeout".to_string())?
}

fn extract_char_tail(s: &str, tail_chars: usize) -> String {
    if tail_chars == 0 {
        return String::new();
    }
    let mut rev = s.char_indices().rev();
    let Some((start_byte, _)) = rev.nth(tail_chars - 1) else {
        return s.to_string();
    };
    if rev.next().is_some() && start_byte > 0 {
        let prev_count_gt_one = s[..start_byte].chars().nth(1).is_some();
        if prev_count_gt_one {
            return s[start_byte..].to_string();
        }
    }
    s.to_string()
}

/// CMC v4 DEX `percent_change_price_*` fields are fractions (verified against the
/// spot listing on 2026-12-05: WETH/USDT pool -0.1023 while CMC ETH reported -10.12%),
/// so they are always scaled to percent — a size-based guess would misread moves > 100%.
fn normalize_dex_pct(raw: f64) -> f64 {
    if raw.is_finite() {
        raw * 100.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(canon: &str, ex: &str, ccy: QuoteCcy, price: f64) -> DirectCexQuote {
        DirectCexQuote {
            canonical_symbol: canon.into(),
            exchange: ex.into(),
            pair: format!("{canon}/X"),
            quote_ccy: ccy,
            price_quote: price,
            volume_24h_quote: 1e6,
        }
    }

    fn spot(symbol: &str, price: f64) -> SpotReference {
        SpotReference {
            symbol: symbol.into(),
            name: symbol.into(),
            price,
            cex_vol: 0.0,
            dex_vol: 0.0,
            total_vol: 1e9,
            platform: "x".into(),
        }
    }

    #[test]
    fn test_usdt_rate_prefers_cmc_then_direct_usd_venues_then_par() {
        let venues = vec![
            direct("USDT", "Kraken", QuoteCcy::Usd, 0.9990),
            direct("USDT", "Bitfinex", QuoteCcy::Usd, 0.9994),
            direct("USDT", "Weird", QuoteCcy::Usd, 1.7),
            direct("BTC", "Binance", QuoteCcy::Usdt, 96_000.0),
        ];
        let cmc = spot("USDT", 0.9987);
        assert_eq!(
            resolve_usdt_usd_rate(Some(&cmc), &venues),
            (0.9987, UsdtRateSource::CmcReference)
        );
        let (r, src) = resolve_usdt_usd_rate(None, &venues);
        assert_eq!(src, UsdtRateSource::DirectVenues);
        assert!((r - 0.9992).abs() < 1e-12, "median of plausible USD venues: {r}");
        assert_eq!(resolve_usdt_usd_rate(None, &[]), (1.0, UsdtRateSource::AssumedPar));
    }

    #[test]
    fn test_usdt_books_are_converted_to_usd_before_spread_math() {
        // USDT at a 30 bps discount: a USDT book at 2650 is really $2642.05 — without
        // conversion it would show as a fake ~30 bps premium over a USD venue at 2642.05.
        let binance = direct("PAXG", "Binance", QuoteCcy::Usdt, 2650.0);
        let kraken = direct("PAXG", "Kraken", QuoteCcy::Usd, 2642.05);
        let b = direct_quote_in_usd(&binance, 0.997);
        let k = direct_quote_in_usd(&kraken, 0.997);
        assert!((b.price_usd - 2642.05).abs() < 1e-9, "{}", b.price_usd);
        assert!((b.volume_24h_usd - 997_000.0).abs() < 1e-6);
        assert_eq!(k.price_usd, 2642.05, "USD books are untouched");
        assert!(!b.aggregate);
    }

    #[test]
    fn test_parse_global_metrics_live_shape() {
        // Shape and values of a live response on 2026-12-05 (trimmed).
        let body = serde_json::json!({
            "status": {"error_code": 0, "credit_count": 1},
            "data": {
                "btc_dominance": 54.2054465589,
                "eth_dominance": 10.046865179751,
                "active_cryptocurrencies": 7772,
                "quote": {"USD": {
                    "total_market_cap": 1591057631003.5012,
                    "total_volume_24h": 223693591829.16,
                    "total_market_cap_yesterday_percentage_change": -14.50633748,
                    "stablecoin_market_cap": 264205900751.61224,
                    "last_updated": "2026-12-05T14:08:59.999Z"
                }}
            }
        });
        let g = parse_global_metrics(&body).unwrap();
        assert_eq!(g.total_market_cap_usd, 1591057631003.5012);
        assert_eq!(g.market_cap_change_24h_pct, -14.50633748);
        assert_eq!(g.btc_dominance_pct, 54.2054465589);
        assert_eq!(g.stablecoin_market_cap_usd, 264205900751.61224);
        assert_eq!(g.last_updated.as_deref(), Some("2026-12-05T14:08:59.999Z"));
        assert!(parse_global_metrics(&serde_json::json!({"status": {"error_code": 1006}})).is_none());
    }

    #[test]
    fn test_normalize_watch_symbols() {
        assert_eq!(
            normalize_watch_symbols(" paxg, XAUT;ondo  btc,paxg ,, $wif, TOOLONGSYMBOL123 "),
            vec!["PAXG", "XAUT", "ONDO", "BTC", "WIF"]
        );
        let many: String = (0..40).map(|i| format!("S{i},")).collect();
        assert_eq!(normalize_watch_symbols(&many).len(), MAX_EXTRA_WATCH_SYMBOLS);
        assert!(normalize_watch_symbols("").is_empty());
        assert_eq!(extra_quotes_url(&[]), None);
        let url = extra_quotes_url(&["PAXG".into(), "ONDO".into()]).unwrap();
        assert!(url.ends_with("quotes/latest?symbol=PAXG,ONDO&convert=USD&skip_invalid=true"), "{url}");
    }

    #[test]
    fn test_quotes_latest_items_handles_object_and_array_forms() {
        let body = serde_json::json!({
            "status": {"error_code": 0, "credit_count": 1},
            "data": {
                "PAXG": {"symbol": "PAXG", "name": "PAX Gold",
                         "quote": {"USD": {"price": 3743.85, "volume_24h": 3.49e8,
                                           "percent_change_1h": -0.11, "percent_change_24h": 2.68,
                                           "last_updated": "2026-12-05T13:31:05.000Z"}}},
                "ONDO": [{"symbol": "ONDO", "name": "Ondo",
                          "quote": {"USD": {"price": 0.9, "volume_24h": 2.3e8}}},
                         {"symbol": "ONDO", "name": "Other Ondo",
                          "quote": {"USD": {"price": 0.001, "volume_24h": 10.0}}}],
                "DEAD": {"symbol": "DEAD", "name": "No volume",
                         "quote": {"USD": {"price": 1.0, "volume_24h": 0.0}}}
            }
        });
        let ticks: Vec<MarketTick> = quotes_latest_items(&body)
            .into_iter()
            .filter_map(|i| spot_tick_from_cmc_item(i, "2026-12-05T13:31:10Z"))
            .collect();
        let mut syms: Vec<&str> = ticks.iter().map(|t| t.symbol.as_str()).collect();
        syms.sort();
        assert_eq!(syms, vec!["ONDO", "PAXG"]);
        let ondo = ticks.iter().find(|t| t.symbol == "ONDO").unwrap();
        assert_eq!(ondo.name, "Ondo", "first coin of a shared ticker");
        let paxg = ticks.iter().find(|t| t.symbol == "PAXG").unwrap();
        assert_eq!(paxg.percent_change_24h, 2.68, "spot percent fields are already percent");
        assert_eq!(paxg.upstream_updated_at.as_deref(), Some("2026-12-05T13:31:05.000Z"));
    }

    #[test]
    fn test_missing_watch_symbols_ignores_cmc_symbol_case() {
        let body = serde_json::json!({"data": {"XAUT": {"symbol": "XAUt", "name": "Tether Gold",
            "quote": {"USD": {"price": 3740.0, "volume_24h": 3.8e8}}}}});
        let got: Vec<MarketTick> = quotes_latest_items(&body)
            .into_iter()
            .filter_map(|i| spot_tick_from_cmc_item(i, "t"))
            .collect();
        let req = vec!["XAUT".to_string(), "NOTACOINZZ".to_string()];
        assert_eq!(missing_watch_symbols(&req, &got), vec!["NOTACOINZZ"]);
    }

    #[test]
    fn test_merge_extra_ticks_skips_symbols_already_listed() {
        let mk = |sym: &str, src: &str| MarketTick {
            symbol: sym.into(),
            name: sym.into(),
            source: src.into(),
            price_usd: 1.0,
            volume_24h_usd: 1.0,
            percent_change_1h: 0.0,
            percent_change_24h: 0.0,
            timestamp_utc: String::new(),
            upstream_updated_at: None,
        };
        let mut ticks = vec![mk("BTC", "CMC Spot"), mk("PAXG/USDC [ab12]", "DEX uniswap-v3 · ethereum")];
        merge_extra_ticks(&mut ticks, vec![mk("btc", "CMC Spot"), mk("PAXG", "CMC Spot")]);
        let syms: Vec<&str> = ticks.iter().map(|t| t.symbol.as_str()).collect();
        assert_eq!(syms, vec!["BTC", "PAXG/USDC [ab12]", "PAXG"]);
    }

    #[test]
    fn test_targeted_dex_query_names_the_dex() {
        let url = targeted_dex_url("uniswap-v3", "ethereum", "PAXG");
        assert!(url.contains("dex_slug=uniswap-v3"), "{url}");
        assert!(url.contains("network_slug=ethereum") && url.contains("base_asset_symbol=PAXG"));
    }

    #[test]
    fn test_dex_percent_fields_are_fractions() {
        // CMC v4 DEX reported -0.1023 while the spot listing said ETH -10.12% (2026-12-05).
        assert!((normalize_dex_pct(-0.1023) - (-10.23)).abs() < 1e-9);
        assert!((normalize_dex_pct(0.0026) - 0.26).abs() < 1e-9);
        // A +150% move (1.5) must not be left as "1.5%".
        assert!((normalize_dex_pct(1.5) - 150.0).abs() < 1e-9);
        assert_eq!(normalize_dex_pct(f64::NAN), 0.0);
    }

    #[test]
    fn test_reconcile_rejects_far_off_venue_quotes() {
        let sp = SpotReference {
            cex_vol: 1e9,
            dex_vol: 1e8,
            ..spot("PAXG", 2650.0)
        };
        let cex = vec![MarketQuote {
            exchange: "BadBook".into(),
            chain: "CEX".into(),
            pair: "PAXG/USD".into(),
            market_type: MarketType::Cex,
            price_usd: 2650.0 * 1.2,
            volume_24h_usd: 5e6,
            aggregate: false,
        }];
        let dex = vec![MarketQuote {
            exchange: "deep-pool".into(),
            chain: "ethereum".into(),
            pair: "PAXG/USDC".into(),
            market_type: MarketType::Dex,
            price_usd: 2650.0 * 1.2,
            volume_24h_usd: 5e6,
            aggregate: false,
        }];
        let out = reconcile_asset_venue_quotes(Some(&sp), &cex, &dex);
        assert!(out.iter().all(|q| q.exchange != "BadBook" && q.exchange != "deep-pool"));
        assert!(out.iter().all(|q| q.aggregate), "only residual buckets remain");
    }

    #[test]
    fn test_extract_char_tail_handles_multibyte_utf8_safely() {
        assert_eq!(extract_char_tail("0x9988aabb12cd", 4), "12cd");
        assert_eq!(extract_char_tail("pool_Δσ±≥≤≈", 4), "±≥≤≈");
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
                aggregate: false,
            },
            MarketQuote {
                exchange: "Bybit".into(),
                chain: "CEX".into(),
                pair: "ETH/USDT".into(),
                market_type: MarketType::Cex,
                price_usd: 3399.4,
                volume_24h_usd: 3_000_000_000.0,
                aggregate: false,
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
                aggregate: false,
            },
            MarketQuote {
                exchange: "uniswap-v3 (22bb)".into(),
                chain: "arbitrum".into(),
                pair: "WETH/USDC".into(),
                market_type: MarketType::Dex,
                price_usd: 3403.0,
                volume_24h_usd: 250_000_000.0,
                aggregate: false,
            },
            MarketQuote {
                exchange: "uniswap-v3 (33cc)".into(),
                chain: "ethereum".into(),
                pair: "WETH/USDT".into(),
                market_type: MarketType::Dex,
                price_usd: 3398.8,
                volume_24h_usd: 200_000_000.0,
                aggregate: false,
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
