use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const WARMUP_MIN_SAMPLES: u64 = 5;
const RETURN_WARMUP_MIN_SAMPLES: u64 = 4;
pub const WINSORIZE_CLIP_SIGMA: f64 = 3.8;

/// Consecutive same-side breaches of the Winsorization band that are treated as a level shift
/// (regime change) rather than a glitch: the baseline is then re-seeded from those samples so an
/// alarm cannot persist forever after the market moves to a new level.
pub const REGIME_SHIFT_STREAK: usize = 5;

/// Effective memory of the long ("cumulative") baselines. After this many samples the Welford
/// accumulator switches to exponential forgetting with alpha = 1 / cap (about one day at 60s).
pub const LONG_MEMORY_SAMPLES: u64 = 1_440;

/// Returns and volume changes are normalized to this sampling interval (`x * sqrt(ref / dt)`), so
/// baselines stay comparable when the poll interval changes (credit budget stretch, CMC cadence).
pub const REFERENCE_INTERVAL_SECS: f64 = 60.0;

/// A sample interval longer than `GAP_FACTOR` x the typical interval (and at least
/// `MIN_GAP_SECS`) breaks continuity — pause/resume, minimized window, restart after hours —
/// so no return / volume change is computed across it.
pub const GAP_FACTOR: f64 = 5.0;
pub const MIN_GAP_SECS: f64 = 180.0;

/// Bump when the meaning of persisted tracker statistics changes (see `migrate_after_load`).
pub const TRACKER_STATS_VERSION: u32 = 2;

/// Lower bound on the volume-channel standard deviation (interval-normalized change of
/// ln(24h volume), per 60 s). Coins whose 24h volume barely moves between polls (LEO, some
/// stablecoins) otherwise get a near-zero baseline and a routine 0.1 % change scores 30-100 sigma.
pub const MIN_VOLUME_CHANGE_SIGMA: f64 = 0.001;

/// Lower bound on the return-channel standard deviation, in bps per 60 s (same reason: pegged or
/// thinly updated assets would turn a 1-2 bps tick into an extreme Z-score).
pub const MIN_RETURN_SIGMA_BPS: f64 = 2.0;

/// Standard deviation used for a Z-score: the sample value raised to `floor`; `None` when even
/// that is zero (no floor configured and a flat baseline).
fn effective_sigma(sd: f64, floor: f64) -> Option<f64> {
    let s = if floor.is_finite() { sd.max(floor) } else { sd };
    (s > 1e-12).then_some(s)
}

/// Single-pass O(1) online mean and sample variance accumulator (Welford's method).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WelfordStats {
    count: u64,
    mean: f64,
    m2: f64,
    min: f64,
    max: f64,
    /// 0 = unbounded memory; otherwise exponential forgetting once `count` reaches it.
    #[serde(default)]
    memory_cap: u64,
    #[serde(default)]
    clip_streak: i32,
    #[serde(default)]
    recent_raw: VecDeque<f64>,
    /// Minimum standard deviation used when scoring (0 = none). See `MIN_*_SIGMA`.
    #[serde(default)]
    min_sigma: f64,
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
            memory_cap: 0,
            clip_streak: 0,
            recent_raw: VecDeque::new(),
            min_sigma: 0.0,
        }
    }

    /// Sets the minimum standard deviation used for Z-scores (the stored variance is unchanged).
    pub fn set_min_sigma(&mut self, floor: f64) {
        self.min_sigma = if floor.is_finite() { floor.max(0.0) } else { 0.0 };
    }

    pub fn min_sigma(&self) -> f64 {
        self.min_sigma
    }

    pub fn with_memory_cap(cap: u64) -> Self {
        let mut s = Self::new();
        s.memory_cap = cap;
        s
    }

    /// Bounds the effective sample memory; an accumulator already past `cap` keeps its
    /// mean/variance and continues with exponential forgetting.
    pub fn set_memory_cap(&mut self, cap: u64) {
        self.memory_cap = cap;
        if cap >= 2 && self.count > cap {
            let var = self.variance();
            self.count = cap;
            self.m2 = var * (cap - 1) as f64;
        }
    }

    pub fn memory_cap(&self) -> u64 {
        self.memory_cap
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
            match effective_sigma(self.std_dev(), self.min_sigma) {
                Some(sd) => (value - self.mean) / sd,
                None => 0.0,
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
    ///
    /// `REGIME_SHIFT_STREAK` consecutive breaches on the same side are a level shift, not a
    /// glitch: the baseline is re-seeded from those raw samples so the alarm does not persist.
    pub fn update_winsorized_and_zscore(
        &mut self,
        value: f64,
        warmup_min_samples: u64,
        clip_sigma: f64,
    ) -> f64 {
        if !value.is_finite() {
            return 0.0;
        }
        push_recent(&mut self.recent_raw, value);
        let sigma = effective_sigma(self.std_dev(), self.min_sigma);
        if let (true, Some(sd)) = (self.count >= warmup_min_samples, sigma) {
            let prior_mean = self.mean;
            let raw_z = (value - prior_mean) / sd;
            let max_dev = clip_sigma.max(1.5) * sd;
            self.clip_streak = next_clip_streak(self.clip_streak, value - prior_mean, max_dev);
            if self.clip_streak.unsigned_abs() as usize >= REGIME_SHIFT_STREAK {
                let mut reseed = [0.0_f64; REGIME_SHIFT_STREAK];
                let n = self.recent_raw.len().min(REGIME_SHIFT_STREAK);
                for (dst, &src) in reseed[..n].iter_mut().zip(self.recent_raw.iter()) {
                    *dst = src;
                }
                let cap = self.memory_cap;
                let floor = self.min_sigma;
                *self = Self::with_memory_cap(cap);
                self.min_sigma = floor;
                for &v in &reseed[..n] {
                    self.update(v);
                }
                return raw_z;
            }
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
            self.clip_streak = 0;
            self.update(value);
            0.0
        }
    }

    pub fn update(&mut self, value: f64) {
        if !value.is_finite() {
            return;
        }
        if self.memory_cap >= 2 && self.count >= self.memory_cap {
            // Exponentially weighted mean/variance (West 1979) with alpha = 1 / cap.
            let alpha = 1.0 / self.memory_cap as f64;
            let var = self.variance();
            let delta = value - self.mean;
            self.mean += alpha * delta;
            let new_var = (1.0 - alpha) * (var + alpha * delta * delta);
            self.m2 = new_var * (self.count - 1) as f64;
        } else {
            self.count += 1;
            let delta = value - self.mean;
            self.mean += delta / self.count as f64;
            let delta2 = value - self.mean;
            self.m2 += delta * delta2;
        }
        if value < self.min {
            self.min = value;
        }
        if value > self.max {
            self.max = value;
        }
    }

    pub fn reset(&mut self) {
        let floor = self.min_sigma;
        *self = Self::with_memory_cap(self.memory_cap);
        self.min_sigma = floor;
    }
}

fn push_recent(buf: &mut VecDeque<f64>, value: f64) {
    buf.push_back(value);
    while buf.len() > REGIME_SHIFT_STREAK {
        buf.pop_front();
    }
}

/// Signed count of consecutive same-side breaches of `±max_dev` (0 when inside the band).
fn next_clip_streak(streak: i32, deviation: f64, max_dev: f64) -> i32 {
    if deviation.abs() <= max_dev {
        0
    } else {
        let side = if deviation > 0.0 { 1 } else { -1 };
        if streak.signum() == side {
            streak + side
        } else {
            side
        }
    }
}

/// Bounded-window mean, sample standard deviation, and Z-score estimator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollingStats {
    window_size: usize,
    buffer: VecDeque<f64>,
    last_mean: f64,
    last_std: f64,
    #[serde(default)]
    clip_streak: i32,
    #[serde(default)]
    recent_raw: VecDeque<f64>,
    /// Minimum standard deviation used when scoring (0 = none). See `MIN_*_SIGMA`.
    #[serde(default)]
    min_sigma: f64,
}

