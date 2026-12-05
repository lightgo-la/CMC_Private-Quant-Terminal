//! CMC credit budget: stretches the poll intervals so the remaining monthly credits last until
//! the quota resets, instead of letting a fixed fast interval exhaust the plan in hours.
//!
//! Reference numbers (Basic plan observed 2026-12-05): 15,000 credits/month. A tick poll costs
//! 3 credits (listings + 2 DEX calls) and a liquidity refresh 6 credits (quotes + 5 DEX calls),
//! so the old 15 s default burned ~720 credits/hour and emptied the month in ~20 hours.

use chrono::{DateTime, Datelike, TimeZone, Utc};

/// CMC refreshes `listings/latest` every 60 s; polling faster only re-reads the same snapshot.
pub const MIN_INTERVAL_SECS: f64 = 60.0;
pub const MAX_USER_INTERVAL_SECS: f64 = 3_600.0;
/// Upper bound for a budget-stretched interval (one poll per day).
pub const MAX_STRETCHED_INTERVAL_SECS: f64 = 86_400.0;
pub const DEFAULT_TICK_CREDITS: f64 = 3.0;
pub const DEFAULT_LIQUIDITY_CREDITS: f64 = 6.0;
pub const DEFAULT_TICK_INTERVAL_SECS: f64 = 300.0;
pub const DEFAULT_LIQUIDITY_INTERVAL_SECS: f64 = 900.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BudgetInput {
    pub credits_left: u64,
    pub credit_limit_monthly: u64,
    pub secs_until_reset: f64,
    /// Measured credits per tick poll.
    pub tick_cost: f64,
    /// User-chosen tick interval (floor; the budget may only lengthen it).
    pub tick_interval_secs: f64,
    pub liquidity_cost: f64,
    /// `None` when liquidity auto-refresh is off.
    pub liquidity_interval_secs: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BudgetPlan {
    pub tick_interval_secs: f64,
    pub liquidity_interval_secs: Option<f64>,
    /// Factor (>= 1) applied to the user intervals to stay within budget.
    pub stretch: f64,
    /// Credits are at or below the reserve: automatic polling must stop.
    pub exhausted: bool,
    pub projected_credits_per_hour: f64,
    pub reserve_credits: u64,
}

impl BudgetPlan {
    /// Plan used before `/v1/key/info` has answered: user intervals, no stretch.
    pub fn unbudgeted(tick_interval_secs: f64, liquidity_interval_secs: Option<f64>) -> Self {
        let tick = clamp_user_interval(tick_interval_secs);
        let liq = liquidity_interval_secs.map(clamp_user_interval);
        Self {
            tick_interval_secs: tick,
            liquidity_interval_secs: liq,
            stretch: 1.0,
            exhausted: false,
            projected_credits_per_hour: burn_per_hour(
                DEFAULT_TICK_CREDITS,
                tick,
                DEFAULT_LIQUIDITY_CREDITS,
                liq,
            ),
            reserve_credits: 0,
        }
    }
}

pub fn clamp_user_interval(secs: f64) -> f64 {
    if secs.is_finite() {
        secs.clamp(MIN_INTERVAL_SECS, MAX_USER_INTERVAL_SECS)
    } else {
        DEFAULT_TICK_INTERVAL_SECS
    }
}

/// Credits kept untouched for manual refreshes and the rest of the month: 1% of the plan, min 50.
pub fn reserve_credits(credit_limit_monthly: u64) -> u64 {
    (credit_limit_monthly / 100).max(50)
}

fn burn_per_hour(tick_cost: f64, tick: f64, liq_cost: f64, liq: Option<f64>) -> f64 {
    3_600.0 * (tick_cost / tick + liq.map(|l| liq_cost / l).unwrap_or(0.0))
}

pub fn plan_intervals(input: BudgetInput) -> BudgetPlan {
    let tick = clamp_user_interval(input.tick_interval_secs);
    let liq = input.liquidity_interval_secs.map(clamp_user_interval);
    let tick_cost = sane_cost(input.tick_cost, DEFAULT_TICK_CREDITS);
    let liq_cost = sane_cost(input.liquidity_cost, DEFAULT_LIQUIDITY_CREDITS);
    let reserve = reserve_credits(input.credit_limit_monthly);

    if input.credits_left <= reserve {
        return BudgetPlan {
            tick_interval_secs: tick,
            liquidity_interval_secs: liq,
            stretch: f64::INFINITY,
            exhausted: true,
            projected_credits_per_hour: 0.0,
            reserve_credits: reserve,
        };
    }

    let burn_per_sec = tick_cost / tick + liq.map(|l| liq_cost / l).unwrap_or(0.0);
    let spendable = (input.credits_left - reserve) as f64;
    let allowed_per_sec = spendable / input.secs_until_reset.max(3_600.0);
    let stretch = if burn_per_sec > allowed_per_sec {
        burn_per_sec / allowed_per_sec
    } else {
        1.0
    };
    let tick_eff = (tick * stretch).min(MAX_STRETCHED_INTERVAL_SECS);
    let liq_eff = liq.map(|l| (l * stretch).min(MAX_STRETCHED_INTERVAL_SECS));
    BudgetPlan {
        tick_interval_secs: tick_eff,
        liquidity_interval_secs: liq_eff,
        stretch,
        exhausted: false,
        projected_credits_per_hour: burn_per_hour(tick_cost, tick_eff, liq_cost, liq_eff),
        reserve_credits: reserve,
    }
}

fn sane_cost(c: f64, fallback: f64) -> f64 {
    if c.is_finite() && c > 0.0 {
        c
    } else {
        fallback
    }
}

/// Seconds until the monthly quota resets: the CMC-reported instant when valid, otherwise the
/// start of the next UTC month.
pub fn secs_until_reset(reset_utc: Option<&str>, now: DateTime<Utc>) -> f64 {
    if let Some(ts) = reset_utc {
        if let Ok(reset) = DateTime::parse_from_rfc3339(ts.trim()) {
            let secs = (reset.with_timezone(&Utc) - now).num_seconds();
            if secs > 0 {
                return secs as f64;
            }
        }
    }
    let (y, m) = if now.month() == 12 {
        (now.year() + 1, 1)
    } else {
        (now.year(), now.month() + 1)
    };
    Utc.with_ymd_and_hms(y, m, 1, 0, 0, 0)
        .single()
        .map(|next| (next - now).num_seconds().max(3_600) as f64)
        .unwrap_or(30.0 * 86_400.0)
}

/// Exponential moving average of measured per-fetch credit cost.
pub fn update_cost_estimate(prev: f64, measured: u64) -> f64 {
    if measured == 0 {
        prev
    } else {
        0.7 * prev + 0.3 * measured as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(credits_left: u64, days_left: f64, tick: f64, liq: Option<f64>) -> BudgetInput {
        BudgetInput {
            credits_left,
            credit_limit_monthly: 15_000,
            secs_until_reset: days_left * 86_400.0,
            tick_cost: 3.0,
            tick_interval_secs: tick,
            liquidity_cost: 7.0,
            liquidity_interval_secs: liq,
        }
    }

    #[test]
    fn old_15s_default_is_stretched_to_fit_the_month() {
        // The pre-fix default (15 s, clamped to the 60 s floor) on the observed plan state.
        let plan = plan_intervals(input(14_745, 26.75, 15.0, Some(60.0)));
        assert!(!plan.exhausted);
        assert!(plan.stretch > 1.0);
        let hours = 26.75 * 24.0;
        let projected_total = plan.projected_credits_per_hour * hours;
        let spendable = (14_745 - reserve_credits(15_000)) as f64;
        assert!(
            projected_total <= spendable * 1.0001,
            "projected {projected_total} must fit spendable {spendable}"
        );
        assert!(plan.tick_interval_secs >= 60.0);
    }

    #[test]
    fn affordable_intervals_are_not_stretched() {
        // 3 credits / 10 min = 18 cr/h -> ~11.6k over 26.75 days < 14.6k spendable
        let plan = plan_intervals(input(14_745, 26.75, 600.0, None));
        assert_eq!(plan.stretch, 1.0);
        assert_eq!(plan.tick_interval_secs, 600.0);
    }

    #[test]
    fn interval_never_drops_below_cmc_refresh_cadence() {
        let plan = plan_intervals(input(1_000_000, 1.0, 5.0, None));
        // literal on purpose: CMC listings refresh every 60 s
        assert_eq!(plan.tick_interval_secs, 60.0);
    }

    #[test]
    fn reserve_reached_means_exhausted() {
        let plan = plan_intervals(input(150, 10.0, 300.0, Some(900.0)));
        assert!(plan.exhausted);
    }

    #[test]
    fn reset_falls_back_to_next_utc_month() {
        let now = Utc.with_ymd_and_hms(2026, 12, 5, 6, 0, 0).unwrap();
        let s = secs_until_reset(None, now);
        let expected = (Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap() - now).num_seconds();
        assert_eq!(s, expected as f64);
        let s2 = secs_until_reset(Some("2027-01-01T00:00:00.000Z"), now);
        assert_eq!(s2, expected as f64);
    }

    #[test]
    fn cost_estimate_tracks_measured_credits() {
        let mut c = DEFAULT_LIQUIDITY_CREDITS;
        for _ in 0..20 {
            c = update_cost_estimate(c, 9);
        }
        assert!((c - 9.0).abs() < 0.01);
        assert_eq!(update_cost_estimate(4.0, 0), 4.0);
    }
}
