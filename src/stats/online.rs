use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const WARMUP_MIN_SAMPLES: u64 = 5;
const RETURN_WARMUP_MIN_SAMPLES: u64 = 4;
pub const WINSORIZE_CLIP_SIGMA: f64 = 3.8;

/// Single-pass O(1) online mean and sample variance accumulator (Welford's method).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WelfordStats {
    count: u64,
    mean: f64,
    m2: f64,
    min: f64,
    max: f64,
}

impl Default for WelfordStats {
    fn default() -> Self {
        Self::new()
    }
}

impl WelfordStats {
    pub fn new() -> Self {
        Self {
            count: 0,
            mean: 0.0,
            m2: 0.0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        }
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn mean(&self) -> f64 {
        self.mean
    }

    pub fn variance(&self) -> f64 {
        if self.count < 2 {
            0.0
        } else {
            (self.m2 / (self.count - 1) as f64).max(0.0)
        }
    }

    pub fn std_dev(&self) -> f64 {
        self.variance().sqrt()
    }

    pub fn min(&self) -> Option<f64> {
        (self.count > 0).then_some(self.min)
    }

    pub fn max(&self) -> Option<f64> {
        (self.count > 0).then_some(self.max)
    }

    /// Computes Z-score against the prior baseline before folding `value` into the state.
    pub fn update_and_zscore(&mut self, value: f64, warmup_min_samples: u64) -> f64 {
        if !value.is_finite() {
            return 0.0;
        }
        let z = if self.count >= warmup_min_samples {
            let sd = self.std_dev();
            if sd > 1e-12 {
                (value - self.mean) / sd
            } else {
                0.0
            }
        } else {
            0.0
        };

        self.update(value);
        z
    }

    /// Evaluates the true (unclipped) Z-score against the prior baseline, then updates
    /// the accumulator with a Winsorized value (`±clip_sigma * std`) to prevent single-tick
    /// flash spikes from inflating baseline variance (variance masking).
    pub fn update_winsorized_and_zscore(
        &mut self,
        value: f64,
        warmup_min_samples: u64,
        clip_sigma: f64,
    ) -> f64 {
        if !value.is_finite() {
            return 0.0;
        }
        let sd = self.std_dev();
        if self.count >= warmup_min_samples && sd > 1e-12 {
            let prior_mean = self.mean;
            let raw_z = (value - prior_mean) / sd;
            let max_dev = clip_sigma.max(1.5) * sd;
            let clean_val = value.clamp(prior_mean - max_dev, prior_mean + max_dev);
            self.update(clean_val);
            if value < self.min {
                self.min = value;
            }
            if value > self.max {
                self.max = value;
            }
            raw_z
        } else {
            self.update(value);
            0.0
        }
    }

    pub fn update(&mut self, value: f64) {
        if !value.is_finite() {
            return;
        }
        self.count += 1;
        let delta = value - self.mean;
        self.mean += delta / self.count as f64;
        let delta2 = value - self.mean;
        self.m2 += delta * delta2;
        if value < self.min {
            self.min = value;
        }
        if value > self.max {
            self.max = value;
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

/// Bounded-window mean, sample standard deviation, and Z-score estimator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollingStats {
    window_size: usize,
    buffer: VecDeque<f64>,
    last_mean: f64,
    last_std: f64,
}

impl RollingStats {
    pub fn new(window_size: usize) -> Self {
        let clamped = window_size.max(3);
        Self {
            window_size: clamped,
            buffer: VecDeque::with_capacity(clamped + 1),
            last_mean: 0.0,
            last_std: 0.0,
        }
    }

    pub fn window_size(&self) -> usize {
        self.window_size
    }

    pub fn set_window_size(&mut self, new_size: usize) {
        self.window_size = new_size.max(3);
        while self.buffer.len() > self.window_size {
            self.buffer.pop_front();
        }
        self.recompute();
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn mean(&self) -> f64 {
        self.last_mean
    }

    pub fn std_dev(&self) -> f64 {
        self.last_std
    }

    pub fn update_and_zscore(&mut self, value: f64, warmup_min_samples: usize) -> f64 {
        if !value.is_finite() {
            return 0.0;
        }
        let z = if self.buffer.len() >= warmup_min_samples && self.last_std > 1e-12 {
            (value - self.last_mean) / self.last_std
        } else {
            0.0
        };

        self.buffer.push_back(value);
        if self.buffer.len() > self.window_size {
            self.buffer.pop_front();
        }
        self.recompute();
        z
    }

    /// Evaluates the true (unclipped) rolling Z-score against the prior window, then pushes
    /// a Winsorized observation (`±clip_sigma * std`) so extreme spikes do not mask follow-up anomalies.
    pub fn update_winsorized_and_zscore(
        &mut self,
        value: f64,
        warmup_min_samples: usize,
        clip_sigma: f64,
    ) -> f64 {
        if !value.is_finite() {
            return 0.0;
        }
        if self.buffer.len() >= warmup_min_samples && self.last_std > 1e-12 {
            let raw_z = (value - self.last_mean) / self.last_std;
            let max_dev = clip_sigma.max(1.5) * self.last_std;
            let clean_val = value.clamp(self.last_mean - max_dev, self.last_mean + max_dev);
            self.buffer.push_back(clean_val);
            if self.buffer.len() > self.window_size {
                self.buffer.pop_front();
            }
            self.recompute();
            raw_z
        } else {
            self.buffer.push_back(value);
            if self.buffer.len() > self.window_size {
                self.buffer.pop_front();
            }
            self.recompute();
            0.0
        }
    }

    /// Computes a Median Absolute Deviation (MAD) Z-score (`0.6745 * (x - median) / MAD`)
    /// against the current rolling window without mutating state.
    pub fn mad_zscore(&self, value: f64, warmup_min_samples: usize) -> f64 {
        if !value.is_finite() || self.buffer.len() < warmup_min_samples {
            return 0.0;
        }
        let mut sorted: Vec<f64> = self.buffer.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let med = median_of_sorted(&sorted);
        let mut abs_devs: Vec<f64> = sorted.iter().map(|&x| (x - med).abs()).collect();
        abs_devs.sort_by(|a, b| a.total_cmp(b));
        let mad = median_of_sorted(&abs_devs);
        let robust_sigma = 1.4826 * mad;
        if robust_sigma > 1e-12 {
            (value - med) / robust_sigma
        } else {
            0.0
        }
    }

    fn recompute(&mut self) {
        let n = self.buffer.len();
        if n == 0 {
            self.last_mean = 0.0;
            self.last_std = 0.0;
            return;
        }
        let mean = self.buffer.iter().sum::<f64>() / n as f64;
        self.last_mean = mean;
        if n < 2 {
            self.last_std = 0.0;
            return;
        }
        let sum_sq: f64 = self
            .buffer
            .iter()
            .map(|&x| {
                let d = x - mean;
                d * d
            })
            .sum();
        self.last_std = (sum_sq / (n - 1) as f64).max(0.0).sqrt();
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
        self.last_mean = 0.0;
        self.last_std = 0.0;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickMetricPoint {
    pub tick_index: u64,
    pub timestamp_utc: String,
    pub price_usd: f64,
    pub volume_24h_usd: f64,
    pub welford_vol_mean: f64,
    pub welford_vol_std: f64,
    pub welford_vol_z: f64,
    pub rolling_vol_mean: f64,
    pub rolling_vol_std: f64,
    pub rolling_vol_z: f64,
    pub welford_price_z: f64,
    pub rolling_price_z: f64,
    pub max_abs_z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DominantChannel {
    WelfordVolume,
    RollingVolume,
    WelfordPrice,
    RollingPrice,
}

impl DominantChannel {
    pub fn is_price(self) -> bool {
        matches!(self, Self::WelfordPrice | Self::RollingPrice)
    }

    pub fn label_ko(self) -> &'static str {
        match self {
            Self::WelfordVolume => "누적 로그거래량 Z",
            Self::RollingVolume => "최근 로그거래량 Z",
            Self::WelfordPrice => "누적 수익률 Z",
            Self::RollingPrice => "최근 수익률 Z",
        }
    }
}

fn median_of_sorted(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        sorted[n / 2]
    } else {
        0.5 * (sorted[n / 2 - 1] + sorted[n / 2])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetAnomalyTracker {
    pub symbol: String,
    pub name: String,
    pub source: String,
    pub volume_welford: WelfordStats,
    pub volume_rolling: RollingStats,
    #[serde(default)]
    pub log_vol_welford: WelfordStats,
    #[serde(default = "default_rolling_stats")]
    pub log_vol_rolling: RollingStats,
    pub price_welford: WelfordStats,
    pub price_rolling: RollingStats,
    #[serde(default)]
    pub return_welford: WelfordStats,
    #[serde(default = "default_rolling_stats")]
    pub return_rolling: RollingStats,
    #[serde(default)]
    pub prev_price: Option<f64>,
    #[serde(default)]
    pub latest_log_return_bps: f64,
    #[serde(default)]
    pub latest_robust_vol_z: f64,
    #[serde(default)]
    pub latest_robust_price_z: f64,
    pub latest_price: f64,
    pub latest_volume: f64,
    pub latest_change_24h: f64,
    pub latest_welford_vol_z: f64,
    pub latest_rolling_vol_z: f64,
    pub latest_welford_price_z: f64,
    pub latest_rolling_price_z: f64,
    pub latest_max_abs_z: f64,
    pub anomaly_count: u64,
    pub plot_history: VecDeque<TickMetricPoint>,
    last_upstream_updated_at: Option<String>,
    max_plot_points: usize,
}

fn default_rolling_stats() -> RollingStats {
    RollingStats::new(20)
}

impl AssetAnomalyTracker {
    pub fn new(symbol: String, name: String, source: String, rolling_window: usize) -> Self {
        Self {
            symbol,
            name,
            source,
            volume_welford: WelfordStats::new(),
            volume_rolling: RollingStats::new(rolling_window),
            log_vol_welford: WelfordStats::new(),
            log_vol_rolling: RollingStats::new(rolling_window),
            price_welford: WelfordStats::new(),
            price_rolling: RollingStats::new(rolling_window),
            return_welford: WelfordStats::new(),
            return_rolling: RollingStats::new(rolling_window),
            prev_price: None,
            latest_log_return_bps: 0.0,
            latest_robust_vol_z: 0.0,
            latest_robust_price_z: 0.0,
            latest_price: 0.0,
            latest_volume: 0.0,
            latest_change_24h: 0.0,
            latest_welford_vol_z: 0.0,
            latest_rolling_vol_z: 0.0,
            latest_welford_price_z: 0.0,
            latest_rolling_price_z: 0.0,
            latest_max_abs_z: 0.0,
            anomaly_count: 0,
            plot_history: VecDeque::with_capacity(128),
            last_upstream_updated_at: None,
            max_plot_points: 120,
        }
    }

    /// Rebuilds rolling statistics and historical plot series immediately when the user
    /// adjusts the rolling window size, keeping charts and KPI cards synchronized even while paused.
    pub fn set_rolling_window(&mut self, window: usize) {
        let clamped = window.max(3);
        let mut vol_usd_r = RollingStats::new(clamped);
        let mut log_vol_r = RollingStats::new(clamped);
        let mut price_usd_r = RollingStats::new(clamped);
        let mut ret_r = RollingStats::new(clamped);
        let warmup = WARMUP_MIN_SAMPLES as usize;
        let ret_warmup = RETURN_WARMUP_MIN_SAMPLES as usize;
        let mut prev_p: Option<f64> = None;
        let mut last_rob_v = 0.0;
        let mut last_rob_p = 0.0;

        for pt in &mut self.plot_history {
            let _ = vol_usd_r.update_winsorized_and_zscore(
                pt.volume_24h_usd,
                warmup,
                WINSORIZE_CLIP_SIGMA,
            );
            let _ = price_usd_r.update_winsorized_and_zscore(
                pt.price_usd,
                warmup,
                WINSORIZE_CLIP_SIGMA,
            );

            let log_v = pt.volume_24h_usd.max(1e-9).ln();
            last_rob_v = log_vol_r.mad_zscore(log_v, warmup);
            let rv_z =
                log_vol_r.update_winsorized_and_zscore(log_v, warmup, WINSORIZE_CLIP_SIGMA);

            let rp_z = if let Some(pp) = prev_p {
                if pp > 1e-12 && pt.price_usd > 1e-12 {
                    let ret_bps = (pt.price_usd / pp).ln() * 10_000.0;
                    last_rob_p = ret_r.mad_zscore(ret_bps, ret_warmup);
                    ret_r.update_winsorized_and_zscore(ret_bps, ret_warmup, WINSORIZE_CLIP_SIGMA)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            prev_p = Some(pt.price_usd);

            pt.rolling_vol_mean = vol_usd_r.mean();
            pt.rolling_vol_std = vol_usd_r.std_dev();
            pt.rolling_vol_z = rv_z;
            pt.rolling_price_z = rp_z;
            pt.max_abs_z = pt
                .welford_vol_z
                .abs()
                .max(rv_z.abs())
                .max(pt.welford_price_z.abs())
                .max(rp_z.abs());
        }

        self.volume_rolling = vol_usd_r;
        self.log_vol_rolling = log_vol_r;
        self.price_rolling = price_usd_r;
        self.return_rolling = ret_r;
        self.latest_robust_vol_z = last_rob_v;
        self.latest_robust_price_z = last_rob_p;

        if let Some(last) = self.plot_history.back() {
            self.latest_rolling_vol_z = last.rolling_vol_z;
            self.latest_rolling_price_z = last.rolling_price_z;
            self.latest_max_abs_z = last.max_abs_z;
        }
    }

    /// Checks whether an incoming live quote is a duplicate cached snapshot from upstream CMC
    /// so repeated polls within CMC's 60s cache window do not collapse sample standard deviation.
    pub fn check_and_mark_upstream(
        &mut self,
        upstream_updated_at: Option<&str>,
        price: f64,
        volume: f64,
    ) -> bool {
        if let Some(ts) = upstream_updated_at {
            if self.last_upstream_updated_at.as_deref() == Some(ts)
                && (self.latest_price - price).abs() <= 1e-12
                && (self.latest_volume - volume).abs() <= 1e-6
            {
                return true;
            }
            self.last_upstream_updated_at = Some(ts.to_string());
        }
        false
    }

    pub fn dominant_channel_and_z(&self) -> (DominantChannel, f64) {
        let candidates = [
            (DominantChannel::WelfordVolume, self.latest_welford_vol_z),
            (DominantChannel::RollingVolume, self.latest_rolling_vol_z),
            (DominantChannel::WelfordPrice, self.latest_welford_price_z),
            (DominantChannel::RollingPrice, self.latest_rolling_price_z),
        ];
        candidates
            .into_iter()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap_or((DominantChannel::WelfordVolume, 0.0))
    }

    pub fn dominant_z_score(&self) -> f64 {
        self.dominant_channel_and_z().1
    }

    pub fn dominant_volume_z(&self) -> f64 {
        if self.latest_rolling_vol_z.abs() > self.latest_welford_vol_z.abs() {
            self.latest_rolling_vol_z
        } else {
            self.latest_welford_vol_z
        }
    }

    pub fn dominant_price_z(&self) -> f64 {
        if self.latest_rolling_price_z.abs() > self.latest_welford_price_z.abs() {
            self.latest_rolling_price_z
        } else {
            self.latest_welford_price_z
        }
    }

    pub fn reset(&mut self) {
        self.volume_welford.reset();
        self.volume_rolling.reset();
        self.log_vol_welford.reset();
        self.log_vol_rolling.reset();
        self.price_welford.reset();
        self.price_rolling.reset();
        self.return_welford.reset();
        self.return_rolling.reset();
        self.prev_price = None;
        self.latest_log_return_bps = 0.0;
        self.latest_robust_vol_z = 0.0;
        self.latest_robust_price_z = 0.0;
        self.latest_welford_vol_z = 0.0;
        self.latest_rolling_vol_z = 0.0;
        self.latest_welford_price_z = 0.0;
        self.latest_rolling_price_z = 0.0;
        self.latest_max_abs_z = 0.0;
        self.anomaly_count = 0;
        self.last_upstream_updated_at = None;
        self.plot_history.clear();
    }

    pub fn ingest(
        &mut self,
        tick_index: u64,
        timestamp_utc: String,
        price_usd: f64,
        volume_24h_usd: f64,
        z_threshold: f64,
    ) -> TickMetricPoint {
        // Maintain Winsorized USD-scale baselines for chart bands and USD KPI readouts
        let _ = self.volume_welford.update_winsorized_and_zscore(
            volume_24h_usd,
            WARMUP_MIN_SAMPLES,
            WINSORIZE_CLIP_SIGMA,
        );
        let _ = self.volume_rolling.update_winsorized_and_zscore(
            volume_24h_usd,
            WARMUP_MIN_SAMPLES as usize,
            WINSORIZE_CLIP_SIGMA,
        );
        let _ = self.price_welford.update_winsorized_and_zscore(
            price_usd,
            WARMUP_MIN_SAMPLES,
            WINSORIZE_CLIP_SIGMA,
        );
        let _ = self.price_rolling.update_winsorized_and_zscore(
            price_usd,
            WARMUP_MIN_SAMPLES as usize,
            WINSORIZE_CLIP_SIGMA,
        );

        // Log-Volume Z-scores (skewness-stabilized + Winsorized against variance masking)
        let log_vol = volume_24h_usd.max(1e-9).ln();
        let robust_vol_z = self
            .log_vol_rolling
            .mad_zscore(log_vol, WARMUP_MIN_SAMPLES as usize);
        let welford_vol_z = self.log_vol_welford.update_winsorized_and_zscore(
            log_vol,
            WARMUP_MIN_SAMPLES,
            WINSORIZE_CLIP_SIGMA,
        );
        let rolling_vol_z = self.log_vol_rolling.update_winsorized_and_zscore(
            log_vol,
            WARMUP_MIN_SAMPLES as usize,
            WINSORIZE_CLIP_SIGMA,
        );

        // Stationary Log-Return Z-scores (`ln(P_t / P_{t-1}) * 10_000` bps + Winsorized gating)
        let (log_ret_bps, welford_price_z, rolling_price_z, robust_price_z) =
            if let Some(prev_p) = self.prev_price {
                if prev_p > 1e-12 && price_usd > 1e-12 {
                    let ret_bps = (price_usd / prev_p).ln() * 10_000.0;
                    let rob_p = self
                        .return_rolling
                        .mad_zscore(ret_bps, RETURN_WARMUP_MIN_SAMPLES as usize);
                    let wz = self.return_welford.update_winsorized_and_zscore(
                        ret_bps,
                        RETURN_WARMUP_MIN_SAMPLES,
                        WINSORIZE_CLIP_SIGMA,
                    );
                    let rz = self.return_rolling.update_winsorized_and_zscore(
                        ret_bps,
                        RETURN_WARMUP_MIN_SAMPLES as usize,
                        WINSORIZE_CLIP_SIGMA,
                    );
                    (ret_bps, wz, rz, rob_p)
                } else {
                    (0.0, 0.0, 0.0, 0.0)
                }
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };
        self.prev_price = Some(price_usd);

        let max_abs_z = welford_vol_z
            .abs()
            .max(rolling_vol_z.abs())
            .max(welford_price_z.abs())
            .max(rolling_price_z.abs());

        self.latest_price = price_usd;
        self.latest_volume = volume_24h_usd;
        self.latest_log_return_bps = log_ret_bps;
        self.latest_robust_vol_z = robust_vol_z;
        self.latest_robust_price_z = robust_price_z;
        self.latest_welford_vol_z = welford_vol_z;
        self.latest_rolling_vol_z = rolling_vol_z;
        self.latest_welford_price_z = welford_price_z;
        self.latest_rolling_price_z = rolling_price_z;
        self.latest_max_abs_z = max_abs_z;

        if max_abs_z >= z_threshold {
            self.anomaly_count += 1;
        }

        let point = TickMetricPoint {
            tick_index,
            timestamp_utc,
            price_usd,
            volume_24h_usd,
            welford_vol_mean: self.volume_welford.mean(),
            welford_vol_std: self.volume_welford.std_dev(),
            welford_vol_z,
            rolling_vol_mean: self.volume_rolling.mean(),
            rolling_vol_std: self.volume_rolling.std_dev(),
            rolling_vol_z,
            welford_price_z,
            rolling_price_z,
            max_abs_z,
        };

        self.plot_history.push_back(point.clone());
        if self.plot_history.len() > self.max_plot_points {
            self.plot_history.pop_front();
        }
        point
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_welford_matches_exact_mean_and_std() {
        let data = [10.0, 12.0, 23.0, 23.0, 16.0, 23.0, 21.0, 16.0];
        let mut w = WelfordStats::new();
        for &v in &data {
            w.update(v);
        }
        assert_eq!(w.count(), 8);
        assert!((w.mean() - 18.0).abs() < 1e-10);
        let expected_var = 192.0 / 7.0;
        assert!((w.variance() - expected_var).abs() < 1e-10);
        assert!((w.std_dev() - expected_var.sqrt()).abs() < 1e-10);
    }

    #[test]
    fn test_welford_detects_spike_above_2_5_sigma() {
        let mut w = WelfordStats::new();
        for i in 0..20 {
            let val = 100.0 + (i % 3) as f64 - 1.0;
            let z = w.update_and_zscore(val, 5);
            assert!(z.abs() < 2.5, "Baseline tick should not trigger: z={z}");
        }
        let spike_z = w.update_and_zscore(115.0, 5);
        assert!(spike_z > 2.5, "Spike should exceed 2.5 sigma: z={spike_z}");
    }

    #[test]
    fn test_rolling_window_resize_recomputes_history_and_latest() {
        let mut tr = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 20);
        for i in 1..=18 {
            let vol = if i <= 10 {
                100.0 + (i % 2) as f64
            } else {
                200.0 + (i % 2) as f64
            };
            tr.ingest(i, "2026-12-05T00:00:00Z".into(), 96000.0, vol, 2.5);
        }
        let wide_z = tr.latest_rolling_vol_z;
        tr.set_rolling_window(6);
        let tight_z = tr.latest_rolling_vol_z;
        assert!(
            (wide_z - tight_z).abs() > 1e-3,
            "Resizing window must immediately update latest rolling Z"
        );
    }

    #[test]
    fn test_dominant_z_score_matches_max_abs_sign() {
        let mut tr = AssetAnomalyTracker::new("ETH".into(), "Ethereum".into(), "CMC Spot".into(), 10);
        tr.latest_welford_vol_z = 0.4;
        tr.latest_rolling_vol_z = -0.9;
        tr.latest_welford_price_z = -3.8;
        tr.latest_rolling_price_z = 2.1;
        assert!((tr.dominant_z_score() - (-3.8)).abs() < 1e-12);
    }

    #[test]
    fn test_log_return_avoids_false_positive_on_steady_drift_and_catches_flash_crash() {
        let mut tr = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 15);
        let mut price = 95_000.0;
        // Steady +0.12% upward trend with tiny jitter across 25 ticks
        for i in 1..=25 {
            let jitter = if i % 2 == 0 { 1.0014 } else { 1.0010 };
            price *= jitter;
            let pt = tr.ingest(i, "2026-12-05T00:00:00Z".into(), price, 35_000_000_000.0, 2.5);
            assert!(
                pt.welford_price_z.abs() < 2.2,
                "Steady drift tick {i} must not false-trigger price Z: got {}",
                pt.welford_price_z
            );
        }
        // Sudden -2.8% single-tick flash crash must immediately trigger strong negative Z
        price *= 0.972;
        let crash_pt = tr.ingest(26, "2026-12-05T00:01:00Z".into(), price, 35_000_000_000.0, 2.5);
        assert!(
            crash_pt.welford_price_z < -5.0 && crash_pt.rolling_price_z < -5.0,
            "Flash crash must trigger strong negative log-return Z: w={}, r={}",
            crash_pt.welford_price_z,
            crash_pt.rolling_price_z
        );
    }

    #[test]
    fn test_winsorized_update_prevents_variance_masking_on_consecutive_spikes() {
        let mut tr = AssetAnomalyTracker::new("SOL".into(), "Solana".into(), "CMC Spot".into(), 12);
        for i in 1..=15 {
            let p = 210.0 + (i % 3) as f64 * 0.15;
            let v = 5_000_000_000.0 * (1.0 + ((i % 4) as f64 - 1.5) * 0.01);
            tr.ingest(i, "2026-12-05T00:00:00Z".into(), p, v, 2.5);
        }
        // Massive 12x outlier glitch on tick 16
        let first_spike = tr.ingest(16, "2026-12-05T00:01:00Z".into(), 210.2, 60_000_000_000.0, 2.5);
        assert!(first_spike.max_abs_z > 10.0);

        // Moderate 1.25x genuine follow-up volume anomaly on tick 17 must STILL exceed 2.5 sigma
        let second_spike = tr.ingest(17, "2026-12-05T00:02:00Z".into(), 210.2, 6_250_000_000.0, 2.5);
        assert!(
            second_spike.welford_vol_z > 2.5 && second_spike.rolling_vol_z > 2.5,
            "Follow-up anomaly must not be masked by prior outlier: w={}, r={}",
            second_spike.welford_vol_z,
            second_spike.rolling_vol_z
        );
    }
}