impl RollingStats {
    pub fn new(window_size: usize) -> Self {
        let clamped = window_size.max(3);
        Self {
            window_size: clamped,
            buffer: VecDeque::with_capacity(clamped + 1),
            last_mean: 0.0,
            last_std: 0.0,
            clip_streak: 0,
            recent_raw: VecDeque::new(),
            min_sigma: 0.0,
        }
    }

    /// Sets the minimum standard deviation used for Z-scores (window statistics are unchanged).
    pub fn set_min_sigma(&mut self, floor: f64) {
        self.min_sigma = if floor.is_finite() { floor.max(0.0) } else { 0.0 };
    }

    pub fn min_sigma(&self) -> f64 {
        self.min_sigma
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
        let sigma = effective_sigma(self.last_std, self.min_sigma);
        let z = match sigma {
            Some(sd) if self.buffer.len() >= warmup_min_samples => (value - self.last_mean) / sd,
            _ => 0.0,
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
        push_recent(&mut self.recent_raw, value);
        let sigma = effective_sigma(self.last_std, self.min_sigma);
        if let (true, Some(sd)) = (self.buffer.len() >= warmup_min_samples, sigma) {
            let raw_z = (value - self.last_mean) / sd;
            let max_dev = clip_sigma.max(1.5) * sd;
            self.clip_streak =
                next_clip_streak(self.clip_streak, value - self.last_mean, max_dev);
            if self.clip_streak.unsigned_abs() as usize >= REGIME_SHIFT_STREAK {
                // Level shift: restart the window from the post-shift raw samples.
                self.buffer = self.recent_raw.clone();
                self.clip_streak = 0;
                self.recompute();
                return raw_z;
            }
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
        let mut robust_sigma = 1.4826 * mad;
        if robust_sigma <= 1e-12 && !abs_devs.is_empty() {
            // When >=50% of rolling ticks are tied (quiet RWA / 1-tick oscillation), MAD is 0
            // even though dispersion is non-zero; fall back to Gaussian-consistent AAD around median.
            let aad = abs_devs.iter().sum::<f64>() / abs_devs.len() as f64;
            robust_sigma = 1.253314 * aad;
        }
        match effective_sigma(robust_sigma, self.min_sigma) {
            Some(s) => (value - med) / s,
            None => 0.0,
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
        self.clip_streak = 0;
        self.recent_raw.clear();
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
    /// Upstream sample instant (ms since epoch) used for interval normalization and gap checks.
    #[serde(default)]
    pub sample_epoch_ms: Option<i64>,
    #[serde(default)]
    pub welford_price_mean: f64,
    #[serde(default)]
    pub welford_price_std: f64,
    #[serde(default)]
    pub rolling_price_mean: f64,
    #[serde(default)]
    pub rolling_price_std: f64,
    #[serde(default)]
    pub robust_vol_z: f64,
    #[serde(default)]
    pub robust_price_z: f64,
    #[serde(default)]
    pub log_return_bps: f64,
    #[serde(default)]
    pub gap_reset: bool,
}

impl TickMetricPoint {
    pub fn dominant_robust_z(&self) -> f64 {
        if self.robust_price_z.abs() >= self.robust_vol_z.abs() {
            self.robust_price_z
        } else {
            self.robust_vol_z
        }
    }
}

/// Directional regime classification across price-return and volume-change channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalRegime {
    Warmup,
    Calm,
    WatchUp,
    WatchDown,
    WatchVolume,
    BreakoutSurge,
    PriceJumpUp,
    CapitulationDump,
    PriceDropDown,
    VolumeBurst,
    VolumeDryUp,
}

impl SignalRegime {
    pub fn short_tag(self) -> &'static str {
        match self {
            Self::Warmup => "Warmup",
            Self::Calm => "Calm",
            Self::WatchUp => "▲Watch",
            Self::WatchDown => "▼Watch",
            Self::WatchVolume => "◆Vol Watch",
            Self::BreakoutSurge => "▲▲Breakout",
            Self::PriceJumpUp => "▲Surge",
            Self::CapitulationDump => "▼▼Selloff",
            Self::PriceDropDown => "▼Drop",
            Self::VolumeBurst => "◆Vol Spike",
            Self::VolumeDryUp => "◆Vol Drop",
        }
    }

    pub fn is_breach(self) -> bool {
        matches!(
            self,
            Self::BreakoutSurge
                | Self::PriceJumpUp
                | Self::CapitulationDump
                | Self::PriceDropDown
                | Self::VolumeBurst
                | Self::VolumeDryUp
        )
    }
}

/// Cross-sectional market summary across all tracked assets.
#[derive(Debug, Clone, Copy, Default)]
pub struct MarketBreadthSummary {
    pub total: usize,
    pub warmed_up: usize,
    pub advancing: usize,
    pub flat: usize,
    pub declining: usize,
    pub active_anomalies: usize,
    pub bullish_anomalies: usize,
    pub bearish_anomalies: usize,
    pub volume_anomalies: usize,
    pub avg_price_z: f64,
    pub avg_vol_z: f64,
    pub vol_weighted_change_1h: f64,
}

impl MarketBreadthSummary {
    pub fn compute(trackers: &[AssetAnomalyTracker], z_threshold: f64) -> Self {
        if trackers.is_empty() {
            return Self::default();
        }
        let mut s = Self {
            total: trackers.len(),
            ..Self::default()
        };
        let mut sum_pz = 0.0;
        let mut sum_vz = 0.0;
        let mut sum_vol = 0.0;
        let mut weighted_1h = 0.0;

        for tr in trackers {
            let move_ref = if tr.latest_change_1h.abs() > 1e-6 {
                tr.latest_change_1h
            } else if tr.latest_log_return_bps.abs() > 0.1 {
                tr.latest_log_return_bps / 100.0
            } else {
                tr.latest_change_24h
            };
            if move_ref > 0.08 {
                s.advancing += 1;
            } else if move_ref < -0.08 {
                s.declining += 1;
            } else {
                s.flat += 1;
            }

            if tr.latest_volume.is_finite() && tr.latest_volume > 0.0 {
                sum_vol += tr.latest_volume;
                weighted_1h += tr.latest_volume * tr.latest_change_1h;
            }

            if tr.volume_welford.count() >= WARMUP_MIN_SAMPLES {
                s.warmed_up += 1;
                sum_pz += tr.dominant_price_z();
                sum_vz += tr.dominant_volume_z();
            }

            let regime = tr.signal_regime(z_threshold);
            if regime.is_breach() {
                s.active_anomalies += 1;
                match regime {
                    SignalRegime::BreakoutSurge | SignalRegime::PriceJumpUp => {
                        s.bullish_anomalies += 1;
                    }
                    SignalRegime::CapitulationDump | SignalRegime::PriceDropDown => {
                        s.bearish_anomalies += 1;
                    }
                    _ => {
                        s.volume_anomalies += 1;
                    }
                }
            }
        }

        if s.warmed_up > 0 {
            s.avg_price_z = sum_pz / s.warmed_up as f64;
            s.avg_vol_z = sum_vz / s.warmed_up as f64;
        }
        if sum_vol > 0.0 {
            s.vol_weighted_change_1h = weighted_1h / sum_vol;
        }
        s
    }

    pub fn regime_label(&self) -> &'static str {
        if self.warmed_up == 0 {
            "Warming Up Baselines"
        } else if self.bearish_anomalies >= 2 || (self.avg_price_z < -1.1 && self.declining > self.advancing) {
            "Sell Pressure · Capitulation Watch"
        } else if self.bullish_anomalies >= 2 || (self.avg_price_z > 1.1 && self.advancing > self.declining) {
            "Broad Buying Inflow (Risk-On)"
        } else if self.volume_anomalies >= 1 || self.avg_vol_z > 1.0 {
            "Volume Surge · Expanding Volatility"
        } else if self.active_anomalies >= 1 {
            "Idiosyncratic Anomaly Tape"
        } else if self.advancing > self.declining * 2 {
            "Mild Bullish Tilt"
        } else if self.declining > self.advancing * 2 {
            "Mild Bearish Tilt"
        } else {
            "Balanced · Range-Bound"
        }
    }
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

    pub fn label(self) -> &'static str {
        match self {
            Self::WelfordVolume => "Cumul. Vol Change Z",
            Self::RollingVolume => "Rolling Vol Change Z",
            Self::WelfordPrice => "Cumul. Return Z",
            Self::RollingPrice => "Rolling Return Z",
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
    #[serde(default)]
    pub prev_volume: Option<f64>,
    #[serde(default)]
    pub prev_sample_epoch_ms: Option<i64>,
    /// Exponentially smoothed sampling interval (seconds) used for gap detection.
    #[serde(default)]
    pub typical_gap_secs: Option<f64>,
    /// True when the latest sample followed a continuity gap (no return/volume Z computed).
    #[serde(default)]
    pub latest_gap_reset: bool,
    #[serde(default)]
    pub latest_change_1h: f64,
    /// Latest 24h volume change in log points x 100 (≈ %), interval-normalized.
    #[serde(default)]
    pub latest_volume_change_pct: f64,
    /// Wall-clock seconds when this symbol last appeared in a feed (for pruning stale trackers).
    #[serde(default)]
    pub last_seen_epoch_secs: i64,
    #[serde(default)]
    pub stats_version: u32,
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
            prev_volume: None,
            prev_sample_epoch_ms: None,
            typical_gap_secs: None,
            latest_gap_reset: false,
            latest_change_1h: 0.0,
            latest_volume_change_pct: 0.0,
            last_seen_epoch_secs: 0,
            stats_version: TRACKER_STATS_VERSION,
        }
        .with_bounded_memory()
    }

