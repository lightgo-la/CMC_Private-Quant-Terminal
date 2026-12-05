use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const MAX_LIQUIDITY_HISTORY: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarketType {
    Cex,
    Dex,
    RwaPrimary,
}

impl MarketType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cex => "CEX",
            Self::Dex => "DEX",
            Self::RwaPrimary => "RWA Direct",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketQuote {
    pub exchange: String,
    pub chain: String,
    pub pair: String,
    pub market_type: MarketType,
    pub price_usd: f64,
    pub volume_24h_usd: f64,
    /// Synthetic residual bucket (e.g. "Other Global CEXs") built from CMC totals rather than an
    /// identifiable venue. Counted in total volume but excluded from HHI, spread and box-plot stats,
    /// because one bucket standing for many venues would fake concentration, and its price is the
    /// CMC reference rather than an observed venue price.
    #[serde(default)]
    pub aggregate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConcentrationGrade {
    Competitive,
    Moderate,
    HighlyConcentrated,
}

impl ConcentrationGrade {
    pub fn label(self) -> &'static str {
        match self {
            Self::Competitive => "Competitive (< 1,500)",
            Self::Moderate => "Moderate (1,500~2,500)",
            Self::HighlyConcentrated => "Concentrated (> 2,500)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

impl RiskLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low (Stable)",
            Self::Medium => "Medium (Watch)",
            Self::High => "High (Warning)",
            Self::Critical => "Critical (Severe)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PercentileSummary {
    pub min: f64,
    pub p5: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub p95: f64,
    pub max: f64,
    pub iqr: f64,
    pub whisker_low: f64,
    pub whisker_high: f64,
    pub outliers: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HhiMetrics {
    pub hhi_unit: f64,
    pub hhi_10000: f64,
    pub effective_markets: f64,
    pub top1_share_pct: f64,
    pub top3_share_pct: f64,
    pub grade: ConcentrationGrade,
    /// Share (%) of total 24h volume attributed to identified venues. HHI is computed over those
    /// venues only (residual volume treated as fragmented), so it is a lower bound whose
    /// reliability falls with coverage.
    #[serde(default = "full_coverage")]
    pub coverage_pct: f64,
}

fn full_coverage() -> f64 {
    100.0
}

/// Below this identified-volume coverage the HHI lower bound is not trusted for alerts/risk.
pub const MIN_HHI_COVERAGE_PCT: f64 = 50.0;

impl HhiMetrics {
    pub fn is_reliable(&self) -> bool {
        self.coverage_pct >= MIN_HHI_COVERAGE_PCT
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpreadMetrics {
    pub min_price: f64,
    pub max_price: f64,
    pub median_price: f64,
    pub vwap: f64,
    pub max_min_spread_pct: f64,
    pub median_spread_pct: f64,
    pub spread_bps: f64,
    pub iqr_spread_pct: f64,
    /// Max-min spread after removing Tukey (1.5·IQR) price outliers, in bps. One stale or
    /// exotic-quote pool cannot dominate it; outlier venues are reported separately.
    #[serde(default)]
    pub robust_spread_bps: f64,
    #[serde(default)]
    pub min_venue: String,
    #[serde(default)]
    pub max_venue: String,
    #[serde(default)]
    pub cex_vwap: Option<f64>,
    #[serde(default)]
    pub dex_vwap: Option<f64>,
    /// On-chain DEX premium (+) or discount (-) versus CEX VWAP in basis points.
    #[serde(default)]
    pub dex_vs_cex_bps: Option<f64>,
    #[serde(default)]
    pub peg_target_usd: Option<f64>,
    #[serde(default)]
    pub peg_dev_bps: Option<f64>,
    /// Max-min spread across identified centralized exchange books only (USD-converted), in bps;
    /// `None` with fewer than two CEX venues. This is the execution-relevant cross-exchange
    /// spread: DEX pools (often wrapped tokens such as WBTC paired with other wrappers) are
    /// reported through `dex_vs_cex_bps` instead of widening it.
    #[serde(default)]
    pub cex_spread_bps: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LiquidityHistoryPoint {
    pub spread_bps: f64,
    pub robust_spread_bps: f64,
    pub hhi_10000: f64,
    pub risk_score: f64,
    pub vwap: f64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LiquidityDelta {
    pub has_prior: bool,
    pub d_spread_bps: f64,
    pub d_robust_spread_bps: f64,
    pub d_hhi_10000: f64,
    pub d_risk_score: f64,
    pub d_vwap_bps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketShareRow {
    pub exchange: String,
    pub chain: String,
    pub pair: String,
    pub market_type: MarketType,
    pub price_usd: f64,
    pub volume_24h_usd: f64,
    pub share_pct: f64,
    pub hhi_contrib_10000: f64,
    pub vwap_dev_bps: f64,
    #[serde(default)]
    pub aggregate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetLiquidityReport {
    pub symbol: String,
    pub name: String,
    pub category: String,
    pub total_volume_24h: f64,
    pub market_count: usize,
    pub hhi: HhiMetrics,
    pub spread: SpreadMetrics,
    pub price_percentiles: PercentileSummary,
    pub deviation_bps_percentiles: PercentileSummary,
    pub risk_score: f64,
    pub risk_level: RiskLevel,
    pub market_rows: Vec<MarketShareRow>,
    #[serde(default)]
    pub delta: LiquidityDelta,
    #[serde(default)]
    pub history: VecDeque<LiquidityHistoryPoint>,
}

impl AssetLiquidityReport {
    pub fn snapshot_point(&self) -> LiquidityHistoryPoint {
        LiquidityHistoryPoint {
            spread_bps: self.spread.spread_bps,
            robust_spread_bps: self.spread.robust_spread_bps,
            hhi_10000: self.hhi.hhi_10000,
            risk_score: self.risk_score,
            vwap: self.spread.vwap,
        }
    }

    /// Carries forward rolling liquidity history and computes directional changes vs `prev`.
    pub fn record_delta_from(&mut self, prev: Option<&AssetLiquidityReport>) {
        if let Some(p) = prev {
            let mut hist = p.history.clone();
            if hist.is_empty() && p.spread.vwap > 0.0 {
                hist.push_back(p.snapshot_point());
            }
            self.delta = LiquidityDelta {
                has_prior: p.spread.vwap > 0.0,
                d_spread_bps: self.spread.spread_bps - p.spread.spread_bps,
                d_robust_spread_bps: self.spread.robust_spread_bps - p.spread.robust_spread_bps,
                d_hhi_10000: self.hhi.hhi_10000 - p.hhi.hhi_10000,
                d_risk_score: self.risk_score - p.risk_score,
                d_vwap_bps: if p.spread.vwap > 0.0 {
                    ((self.spread.vwap - p.spread.vwap) / p.spread.vwap) * 10_000.0
                } else {
                    0.0
                },
            };
            hist.push_back(self.snapshot_point());
            while hist.len() > MAX_LIQUIDITY_HISTORY {
                hist.pop_front();
            }
            self.history = hist;
        } else {
            self.delta = LiquidityDelta::default();
            self.history.clear();
            if self.spread.vwap > 0.0 {
                self.history.push_back(self.snapshot_point());
            }
        }
    }
}

/// Linear-interpolated percentile (R-7 definition) on an ascending sorted slice.
pub fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let clamped_p = p.clamp(0.0, 100.0) / 100.0;
    let idx = clamped_p * (sorted.len() - 1) as f64;
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    let frac = idx - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

/// Computes Tukey 1.5*IQR box-plot percentiles, whiskers, and outlier observations.
pub fn compute_percentiles(values: &[f64]) -> PercentileSummary {
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return PercentileSummary {
            min: 0.0,
            p5: 0.0,
            q1: 0.0,
            median: 0.0,
            q3: 0.0,
            p95: 0.0,
            max: 0.0,
            iqr: 0.0,
            whisker_low: 0.0,
            whisker_high: 0.0,
            outliers: Vec::new(),
        };
    }
    sorted.sort_by(|a, b| a.total_cmp(b));

    let min = sorted[0];
    let max = sorted[sorted.len() - 1];
    let p5 = percentile_sorted(&sorted, 5.0);
    let q1 = percentile_sorted(&sorted, 25.0);
    let median = percentile_sorted(&sorted, 50.0);
    let q3 = percentile_sorted(&sorted, 75.0);
    let p95 = percentile_sorted(&sorted, 95.0);
    let iqr = (q3 - q1).max(0.0);

    let lower_fence = q1 - 1.5 * iqr;
    let upper_fence = q3 + 1.5 * iqr;

    let whisker_low = sorted
        .iter()
        .copied()
        .find(|&v| v >= lower_fence)
        .unwrap_or(min)
        .min(q1);
    let whisker_high = sorted
        .iter()
        .rev()
        .copied()
        .find(|&v| v <= upper_fence)
        .unwrap_or(max)
        .max(q3);

    let outliers = sorted
        .iter()
        .copied()
        .filter(|&v| v < lower_fence || v > upper_fence)
        .collect();

    PercentileSummary {
        min,
        p5,
        q1,
        median,
        q3,
        p95,
        max,
        iqr,
        whisker_low,
        whisker_high,
        outliers,
    }
}

pub fn analyze_asset_liquidity(
    symbol: String,
    name: String,
    category: String,
    quotes: &[MarketQuote],
) -> AssetLiquidityReport {
    let valid_quotes: Vec<&MarketQuote> = quotes
        .iter()
        .filter(|q| {
            q.price_usd.is_finite()
                && q.price_usd > 0.0
                && q.volume_24h_usd.is_finite()
                && q.volume_24h_usd > 0.0
        })
        .collect();

    let total_volume: f64 = valid_quotes.iter().map(|q| q.volume_24h_usd).sum();

    if valid_quotes.is_empty() || total_volume <= 0.0 {
        let empty_p = compute_percentiles(&[]);
        return AssetLiquidityReport {
            symbol,
            name,
            category,
            total_volume_24h: 0.0,
            market_count: 0,
            hhi: HhiMetrics {
                hhi_unit: 1.0,
                hhi_10000: 10_000.0,
                effective_markets: 0.0,
                top1_share_pct: 0.0,
                top3_share_pct: 0.0,
                grade: ConcentrationGrade::HighlyConcentrated,
                coverage_pct: 0.0,
            },
            spread: SpreadMetrics::default(),
            price_percentiles: empty_p.clone(),
            deviation_bps_percentiles: empty_p,
            risk_score: 100.0,
            risk_level: RiskLevel::Critical,
            market_rows: Vec::new(),
            delta: LiquidityDelta::default(),
            history: VecDeque::new(),
        };
    }

    // Identified venues carry observed prices and concentration; aggregate residual buckets only
    // contribute to total volume. If no venue is identified, fall back to every quote so the
    // report still shows the CMC reference price (market_count then reports 0 venues).
    let identified: Vec<&MarketQuote> = valid_quotes.iter().copied().filter(|q| !q.aggregate).collect();
    let price_basis: &[&MarketQuote] = if identified.is_empty() {
        &valid_quotes
    } else {
        &identified
    };
    let identified_volume: f64 = identified.iter().map(|q| q.volume_24h_usd).sum::<f64>().max(0.0);
    let coverage_pct = (identified_volume / total_volume * 100.0).clamp(0.0, 100.0);

    let prices: Vec<f64> = price_basis.iter().map(|q| q.price_usd).collect();
    let price_percentiles = compute_percentiles(&prices);

    let basis_volume: f64 = price_basis.iter().map(|q| q.volume_24h_usd).sum();
    let vwap = price_basis
        .iter()
        .map(|q| q.price_usd * q.volume_24h_usd)
        .sum::<f64>()
        / basis_volume;

    let mut rows: Vec<MarketShareRow> = valid_quotes
        .iter()
        .map(|q| {
            let share = q.volume_24h_usd / total_volume;
            let share_pct = share * 100.0;
            let vwap_dev_bps = if vwap > 0.0 {
                ((q.price_usd - vwap) / vwap) * 10_000.0
            } else {
                0.0
            };
            MarketShareRow {
                exchange: q.exchange.clone(),
                chain: q.chain.clone(),
                pair: q.pair.clone(),
                market_type: q.market_type,
                price_usd: q.price_usd,
                volume_24h_usd: q.volume_24h_usd,
                share_pct,
                hhi_contrib_10000: if q.aggregate { 0.0 } else { share_pct * share_pct },
                vwap_dev_bps,
                aggregate: q.aggregate,
            }
        })
        .collect();

    rows.sort_by(|a, b| b.volume_24h_usd.total_cmp(&a.volume_24h_usd));

    let hhi_10000: f64 = rows.iter().map(|r| r.hhi_contrib_10000).sum::<f64>().max(0.0);
    let hhi_unit = hhi_10000 / 10_000.0;
    // Effective number of venues among the identified ones (shares renormalised to the
    // identified volume), so it can never exceed the venues actually observed.
    let identified_hhi_unit: f64 = rows
        .iter()
        .filter(|r| !r.aggregate)
        .map(|r| {
            let s = r.volume_24h_usd / identified_volume.max(1e-12);
            s * s
        })
        .sum();
    let effective_markets = if identified_hhi_unit > 1e-12 {
        1.0 / identified_hhi_unit
    } else {
        0.0
    };
    let mut venue_rows = rows.iter().filter(|r| !r.aggregate);
    let top1_share_pct = venue_rows.next().map(|r| r.share_pct).unwrap_or(0.0);
    let top3_share_pct: f64 = top1_share_pct + venue_rows.take(2).map(|r| r.share_pct).sum::<f64>();
    let market_count = identified.len();

    let grade = if hhi_10000 < 1500.0 {
        ConcentrationGrade::Competitive
    } else if hhi_10000 <= 2500.0 {
        ConcentrationGrade::Moderate
    } else {
        ConcentrationGrade::HighlyConcentrated
    };

    let min_price = price_percentiles.min;
    let max_price = price_percentiles.max;
    let median_price = price_percentiles.median;

    let (min_venue, max_venue) = {
        let mut min_q: Option<&MarketQuote> = None;
        let mut max_q: Option<&MarketQuote> = None;
        for &q in price_basis {
            if min_q.is_none_or(|m| q.price_usd < m.price_usd) {
                min_q = Some(q);
            }
            if max_q.is_none_or(|m| q.price_usd > m.price_usd) {
                max_q = Some(q);
            }
        }
        (
            min_q.map(|q| q.exchange.clone()).unwrap_or_default(),
            max_q.map(|q| q.exchange.clone()).unwrap_or_default(),
        )
    };

    let vwap_of = |mt: MarketType| -> Option<f64> {
        let mut vol_sum = 0.0;
        let mut pv_sum = 0.0;
        for q in &identified {
            if q.market_type == mt {
                vol_sum += q.volume_24h_usd;
                pv_sum += q.price_usd * q.volume_24h_usd;
            }
        }
        (vol_sum > 0.0).then(|| pv_sum / vol_sum)
    };
    let cex_vwap = vwap_of(MarketType::Cex);
    let dex_vwap = vwap_of(MarketType::Dex);
    let dex_vs_cex_bps = match (cex_vwap, dex_vwap) {
        (Some(c), Some(d)) if c > 0.0 => Some(((d - c) / c) * 10_000.0),
        _ => None,
    };

    let sym_upper = symbol.to_uppercase();
    let is_usd_peg = matches!(
        sym_upper.as_str(),
        "USDC" | "USDT" | "DAI" | "FDUSD" | "PYUSD"
    ) || category.contains("Peg");
    let peg_target_usd = is_usd_peg.then_some(1.0);
    let peg_dev_bps = peg_target_usd.and_then(|target| {
        (vwap > 0.0 && target > 0.0).then(|| ((vwap - target) / target) * 10_000.0)
    });

    let max_min_spread_pct = if min_price > 0.0 {
        ((max_price - min_price) / min_price) * 100.0
    } else {
        0.0
    };
    let median_spread_pct = if median_price > 0.0 {
        ((max_price - min_price) / median_price) * 100.0
    } else {
        0.0
    };
    let spread_bps = max_min_spread_pct * 100.0;
    let iqr_spread_pct = if median_price > 0.0 {
        (price_percentiles.iqr / median_price) * 100.0
    } else {
        0.0
    };

    let dev_bps: Vec<f64> = rows
        .iter()
        .filter(|r| !r.aggregate || identified.is_empty())
        .map(|r| r.vwap_dev_bps)
        .collect();
    let deviation_bps_percentiles = compute_percentiles(&dev_bps);

    // A low-coverage HHI is only a loose lower bound: score it neutrally instead of as "safe".
    let hhi_reliable = coverage_pct >= MIN_HHI_COVERAGE_PCT;
    let hhi_risk = ((hhi_10000 - 1000.0) / 5000.0).clamp(0.0, 1.0) * 100.0;
    let robust_spread_bps = if median_price > 0.0 {
        ((price_percentiles.whisker_high - price_percentiles.whisker_low) / median_price * 10_000.0)
            .max(0.0)
    } else {
        0.0
    };
    let cex_spread_bps = cex_only_spread_bps(&rows);
    let spread_risk = (robust_spread_bps / 150.0).clamp(0.0, 1.0) * 100.0;
    let depth_risk = if market_count >= 8 {
        0.0
    } else {
        ((8.0 - market_count as f64) / 7.0).clamp(0.0, 1.0) * 100.0
    };
    // When concentration cannot be measured (low coverage) its weight is redistributed to the
    // measured components instead of being filled with an invented value.
    let risk_score = if hhi_reliable {
        0.50 * hhi_risk + 0.35 * spread_risk + 0.15 * depth_risk
    } else {
        0.70 * spread_risk + 0.30 * depth_risk
    }
    .clamp(0.0, 100.0);

    let risk_level = if risk_score < 25.0 {
        RiskLevel::Low
    } else if risk_score < 50.0 {
        RiskLevel::Medium
    } else if risk_score < 75.0 {
        RiskLevel::High
    } else {
        RiskLevel::Critical
    };

    AssetLiquidityReport {
        symbol,
        name,
        category,
        total_volume_24h: total_volume,
        market_count,
        hhi: HhiMetrics {
            hhi_unit,
            hhi_10000,
            effective_markets,
            top1_share_pct,
            top3_share_pct,
            grade,
            coverage_pct,
        },
        spread: SpreadMetrics {
            min_price,
            max_price,
            median_price,
            vwap,
            max_min_spread_pct,
            median_spread_pct,
            spread_bps,
            iqr_spread_pct,
            robust_spread_bps,
            min_venue,
            max_venue,
            cex_vwap,
            dex_vwap,
            dex_vs_cex_bps,
            peg_target_usd,
            peg_dev_bps,
            cex_spread_bps,
        },
        price_percentiles,
        deviation_bps_percentiles,
        risk_score,
        risk_level,
        market_rows: rows,
        delta: LiquidityDelta::default(),
        history: {
            let mut h = VecDeque::with_capacity(2);
            if vwap > 0.0 {
                h.push_back(LiquidityHistoryPoint {
                    spread_bps,
                    robust_spread_bps,
                    hhi_10000,
                    risk_score,
                    vwap,
                });
            }
            h
        },
    }
}

/// Max-min spread over identified CEX rows relative to their median price, in bps.
fn cex_only_spread_bps(rows: &[MarketShareRow]) -> Option<f64> {
    let mut px: Vec<f64> = rows
        .iter()
        .filter(|r| !r.aggregate && r.market_type == MarketType::Cex)
        .map(|r| r.price_usd)
        .filter(|p| p.is_finite() && *p > 0.0)
        .collect();
    if px.len() < 2 {
        return None;
    }
    px.sort_by(|a, b| a.total_cmp(b));
    let n = px.len();
    let median = if n % 2 == 1 {
        px[n / 2]
    } else {
        (px[n / 2 - 1] + px[n / 2]) / 2.0
    };
    Some((px[n - 1] - px[0]) / median * 10_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cex_spread_ignores_wrapped_token_dex_pools() {
        // Live 2026-12-05 BTC shape: five CEX books within ~50 bps, many WBTC pools 15-250 bps low.
        let cex = [("Binance", 41745.39), ("OKX", 41751.38), ("Bybit", 41750.18), ("Kraken", 41743.80), ("Bitfinex", 41939.0)];
        let mut quotes: Vec<MarketQuote> = cex
            .iter()
            .map(|(ex, p)| MarketQuote {
                exchange: (*ex).into(),
                chain: "CEX".into(),
                pair: "BTC/USD".into(),
                market_type: MarketType::Cex,
                price_usd: *p,
                volume_24h_usd: 1e9,
                aggregate: false,
            })
            .collect();
        for (i, p) in [41668.76, 41448.12, 41479.85, 41393.86, 41077.64, 40678.77, 40857.97, 41140.72, 41449.80, 41386.12]
            .iter()
            .enumerate()
        {
            quotes.push(MarketQuote {
                exchange: format!("uniswap-v3 ({i:04})"),
                chain: "ethereum".into(),
                pair: "WBTC/cbBTC".into(),
                market_type: MarketType::Dex,
                price_usd: *p,
                volume_24h_usd: 1e6,
                aggregate: false,
            });
        }
        let rep = analyze_asset_liquidity("BTC".into(), "Bitcoin".into(), "Benchmark".into(), &quotes);
        let cex_bps = rep.spread.cex_spread_bps.unwrap();
        assert!((cex_bps - (41939.0 - 41743.80) / 41750.18 * 10_000.0).abs() < 1e-6, "{cex_bps}");
        assert!(cex_bps < 50.0);
        assert!(rep.spread.robust_spread_bps > 100.0, "all-venue spread still shows the DEX dispersion");
        assert!(rep.spread.dex_vs_cex_bps.unwrap() < -50.0, "DEX discount reported separately");
        // Fewer than two CEX books: no CEX spread.
        let one = analyze_asset_liquidity("X".into(), "X".into(), "B".into(), &quotes[..1]);
        assert_eq!(one.spread.cex_spread_bps, None);
    }

    #[test]
    fn test_hhi_equal_shares() {
        let quotes: Vec<MarketQuote> = (0..4)
            .map(|i| MarketQuote {
                exchange: format!("Ex{i}"),
                chain: "Ethereum".into(),
                pair: "PAXG/USDT".into(),
                market_type: MarketType::Cex,
                price_usd: 2650.0 + i as f64,
                volume_24h_usd: 1_000_000.0,
                aggregate: false,
            })
            .collect();
        let report = analyze_asset_liquidity(
            "PAXG".into(),
            "PAX Gold".into(),
            "RWA Gold".into(),
            &quotes,
        );
        assert!((report.hhi.hhi_10000 - 2500.0).abs() < 1e-6);
        assert!((report.hhi.hhi_unit - 0.25).abs() < 1e-6);
        assert!((report.hhi.effective_markets - 4.0).abs() < 1e-6);
        assert_eq!(report.hhi.grade, ConcentrationGrade::Moderate);
    }

    #[test]
    fn test_hhi_monopoly() {
        let quotes = vec![MarketQuote {
            exchange: "SoloDEX".into(),
            chain: "Ethereum".into(),
            pair: "OUSG/USDC".into(),
            market_type: MarketType::Dex,
            price_usd: 108.50,
            volume_24h_usd: 5_000_000.0,
            aggregate: false,
        }];
        let report = analyze_asset_liquidity(
            "OUSG".into(),
            "Ondo Short-Term US Gov".into(),
            "RWA Treasury".into(),
            &quotes,
        );
        assert!((report.hhi.hhi_10000 - 10_000.0).abs() < 1e-6);
        assert_eq!(report.hhi.grade, ConcentrationGrade::HighlyConcentrated);
    }

    #[test]
    fn test_empty_or_zero_volume_quotes_marked_critical() {
        let zero_quotes = vec![MarketQuote {
            exchange: "DeadPool".into(),
            chain: "Ethereum".into(),
            pair: "DEAD/USDC".into(),
            market_type: MarketType::Dex,
            price_usd: 1.0,
            volume_24h_usd: 0.0,
            aggregate: false,
        }];
        let report =
            analyze_asset_liquidity("DEAD".into(), "Dead".into(), "RWA".into(), &zero_quotes);
        assert_eq!(report.market_count, 0);
        assert_eq!(report.risk_level, RiskLevel::Critical);
        assert_eq!(report.hhi.grade, ConcentrationGrade::HighlyConcentrated);
    }

    fn venue(ex: &str, price: f64, vol: f64, aggregate: bool) -> MarketQuote {
        MarketQuote {
            exchange: ex.into(),
            chain: "CEX".into(),
            pair: "ETH/USD".into(),
            market_type: MarketType::Cex,
            price_usd: price,
            volume_24h_usd: vol,
            aggregate,
        }
    }

    #[test]
    fn test_residual_buckets_do_not_fake_concentration_or_spread() {
        // Numbers of the reconcile unit test: Binance 6B, Bybit 3B, 3 DEX pools 0.85B,
        // plus residual buckets "Other Global CEXs" 6B and "Other On-Chain DEXs" 0.65B.
        let quotes = vec![
            venue("Binance", 3401.2, 6.0e9, false),
            venue("Bybit", 3399.4, 3.0e9, false),
            venue("uni-a", 3402.5, 0.40e9, false),
            venue("uni-b", 3403.0, 0.25e9, false),
            venue("uni-c", 3398.8, 0.20e9, false),
            venue("Other Global CEXs", 3400.0, 6.0e9, true),
            venue("Other On-Chain DEXs", 3400.0, 0.65e9, true),
        ];
        let rep = analyze_asset_liquidity("ETH".into(), "Ethereum".into(), "Bench".into(), &quotes);
        // Old behaviour scored the residual bucket as a 36% venue: HHI ~3000 "highly concentrated".
        assert!(rep.hhi.hhi_10000 < 2500.0, "hhi={}", rep.hhi.hhi_10000);
        assert_eq!(rep.hhi.grade, ConcentrationGrade::Moderate);
        assert!((rep.hhi.coverage_pct - 9.85 / 16.5 * 100.0).abs() < 1e-6);
        assert!(rep.hhi.is_reliable());
        assert_eq!(rep.market_count, 5, "only identified venues count as markets");
        assert!((rep.total_volume_24h - 16.5e9).abs() < 1.0, "total volume is conserved");
        assert!((rep.hhi.top1_share_pct - 6.0 / 16.5 * 100.0).abs() < 1e-9);
        assert_eq!(rep.market_rows.iter().filter(|r| r.aggregate).count(), 2);
        assert!(rep.hhi.effective_markets <= rep.market_count as f64 + 1e-9);
        // Box plot / outliers only over venue prices.
        assert_eq!(rep.deviation_bps_percentiles.outliers.len(), 0);
    }

    #[test]
    fn test_aggregate_only_asset_has_no_reliable_hhi_and_no_venues() {
        let quotes = vec![venue("CMC CEX Aggregate", 2650.0, 5.0e7, true)];
        let rep = analyze_asset_liquidity("XAUT".into(), "Tether Gold".into(), "RWA".into(), &quotes);
        assert_eq!(rep.market_count, 0);
        assert_eq!(rep.hhi.coverage_pct, 0.0);
        assert!(!rep.hhi.is_reliable());
        assert!((rep.spread.vwap - 2650.0).abs() < 1e-9, "reference price still shown");
        assert_eq!(rep.spread.spread_bps, 0.0);
        assert!(rep.hhi.hhi_10000.is_sign_positive(), "no -0 shown in the UI");
        assert!(rep.hhi.coverage_pct.is_sign_positive());
    }

    #[test]
    fn test_unmeasurable_concentration_does_not_inflate_risk() {
        // Live PAXG shape: 9 tight venues hold 21% of volume, the rest is residual.
        let mut quotes: Vec<MarketQuote> = (0..9)
            .map(|i| venue(&format!("v{i}"), 3750.0 + i as f64 * 0.3, 7.8e6, false))
            .collect();
        quotes.push(venue("Other Global CEXs", 3750.0, 2.64e8, true));
        let rep = analyze_asset_liquidity("PAXG".into(), "PAX Gold".into(), "RWA".into(), &quotes);
        assert!(!rep.hhi.is_reliable());
        assert!((rep.hhi.effective_markets - 9.0).abs() < 1e-6, "eff={}", rep.hhi.effective_markets);
        assert_eq!(rep.risk_level, RiskLevel::Low, "risk={}", rep.risk_score);
    }

    #[test]
    fn test_robust_spread_ignores_a_single_far_venue() {
        // Live 2026-12-05 shape: tight CEX cluster plus one venue ~90 bps away.
        let mut quotes: Vec<MarketQuote> = [1403.17, 1402.82, 1402.83, 1403.79, 1402.5, 1403.0]
            .iter()
            .enumerate()
            .map(|(i, p)| venue(&format!("v{i}"), *p, 1e8, false))
            .collect();
        quotes.push(venue("far", 1415.70, 1e7, false));
        let rep = analyze_asset_liquidity("ETH".into(), "Ethereum".into(), "Bench".into(), &quotes);
        assert!(rep.spread.spread_bps > 80.0, "raw max-min keeps the extreme: {}", rep.spread.spread_bps);
        assert!(rep.spread.robust_spread_bps < 15.0, "robust={}", rep.spread.robust_spread_bps);
        assert_eq!(rep.price_percentiles.outliers.len(), 1);
    }

    #[test]
    fn test_percentiles_and_spread() {
        let vals = vec![100.0, 101.0, 102.0, 103.0, 104.0, 105.0, 120.0];
        let p = compute_percentiles(&vals);
        assert!((p.min - 100.0).abs() < 1e-9);
        assert!((p.median - 103.0).abs() < 1e-9);
        assert!((p.max - 120.0).abs() < 1e-9);
        assert!((p.q1 - 101.5).abs() < 1e-9);
        assert!((p.q3 - 104.5).abs() < 1e-9);
        assert_eq!(p.outliers, vec![120.0]);
    }

    #[test]
    fn test_cex_dex_basis_peg_and_liquidity_delta_tracking() {
        let quotes1 = vec![
            MarketQuote {
                exchange: "Binance".into(),
                chain: "CEX".into(),
                pair: "USDC/USD".into(),
                market_type: MarketType::Cex,
                price_usd: 0.9998,
                volume_24h_usd: 50_000_000.0,
                aggregate: false,
            },
            MarketQuote {
                exchange: "uniswap-v3 (a1b2)".into(),
                chain: "ethereum".into(),
                pair: "USDC/WETH".into(),
                market_type: MarketType::Dex,
                price_usd: 1.0008,
                volume_24h_usd: 10_000_000.0,
                aggregate: false,
            },
        ];
        let mut rep1 = analyze_asset_liquidity(
            "USDC".into(),
            "USD Coin".into(),
            "Stablecoin Peg Benchmark".into(),
            &quotes1,
        );
        rep1.record_delta_from(None);
        assert!(!rep1.delta.has_prior);
        assert_eq!(rep1.spread.min_venue, "Binance");
        assert_eq!(rep1.spread.max_venue, "uniswap-v3 (a1b2)");
        assert!(rep1.spread.dex_vs_cex_bps.unwrap() > 9.5);
        assert!(rep1.spread.peg_dev_bps.is_some());

        let mut quotes2 = quotes1.clone();
        quotes2[1].price_usd = 1.0020;
        let mut rep2 = analyze_asset_liquidity(
            "USDC".into(),
            "USD Coin".into(),
            "Stablecoin Peg Benchmark".into(),
            &quotes2,
        );
        rep2.record_delta_from(Some(&rep1));
        assert!(rep2.delta.has_prior);
        assert!(rep2.delta.d_spread_bps > 10.0);
        assert_eq!(rep2.history.len(), 2);
    }
}