    fn with_bounded_memory(mut self) -> Self {
        self.apply_memory_caps();
        self
    }

    fn apply_memory_caps(&mut self) {
        self.volume_welford.set_memory_cap(LONG_MEMORY_SAMPLES);
        self.log_vol_welford.set_memory_cap(LONG_MEMORY_SAMPLES);
        self.price_welford.set_memory_cap(LONG_MEMORY_SAMPLES);
        self.return_welford.set_memory_cap(LONG_MEMORY_SAMPLES);
        self.apply_sigma_floors();
    }

    /// Minimum-sigma floors for the two Z channels (also applied to restored snapshots that
    /// predate the floor and to rolling windows rebuilt by `set_rolling_window`).
    fn apply_sigma_floors(&mut self) {
        self.log_vol_welford.set_min_sigma(MIN_VOLUME_CHANGE_SIGMA);
        self.log_vol_rolling.set_min_sigma(MIN_VOLUME_CHANGE_SIGMA);
        self.return_welford.set_min_sigma(MIN_RETURN_SIGMA_BPS);
        self.return_rolling.set_min_sigma(MIN_RETURN_SIGMA_BPS);
    }

    /// Upgrades a tracker restored from an older snapshot. Version < 2 stored the *level* of
    /// ln(24h volume) and un-normalized per-poll returns in the Z baselines; those baselines are
    /// incompatible with interval-normalized changes, so they are reset (USD-level bands and
    /// plot history are kept). Also re-applies bounded memory to every long baseline.
    pub fn migrate_after_load(&mut self) {
        if self.stats_version < TRACKER_STATS_VERSION {
            let window = self.log_vol_rolling.window_size();
            self.log_vol_welford = WelfordStats::new();
            self.log_vol_rolling = RollingStats::new(window);
            self.return_welford = WelfordStats::new();
            self.return_rolling = RollingStats::new(window);
            self.prev_price = None;
            self.prev_volume = None;
            self.prev_sample_epoch_ms = None;
            self.typical_gap_secs = None;
            self.stats_version = TRACKER_STATS_VERSION;
        }
        self.apply_memory_caps();
        if self
            .plot_history
            .iter()
            .any(|p| p.rolling_price_mean == 0.0 && p.price_usd > 0.0)
        {
            self.set_rolling_window(self.volume_rolling.window_size());
        }
    }

    pub fn mark_seen(&mut self, now_epoch_secs: i64) {
        self.last_seen_epoch_secs = now_epoch_secs;
    }

    /// Rebuilds rolling statistics and historical plot series immediately when the user
    /// adjusts the rolling window size, keeping charts and KPI cards synchronized even while paused.
    pub fn set_rolling_window(&mut self, window: usize) {
        let clamped = window.max(3);
        let mut vol_usd_r = RollingStats::new(clamped);
        let mut log_vol_r = RollingStats::new(clamped);
        log_vol_r.set_min_sigma(MIN_VOLUME_CHANGE_SIGMA);
        let mut price_usd_r = RollingStats::new(clamped);
        let mut ret_r = RollingStats::new(clamped);
        ret_r.set_min_sigma(MIN_RETURN_SIGMA_BPS);
        let warmup = WARMUP_MIN_SAMPLES as usize;
        let ret_warmup = RETURN_WARMUP_MIN_SAMPLES as usize;
        let mut prev_p: Option<f64> = None;
        let mut prev_v: Option<f64> = None;
        let mut prev_ms: Option<i64> = None;
        let mut typical: Option<f64> = None;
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

            let step = sample_step(prev_ms, pt.sample_epoch_ms, &mut typical);
            if pt.sample_epoch_ms.is_some() {
                prev_ms = pt.sample_epoch_ms;
            }

            let mut cur_rob_v = 0.0;
            let rv_z = match prev_v {
                Some(pv) if !step.gap && pv > 0.0 && pt.volume_24h_usd > 0.0 => {
                    let d = (pt.volume_24h_usd / pv).ln() * step.scale;
                    cur_rob_v = log_vol_r.mad_zscore(d, warmup);
                    last_rob_v = cur_rob_v;
                    log_vol_r.update_winsorized_and_zscore(d, warmup, WINSORIZE_CLIP_SIGMA)
                }
                _ => 0.0,
            };
            prev_v = Some(pt.volume_24h_usd);

            let mut cur_rob_p = 0.0;
            let mut cur_raw_bps = 0.0;
            let rp_z = match prev_p {
                Some(pp) if !step.gap && pp > 1e-12 && pt.price_usd > 1e-12 => {
                    cur_raw_bps = (pt.price_usd / pp).ln() * 10_000.0;
                    let ret_bps = cur_raw_bps * step.scale;
                    cur_rob_p = ret_r.mad_zscore(ret_bps, ret_warmup);
                    last_rob_p = cur_rob_p;
                    ret_r.update_winsorized_and_zscore(ret_bps, ret_warmup, WINSORIZE_CLIP_SIGMA)
                }
                _ => 0.0,
            };
            prev_p = Some(pt.price_usd);

            pt.rolling_vol_mean = vol_usd_r.mean();
            pt.rolling_vol_std = vol_usd_r.std_dev();
            pt.rolling_price_mean = price_usd_r.mean();
            pt.rolling_price_std = price_usd_r.std_dev();
            if pt.welford_price_mean == 0.0 {
                pt.welford_price_mean = pt.rolling_price_mean;
            }
            pt.rolling_vol_z = rv_z;
            pt.rolling_price_z = rp_z;
            pt.robust_vol_z = cur_rob_v;
            pt.robust_price_z = cur_rob_p;
            pt.log_return_bps = cur_raw_bps;
            pt.gap_reset = step.gap;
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

    pub fn dominant_robust_z(&self) -> f64 {
        if self.latest_robust_price_z.abs() >= self.latest_robust_vol_z.abs() {
            self.latest_robust_price_z
        } else {
            self.latest_robust_vol_z
        }
    }

    /// Classifies the current tick into a directional price/volume regime.
    pub fn signal_regime(&self, z_threshold: f64) -> SignalRegime {
        if self.volume_welford.count() < WARMUP_MIN_SAMPLES {
            return SignalRegime::Warmup;
        }
        let pz = self.dominant_price_z();
        let vz = self.dominant_volume_z();
        let p_breach = pz.abs() >= z_threshold;
        let v_breach = vz.abs() >= z_threshold;

        match (p_breach, v_breach) {
            (true, true) if pz >= 0.0 => SignalRegime::BreakoutSurge,
            (true, true) => SignalRegime::CapitulationDump,
            (true, false) if pz >= 0.0 => SignalRegime::PriceJumpUp,
            (true, false) => SignalRegime::PriceDropDown,
            (false, true) if vz >= 0.0 => SignalRegime::VolumeBurst,
            (false, true) => SignalRegime::VolumeDryUp,
            (false, false) => {
                let watch = z_threshold * 0.72;
                if pz.abs() >= watch {
                    if pz >= 0.0 {
                        SignalRegime::WatchUp
                    } else {
                        SignalRegime::WatchDown
                    }
                } else if vz.abs() >= watch {
                    SignalRegime::WatchVolume
                } else {
                    SignalRegime::Calm
                }
            }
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
        self.prev_volume = None;
        self.prev_sample_epoch_ms = None;
        self.typical_gap_secs = None;
        self.latest_gap_reset = false;
        self.latest_volume_change_pct = 0.0;
    }

    /// Ingests a sample whose sampling instant is taken from `timestamp_utc`.
    pub fn ingest(
        &mut self,
        tick_index: u64,
        timestamp_utc: String,
        price_usd: f64,
        volume_24h_usd: f64,
        z_threshold: f64,
    ) -> TickMetricPoint {
        self.ingest_sample(
            tick_index,
            timestamp_utc,
            None,
            price_usd,
            volume_24h_usd,
            z_threshold,
        )
    }

    /// Ingests one sample. `sample_time_utc` (the upstream `last_updated`, if known) is the
    /// instant used for interval normalization and gap detection; `timestamp_utc` is the local
    /// receive time shown in charts and used when no upstream instant is given.
    pub fn ingest_sample(
        &mut self,
        tick_index: u64,
        timestamp_utc: String,
        sample_time_utc: Option<&str>,
        price_usd: f64,
        volume_24h_usd: f64,
        z_threshold: f64,
    ) -> TickMetricPoint {
        let sample_ms = sample_time_utc
            .and_then(parse_epoch_ms)
            .or_else(|| parse_epoch_ms(&timestamp_utc));
        let step = sample_step(self.prev_sample_epoch_ms, sample_ms, &mut self.typical_gap_secs);
        if sample_ms.is_some() {
            self.prev_sample_epoch_ms = sample_ms;
        }
        self.latest_gap_reset = step.gap;

        // Winsorized USD-scale baselines for chart bands and USD KPI readouts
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

        // Volume channel: interval-normalized change of ln(24h volume). The 24h figure is a
        // sliding sum, so its *level* drifts through the day; its change reacts the moment a
        // burst lands and returns to ~0 afterwards instead of alarming for hours.
        let (vol_change, welford_vol_z, rolling_vol_z, robust_vol_z) = match self.prev_volume {
            Some(pv) if !step.gap && pv > 0.0 && volume_24h_usd > 0.0 => {
                let d = (volume_24h_usd / pv).ln() * step.scale;
                let rob = self
                    .log_vol_rolling
                    .mad_zscore(d, WARMUP_MIN_SAMPLES as usize);
                let wz = self.log_vol_welford.update_winsorized_and_zscore(
                    d,
                    WARMUP_MIN_SAMPLES,
                    WINSORIZE_CLIP_SIGMA,
                );
                let rz = self.log_vol_rolling.update_winsorized_and_zscore(
                    d,
                    WARMUP_MIN_SAMPLES as usize,
                    WINSORIZE_CLIP_SIGMA,
                );
                (d, wz, rz, rob)
            }
            _ => (0.0, 0.0, 0.0, 0.0),
        };
        if volume_24h_usd.is_finite() && volume_24h_usd > 0.0 {
            self.prev_volume = Some(volume_24h_usd);
        }

        // Price channel: interval-normalized log return in bps.
        let (log_ret_bps, welford_price_z, rolling_price_z, robust_price_z) = match self.prev_price
        {
            Some(prev_p) if !step.gap && prev_p > 1e-12 && price_usd > 1e-12 => {
                let raw_bps = (price_usd / prev_p).ln() * 10_000.0;
                let ret_bps = raw_bps * step.scale;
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
                (raw_bps, wz, rz, rob_p)
            }
            _ => (0.0, 0.0, 0.0, 0.0),
        };
        if price_usd.is_finite() && price_usd > 0.0 {
            self.prev_price = Some(price_usd);
        }

        let max_abs_z = welford_vol_z
            .abs()
            .max(rolling_vol_z.abs())
            .max(welford_price_z.abs())
            .max(rolling_price_z.abs());

        self.latest_price = price_usd;
        self.latest_volume = volume_24h_usd;
        self.latest_log_return_bps = log_ret_bps;
        self.latest_volume_change_pct = vol_change * 100.0;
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
            sample_epoch_ms: sample_ms,
            welford_price_mean: self.price_welford.mean(),
            welford_price_std: self.price_welford.std_dev(),
            rolling_price_mean: self.price_rolling.mean(),
            rolling_price_std: self.price_rolling.std_dev(),
            robust_vol_z,
            robust_price_z,
            log_return_bps: log_ret_bps,
            gap_reset: step.gap,
        };

        self.plot_history.push_back(point.clone());
        if self.plot_history.len() > self.max_plot_points {
            self.plot_history.pop_front();
        }
        point
    }
}

/// Removes trackers not seen in a feed for more than `stale_secs`, then keeps at most `max`
/// (most recently seen first). Order of the survivors is preserved. Returns the removed count.
pub fn prune_stale_trackers(
    trackers: &mut Vec<AssetAnomalyTracker>,
    now_epoch_secs: i64,
    stale_secs: i64,
    max: usize,
) -> usize {
    let before = trackers.len();
    trackers.retain(|t| now_epoch_secs - t.last_seen_epoch_secs <= stale_secs);
    if trackers.len() > max {
        let mut seen: Vec<i64> = trackers.iter().map(|t| t.last_seen_epoch_secs).collect();
        seen.sort_unstable_by(|a, b| b.cmp(a));
        let cutoff = seen[max - 1];
        let mut kept_at_cutoff = seen[..max].iter().filter(|&&s| s == cutoff).count();
        trackers.retain(|t| {
            if t.last_seen_epoch_secs > cutoff {
                true
            } else if t.last_seen_epoch_secs == cutoff && kept_at_cutoff > 0 {
                kept_at_cutoff -= 1;
                true
            } else {
                false
            }
        });
    }
    before - trackers.len()
}

fn parse_epoch_ms(ts: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(ts.trim())
        .ok()
        .map(|d| d.timestamp_millis())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SampleStep {
    /// Multiplier `sqrt(REFERENCE_INTERVAL_SECS / dt)`; 1.0 when the interval is unknown.
    pub scale: f64,
    /// True when the interval is a continuity gap (skip return / volume-change Z).
    pub gap: bool,
}

/// Classifies the interval between two sampling instants and updates the smoothed typical
/// interval. Unknown or non-increasing instants yield `scale = 1, gap = false`.
pub fn sample_step(prev_ms: Option<i64>, cur_ms: Option<i64>, typical: &mut Option<f64>) -> SampleStep {
    let dt = match (prev_ms, cur_ms) {
        (Some(a), Some(b)) if b > a => (b - a) as f64 / 1000.0,
        _ => {
            return SampleStep {
                scale: 1.0,
                gap: false,
            }
        }
    };
    let gap = typical.is_some_and(|t| dt > (GAP_FACTOR * t).max(MIN_GAP_SECS));
    // Track the cadence even across gaps so a deliberately longer poll interval is learned
    // after one skipped sample instead of being flagged forever.
    *typical = Some(match *typical {
        Some(t) => 0.8 * t + 0.2 * dt,
        None => dt,
    });
    SampleStep {
        scale: (REFERENCE_INTERVAL_SECS / dt).sqrt(),
        gap,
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
        // Massive 12x outlier glitch on tick 16, reverting on tick 17
        let first_spike = tr.ingest(16, "2026-12-05T00:01:00Z".into(), 210.2, 60_000_000_000.0, 2.5);
        assert!(first_spike.max_abs_z > 10.0);
        let revert = tr.ingest(17, "2026-12-05T00:02:00Z".into(), 210.2, 5_000_000_000.0, 2.5);
        assert!(revert.welford_vol_z < -10.0, "glitch reversal is a large negative change");

        // Moderate +25% genuine follow-up volume jump must STILL exceed 2.5 sigma
        let second_spike = tr.ingest(18, "2026-12-05T00:03:00Z".into(), 210.2, 6_250_000_000.0, 2.5);
        assert!(
            second_spike.welford_vol_z > 2.5 && second_spike.rolling_vol_z > 2.5,
            "Follow-up anomaly must not be masked by prior outlier: w={}, r={}",
            second_spike.welford_vol_z,
            second_spike.rolling_vol_z
        );
    }

    fn minute_ts(minute: u64) -> String {
        let base = chrono::DateTime::parse_from_rfc3339("2026-12-05T00:00:00Z").unwrap();
        (base + chrono::Duration::minutes(minute as i64)).to_rfc3339()
    }

    fn jitter_price(i: u64) -> f64 {
        96_000.0 * (1.0 + if i.is_multiple_of(2) { 0.0004 } else { -0.0004 })
    }

    #[test]
    fn test_gap_after_pause_or_restart_does_not_fake_a_price_anomaly() {
        let mut tr = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 20);
        for i in 0..30 {
            tr.ingest(i, minute_ts(i), jitter_price(i), 40e9 * (1.0 + (i % 3) as f64 * 0.001), 2.5);
        }
        // 3 hours later (paused / minimized / restarted) the price is 3% lower:
        // a 3-hour move must not be scored against 1-minute return volatility.
        let after_gap = tr.ingest(31, minute_ts(30 + 180), 96_000.0 * 0.97, 40e9, 2.5);
        assert!(tr.latest_gap_reset, "a 3h interval must be classified as a gap");
        assert_eq!(after_gap.welford_price_z, 0.0);
        assert_eq!(after_gap.rolling_price_z, 0.0);
        assert_eq!(after_gap.welford_vol_z, 0.0);

        // The next regular sample resumes scoring from the post-gap level.
        let resumed = tr.ingest(32, minute_ts(30 + 181), 96_000.0 * 0.97 * 1.0004, 40e9, 2.5);
        assert!(!tr.latest_gap_reset);
        assert!(resumed.welford_price_z.abs() < 2.5, "z={}", resumed.welford_price_z);

        // Same tracker survives a serde round-trip (warm start) with its gap state intact.
        let json = serde_json::to_string(&tr).unwrap();
        let mut restored: AssetAnomalyTracker = serde_json::from_str(&json).unwrap();
        restored.migrate_after_load();
        let next_day = restored.ingest(33, minute_ts(30 + 181 + 600), 90_000.0, 40e9, 2.5);
        assert!(restored.latest_gap_reset);
        assert_eq!(next_day.max_abs_z, 0.0);
    }

    #[test]
    fn test_returns_are_normalized_to_the_reference_interval() {
        // Same 20 bps move: over 1 minute it is 20 bps/√min, over 4 minutes only 10 bps/√min.
        let mut a = AssetAnomalyTracker::new("X".into(), "X".into(), "S".into(), 10);
        a.ingest(0, minute_ts(0), 100.0, 1e9, 2.5);
        a.ingest(1, minute_ts(1), 100.0 * (20.0_f64 / 10_000.0).exp(), 1e9, 2.5);
        let mut b = AssetAnomalyTracker::new("X".into(), "X".into(), "S".into(), 10);
        b.ingest(0, minute_ts(0), 100.0, 1e9, 2.5);
        b.ingest(1, minute_ts(4), 100.0 * (20.0_f64 / 10_000.0).exp(), 1e9, 2.5);
        assert!((a.return_welford.mean() - 20.0).abs() < 1e-6);
        assert!((b.return_welford.mean() - 10.0).abs() < 1e-6);
        // the displayed return stays the raw move
        assert!((b.latest_log_return_bps - 20.0).abs() < 1e-6);
    }

    #[test]
    fn test_level_shift_reseeds_baseline_instead_of_alarming_forever() {
        let mut w = WelfordStats::with_memory_cap(LONG_MEMORY_SAMPLES);
        for i in 0..200 {
            w.update_winsorized_and_zscore(100.0 + (i % 3) as f64 - 1.0, 5, WINSORIZE_CLIP_SIGMA);
        }
        let mut zs = Vec::new();
        for i in 0..20 {
            zs.push(w.update_winsorized_and_zscore(150.0 + (i % 3) as f64 - 1.0, 5, WINSORIZE_CLIP_SIGMA));
        }
        assert!(zs[0] > 10.0, "the shift itself is anomalous: {}", zs[0]);
        let tail_max = zs[REGIME_SHIFT_STREAK + 1..].iter().fold(0.0_f64, |m, z| m.max(z.abs()));
        assert!(tail_max < 2.5, "baseline must adopt the new level, tail max |z|={tail_max}");

        let mut r = RollingStats::new(20);
        for i in 0..40 {
            r.update_winsorized_and_zscore(100.0 + (i % 3) as f64 - 1.0, 5, WINSORIZE_CLIP_SIGMA);
        }
        let mut rz = Vec::new();
        for i in 0..20 {
            rz.push(r.update_winsorized_and_zscore(150.0 + (i % 3) as f64 - 1.0, 5, WINSORIZE_CLIP_SIGMA));
        }
        let r_tail = rz[REGIME_SHIFT_STREAK + 1..].iter().fold(0.0_f64, |m, z| m.max(z.abs()));
        assert!(r_tail < 2.5, "rolling tail max |z|={r_tail}");
    }

    #[test]
    fn test_alternating_glitches_do_not_trigger_a_regime_reseed() {
        let mut w = WelfordStats::new();
        for i in 0..50 {
            w.update_winsorized_and_zscore(100.0 + (i % 3) as f64 - 1.0, 5, WINSORIZE_CLIP_SIGMA);
        }
        for k in 0..10 {
            let v = if k % 2 == 0 { 200.0 } else { 0.0 };
            w.update_winsorized_and_zscore(v, 5, WINSORIZE_CLIP_SIGMA);
        }
        assert!((w.mean() - 100.0).abs() < 5.0, "mean={}", w.mean());
    }

    #[test]
    fn test_memory_cap_forgets_old_regime() {
        let mut w = WelfordStats::with_memory_cap(50);
        for _ in 0..1_000 {
            w.update(10.0);
        }
        for _ in 0..300 {
            w.update(20.0);
        }
        assert_eq!(w.count(), 50);
        assert!(w.mean() > 19.9, "bounded memory must track the new level: {}", w.mean());

        let mut unbounded = WelfordStats::new();
        for _ in 0..1_000 {
            unbounded.update(10.0);
        }
        for _ in 0..300 {
            unbounded.update(20.0);
        }
        assert!(unbounded.mean() < 12.5);
    }

    #[test]
    fn test_prune_drops_stale_trackers_and_caps_count() {
        let mk = |sym: &str, seen: i64| {
            let mut t = AssetAnomalyTracker::new(sym.into(), sym.into(), "DEX".into(), 10);
            t.mark_seen(seen);
            t
        };
        let now = 1_000_000;
        let mut v = vec![
            mk("A", now),
            mk("OLD", now - 7 * 3600),
            mk("B", now - 60),
            mk("LEGACY", 0),
            mk("C", now - 120),
        ];
        assert_eq!(prune_stale_trackers(&mut v, now, 6 * 3600, 64), 2);
        let syms: Vec<_> = v.iter().map(|t| t.symbol.as_str()).collect();
        assert_eq!(syms, ["A", "B", "C"], "order of survivors is preserved");

        assert_eq!(prune_stale_trackers(&mut v, now, 6 * 3600, 2), 1);
        let syms: Vec<_> = v.iter().map(|t| t.symbol.as_str()).collect();
        assert_eq!(syms, ["A", "B"], "cap keeps the most recently seen");
    }

    #[test]
    fn test_migrate_resets_level_based_volume_baselines_from_v1_snapshots() {
        let mut tr = AssetAnomalyTracker::new("ETH".into(), "Ethereum".into(), "CMC Spot".into(), 10);
        for i in 0..12 {
            tr.ingest(i, minute_ts(i), 3_000.0, 20e9, 2.5);
        }
        let mut v: serde_json::Value = serde_json::to_value(&tr).unwrap();
        v["stats_version"] = serde_json::json!(1);
        // v1 stored ln(volume) levels (~23.7) in the volume baseline
        v["log_vol_welford"]["mean"] = serde_json::json!(23.7);
        let mut old: AssetAnomalyTracker = serde_json::from_value(v).unwrap();
        old.migrate_after_load();
        assert_eq!(old.stats_version, TRACKER_STATS_VERSION);
        assert_eq!(old.log_vol_welford.count(), 0);
        assert_eq!(old.log_vol_welford.memory_cap(), LONG_MEMORY_SAMPLES);
        assert!(old.prev_price.is_none());
        assert_eq!(old.volume_welford.count(), 12, "USD-level chart bands are kept");
    }

    /// LEO-like coin: its 24h volume drifts by ~0.003 % per minute, so the sample std of the
    /// volume channel is ~1e-5. Before the floor, a routine 0.1 % move scored ~100 sigma.
    #[test]
    fn test_quiet_volume_baseline_does_not_turn_routine_change_into_extreme_z() {
        let mut tr = AssetAnomalyTracker::new("LEO".into(), "UNUS SED LEO".into(), "CMC Spot".into(), 20);
        let mut vol = 1_222_000.0;
        for i in 0..30 {
            vol *= if i % 2 == 0 { 1.000_03 } else { 0.999_98 };
            tr.ingest(i, minute_ts(i), 8.63, vol, 2.5);
        }
        let pt = tr.ingest(30, minute_ts(30), 8.63, vol * 1.001, 2.5);
        assert!(pt.welford_vol_z.abs() < 2.0, "welford vol z {}", pt.welford_vol_z);
        assert!(pt.rolling_vol_z.abs() < 2.0, "rolling vol z {}", pt.rolling_vol_z);
        assert!(pt.robust_vol_z.abs() < 2.0, "robust vol z {}", pt.robust_vol_z);
        // A genuine burst (24h volume +2 % within a minute) still stands out.
        let burst = tr.ingest(31, minute_ts(31), 8.63, vol * 1.001 * 1.02, 2.5);
        assert!(burst.max_abs_z >= 10.0, "burst z {}", burst.max_abs_z);
    }

    #[test]
    fn test_pegged_price_one_bp_tick_is_not_an_anomaly() {
        let mut tr = AssetAnomalyTracker::new("USDT".into(), "Tether".into(), "CMC Spot".into(), 20);
        // The peg jitters by ~0.1 bp per minute, so the sample std is ~0.1 bp.
        for i in 0..30 {
            let p = if i % 2 == 0 { 1.0 } else { 1.000_01 };
            tr.ingest(i, minute_ts(i), p, 90e9, 2.5);
        }
        let pt = tr.ingest(30, minute_ts(30), 1.000_11, 90e9, 2.5);
        assert!(pt.max_abs_z < 2.5, "1 bp move on a jittering peg scored {}", pt.max_abs_z);
        let depeg = tr.ingest(31, minute_ts(31), 0.997, 90e9, 2.5);
        assert!(depeg.max_abs_z >= 10.0, "30 bp depeg z {}", depeg.max_abs_z);
    }

    #[test]
    fn test_sigma_floors_survive_snapshot_reload_reset_and_window_change() {
        let mut tr = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 10);
        for i in 0..8 {
            tr.ingest(i, minute_ts(i), 40_000.0 + i as f64, 100e9, 2.5);
        }
        // Snapshots written before the floor existed have no `min_sigma` field.
        let mut v: serde_json::Value = serde_json::to_value(&tr).unwrap();
        for k in ["log_vol_welford", "log_vol_rolling", "return_welford", "return_rolling"] {
            v[k].as_object_mut().unwrap().remove("min_sigma");
        }
        let mut old: AssetAnomalyTracker = serde_json::from_value(v).unwrap();
        assert_eq!(old.log_vol_welford.min_sigma(), 0.0);
        old.migrate_after_load();
        assert_eq!(old.log_vol_welford.min_sigma(), MIN_VOLUME_CHANGE_SIGMA);
        assert_eq!(old.log_vol_rolling.min_sigma(), MIN_VOLUME_CHANGE_SIGMA);
        assert_eq!(old.return_welford.min_sigma(), MIN_RETURN_SIGMA_BPS);
        assert_eq!(old.return_rolling.min_sigma(), MIN_RETURN_SIGMA_BPS);
        old.set_rolling_window(15);
        assert_eq!(old.log_vol_rolling.min_sigma(), MIN_VOLUME_CHANGE_SIGMA);
        assert_eq!(old.return_rolling.min_sigma(), MIN_RETURN_SIGMA_BPS);
        old.log_vol_welford.reset();
        assert_eq!(old.log_vol_welford.min_sigma(), MIN_VOLUME_CHANGE_SIGMA);
    }

    #[test]
    fn test_welford_regime_reseed_keeps_sigma_floor() {
        let mut w = WelfordStats::new();
        w.set_min_sigma(0.5);
        for _ in 0..10 {
            w.update_winsorized_and_zscore(0.0, 5, WINSORIZE_CLIP_SIGMA);
        }
        for _ in 0..REGIME_SHIFT_STREAK {
            w.update_winsorized_and_zscore(100.0, 5, WINSORIZE_CLIP_SIGMA);
        }
        assert_eq!(w.min_sigma(), 0.5);
    }

    #[test]
    fn test_signal_regime_and_market_breadth_and_mad_point_series() {
        let mut btc = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 12);
        let mut eth = AssetAnomalyTracker::new("ETH".into(), "Ethereum".into(), "CMC Spot".into(), 12);
        for i in 0..10 {
            btc.ingest(i, minute_ts(i), jitter_price(i), 40e9 * (1.0 + (i % 3) as f64 * 0.002), 2.5);
            eth.ingest(i, minute_ts(i), 3_200.0 * (1.0 + (i % 2) as f64 * 0.0005), 18e9, 2.5);
        }
        assert_eq!(btc.signal_regime(2.5), SignalRegime::Calm);
        let surge_pt = btc.ingest(11, minute_ts(11), 96_000.0 * 1.032, 68e9, 2.5);
        assert_eq!(btc.signal_regime(2.5), SignalRegime::BreakoutSurge);
        assert!(surge_pt.rolling_price_mean > 0.0);
        assert!(surge_pt.robust_price_z > 2.5);
        btc.latest_change_1h = 3.2;
        eth.latest_change_1h = -0.4;

        let breadth = MarketBreadthSummary::compute(&[btc, eth], 2.5);
        assert_eq!(breadth.total, 2);
        assert_eq!(breadth.advancing, 1);
        assert_eq!(breadth.declining, 1);
        assert_eq!(breadth.bullish_anomalies, 1);
    }
}
