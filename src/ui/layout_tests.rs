//! Headless layout regression tests: every workspace tab is rendered with realistic data at
//! window widths from the minimum (1140 px inner) to ultra-wide and portrait, and must not lay
//! anything out beyond the width it was given. Before the resize fixes, rows of Frame-based
//! chips, right-aligned button groups and non-wrapping segmented controls pushed cards past the
//! window edge (content clipped, cards drawn over each other).

use crate::alerts::{AlertChannelsConfig, AlertDeliveryRecord, AnomalyAlertRule, ChannelKind, CustomAlertRule, LiquidityAlertRule};
use crate::data::credit_budget::BudgetPlan;
use crate::data::models::AnomalyEvent;
use crate::mcp::BridgeBindState;
use crate::stats::liquidity::{analyze_asset_liquidity, AssetLiquidityReport, MarketQuote, MarketType};
use crate::stats::online::AssetAnomalyTracker;
use crate::ui::anomaly_tab::{
    render_anomaly_tab, tracker_comparison_key, AnomalyChartView, AnomalyViewContext, MultiZMetric,
    WatchlistFilter, WatchlistSortState,
};
use crate::ui::liquidity_tab::{render_liquidity_tab, BoxPlotViewMode, LiquiditySortState, LiquidityViewContext};
use crate::ui::mcp_settings_tab::{render_mcp_settings_tab, HubViewContext};
use crate::ui::theme::{apply_terminal_theme, TerminalTheme};
use egui::{Pos2, Rect, Vec2};
use std::collections::{HashMap, VecDeque};
use std::time::Instant;

/// Central-panel widths: window widths 1140 (minimum), 1366, 1600, 1920, 2560 and a portrait
/// 1300 px window, minus the 240 px navigation rail and the panel margins.
const CONTENT_WIDTHS: [f32; 6] = [868.0, 1094.0, 1328.0, 1648.0, 2288.0, 1028.0];

fn trackers() -> Vec<AssetAnomalyTracker> {
    let names = [
        ("BTC", "Bitcoin", "CMC Spot"),
        ("ETH", "Ethereum", "CMC Spot"),
        ("USDC/WETH [e6d8]", "USDC/WETH (ethereum)", "DEX uniswap-v3 · ethereum"),
        ("Fartcoin/wSOL [5iiw]", "Fartcoin/wSOL (solana)", "DEX raydium · solana"),
    ];
    names
        .iter()
        .enumerate()
        .map(|(k, (sym, name, src))| {
            let mut tr = AssetAnomalyTracker::new((*sym).into(), (*name).into(), (*src).into(), 20);
            for i in 0..30u64 {
                let ts = format!("2026-12-05T{:02}:{:02}:00Z", i / 60, i % 60);
                let p = 100.0 * (k as f64 + 1.0) * (1.0 + 0.001 * ((i % 5) as f64 - 2.0));
                tr.ingest(i, ts, p, 1e9 * (1.0 + 0.01 * (i % 3) as f64), 2.5);
            }
            tr.latest_change_24h = -12.25;
            tr
        })
        .collect()
}

fn reports() -> Vec<AssetLiquidityReport> {
    ["PAXG", "XAUT", "USDY", "ONDO", "ETH", "BTC", "SOL", "USDC"]
        .iter()
        .enumerate()
        .map(|(k, sym)| {
            let base = 10.0 * (k as f64 + 1.0);
            let mut quotes: Vec<MarketQuote> = ["Binance", "Bybit", "OKX", "Kraken", "uniswap-v3 (ed42)", "uniswap-v3 (66dd)"]
                .iter()
                .enumerate()
                .map(|(i, ex)| MarketQuote {
                    exchange: (*ex).into(),
                    chain: if i < 4 { "CEX".into() } else { "ethereum".into() },
                    pair: format!("{sym}/USDT"),
                    market_type: if i < 4 { MarketType::Cex } else { MarketType::Dex },
                    price_usd: base * (1.0 + 0.002 * i as f64),
                    volume_24h_usd: 1e7 / (i as f64 + 1.0),
                    aggregate: false,
                })
                .collect();
            quotes.push(MarketQuote {
                exchange: "Other Global CEXs".into(),
                chain: "CEX".into(),
                pair: format!("{sym}/USD (CEX Residual)"),
                market_type: MarketType::Cex,
                price_usd: base,
                volume_24h_usd: 2e8,
                aggregate: true,
            });
            let prev = analyze_asset_liquidity(
                (*sym).into(),
                format!("{sym} Token"),
                "RWA · Tokenized Gold".into(),
                &quotes,
            );
            quotes[0].price_usd *= 1.0012;
            let mut rep = analyze_asset_liquidity(
                (*sym).into(),
                format!("{sym} Token"),
                if *sym == "USDC" {
                    "Stablecoin · USD Peg".into()
                } else {
                    "RWA · Tokenized Gold".into()
                },
                &quotes,
            );
            rep.record_delta_from(Some(&prev));
            rep
        })
        .collect()
}

fn sample_anomalies() -> VecDeque<AnomalyEvent> {
    vec![
        AnomalyEvent {
            id: 1,
            timestamp_utc: "2026-12-05T07:10:00Z".into(),
            symbol: "BTC".into(),
            name: "Bitcoin".into(),
            source: "CMC Spot".into(),
            price_usd: 100.2,
            volume_24h_usd: 1.5e9,
            welford_vol_z: 3.1,
            rolling_vol_z: 2.9,
            welford_price_z: 2.8,
            rolling_price_z: 3.2,
            max_abs_z: 3.2,
            volume_vs_mean_ratio: 2.1,
            trigger_reason: "Simultaneous volume & return spike (Vol & Return Z breach)".into(),
        },
        AnomalyEvent {
            id: 2,
            timestamp_utc: "2026-12-05T07:12:00Z".into(),
            symbol: "ETH".into(),
            name: "Ethereum".into(),
            source: "CMC Spot".into(),
            price_usd: 198.4,
            volume_24h_usd: 1.1e9,
            welford_vol_z: 1.4,
            rolling_vol_z: 1.2,
            welford_price_z: -2.9,
            rolling_price_z: -3.1,
            max_abs_z: 3.1,
            volume_vs_mean_ratio: 1.3,
            trigger_reason: "Return volatility anomaly (Log-Return Z breach)".into(),
        },
    ]
    .into()
}

/// Renders `f` in a central panel of `width` for a few frames (helpers remember sizes across
/// frames) and returns (used width, available width) of the last frame.
fn measure_themed(
    width: f32,
    height: f32,
    theme: TerminalTheme,
    mut f: impl FnMut(&mut egui::Ui),
) -> (f32, f32) {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    apply_terminal_theme(&ctx, theme);
    let mut out = (0.0, 0.0);
    let mut offenders: Vec<String> = Vec::new();
    for _ in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
            ..Default::default()
        };
        let full = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let avail = ui.max_rect();
                    f(ui);
                    let used = ui.min_rect();
                    out = (used.right() - avail.left(), avail.width());
                });
        });
        offenders.clear();
        if let Some(update) = &full.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if let Some(b) = node.bounds() {
                    if b.x1 > f64::from(width) + 1.0 && b.x1 - b.x0 < f64::from(width) {
                        let label = node.label().or(node.value()).unwrap_or("");
                        offenders.push(format!(
                            "{:?} x={:.0}..{:.0} y={:.0} {label:?}",
                            node.role(),
                            b.x0,
                            b.x1,
                            b.y0
                        ));
                    }
                }
            }
        }
    }
    if out.0 > out.1 + 1.0 {
        eprintln!("OVERFLOW width {width}:
  {}", offenders.join("
  "));
    }
    out
}

fn assert_fits(tab: &str, width: f32, (used, avail): (f32, f32)) {
    assert!(
        used <= avail + 1.0,
        "{tab} at content width {width}: laid out {used:.0} px into {avail:.0} px"
    );
}

fn measure(width: f32, height: f32, f: impl FnMut(&mut egui::Ui)) -> (f32, f32) {
    measure_themed(width, height, TerminalTheme::IceAzureLight, f)
}

#[test]
fn liquidity_tab_fits_every_window_width() {
    let reports = reports();
    let trackers = trackers();
    for &w in &CONTENT_WIDTHS {
        for (full_width, drawer) in [(false, false), (true, true)] {
            let mut sel = 0usize;
            let mut mode = BoxPlotViewMode::AllAssetsDeviationBps;
            let mut compared: Vec<String> = Vec::new();
            let mut fw = full_width;
            let mut sort = LiquiditySortState::default();
            let mut rule = LiquidityAlertRule::default();
            let channels = AlertChannelsConfig::default();
            let mut show_drawer = drawer;
            let m = measure(w, 900.0, |ui| {
                render_liquidity_tab(
                    ui,
                    LiquidityViewContext {
                        has_api_key: true,
                        in_flight_rwa: false,
                        reports: &reports,
                        trackers: &trackers,
                        z_threshold: 2.5,
                        selected_idx: &mut sel,
                        boxplot_mode: &mut mode,
                        compared_assets: &mut compared,
                        full_width_chart: &mut fw,
                        sort_state: &mut sort,
                        alert_rule: &mut rule,
                        channels: &channels,
                        show_alert_drawer: &mut show_drawer,
                    },
                );
            });
            assert_fits("liquidity", w, m);
        }
    }
}

#[test]
fn anomaly_tab_fits_every_window_width() {
    let trackers = trackers();
    let reports = reports();
    let global = crate::data::models::GlobalMarketSnapshot {
        total_market_cap_usd: 1.59e12,
        market_cap_change_24h_pct: -14.5,
        btc_dominance_pct: 54.2,
        stablecoin_market_cap_usd: 2.64e11,
        ..Default::default()
    };
    let anomalies = sample_anomalies();
    let mut custom_rule = CustomAlertRule::new(1);
    custom_rule.symbol_filter = "BTC".into();
    custom_rule.metric = crate::alerts::CustomMetric::PriceUsd;
    custom_rule.threshold = 101.5;
    let custom_rules = vec![custom_rule];
    let mut flashes: HashMap<String, (Instant, i8)> = HashMap::new();
    flashes.insert(tracker_comparison_key(&trackers[0]), (Instant::now(), 1));

    for &w in &CONTENT_WIDTHS {
        for (view, drawer) in [
            (AnomalyChartView::Dual, false),
            (AnomalyChartView::MarketHeatmap, false),
            (AnomalyChartView::MultiAssetZScore, true),
            (AnomalyChartView::CrossSectionalQuadrant, false),
            (AnomalyChartView::SingleFocus, false),
        ] {
            let mut sel = 0usize;
            let mut z = 2.5;
            let mut win = 20usize;
            let mut filter = WatchlistFilter::All;
            let mut chart = view;
            let mut metric = MultiZMetric::DominantSignedZ;
            let mut compared: Vec<String> = Vec::new();
            let mut pin = true;
            let mut sort = WatchlistSortState::default();
            let mut q = String::new();
            let mut rule = AnomalyAlertRule::default();
            let channels = AlertChannelsConfig::default();
            let mut show_drawer = drawer;
            let m = measure(w, 900.0, |ui| {
                render_anomaly_tab(
                    ui,
                    AnomalyViewContext {
                        has_api_key: true,
                        in_flight_ticks: false,
                        trackers: &trackers,
                        selected_idx: &mut sel,
                        z_threshold: &mut z,
                        rolling_window: &mut win,
                        filter_mode: &mut filter,
                        chart_view: &mut chart,
                        multi_z_metric: &mut metric,
                        compared_keys: &mut compared,
                        pin_selected_in_compare: &mut pin,
                        sort_state: &mut sort,
                        search_query: &mut q,
                        total_anomalies: anomalies.len(),
                        anomalies: &anomalies,
                        liquidity_reports: &reports,
                        global_metrics: Some(&global),
                        custom_rules: &custom_rules,
                        tick_flashes: &flashes,
                        cached_mcp_json: "{}",
                        alert_rule: &mut rule,
                        channels: &channels,
                        show_alert_drawer: &mut show_drawer,
                    },
                );
            });
            assert_fits("anomaly", w, m);
        }
    }
}

#[test]
fn dark_theme_fits_narrow_and_wide_windows() {
    let trackers = trackers();
    let reports = reports();
    let global = crate::data::models::GlobalMarketSnapshot {
        total_market_cap_usd: 1.59e12,
        market_cap_change_24h_pct: -14.5,
        btc_dominance_pct: 54.2,
        stablecoin_market_cap_usd: 2.64e11,
        ..Default::default()
    };
    let anomalies = sample_anomalies();
    let custom_rules = vec![CustomAlertRule::new(1)];
    let flashes: HashMap<String, (Instant, i8)> = HashMap::new();

    for &w in &[CONTENT_WIDTHS[0], CONTENT_WIDTHS[3]] {
        let mut sel = 0usize;
        let mut z = 2.5;
        let mut win = 20usize;
        let mut filter = WatchlistFilter::All;
        let mut chart = AnomalyChartView::MarketHeatmap;
        let mut metric = MultiZMetric::RobustMadZ;
        let mut compared: Vec<String> = Vec::new();
        let mut pin = true;
        let mut sort = WatchlistSortState::default();
        let mut q = String::new();
        let mut rule = AnomalyAlertRule::default();
        let channels = AlertChannelsConfig::default();
        let mut show_drawer = true;
        let m = measure_themed(w, 900.0, TerminalTheme::DeepSapphireDark, |ui| {
            render_anomaly_tab(
                ui,
                AnomalyViewContext {
                    has_api_key: true,
                    in_flight_ticks: false,
                    trackers: &trackers,
                    selected_idx: &mut sel,
                    z_threshold: &mut z,
                    rolling_window: &mut win,
                    filter_mode: &mut filter,
                    chart_view: &mut chart,
                    multi_z_metric: &mut metric,
                    compared_keys: &mut compared,
                    pin_selected_in_compare: &mut pin,
                    sort_state: &mut sort,
                    search_query: &mut q,
                    total_anomalies: anomalies.len(),
                    anomalies: &anomalies,
                    liquidity_reports: &reports,
                    global_metrics: Some(&global),
                    custom_rules: &custom_rules,
                    tick_flashes: &flashes,
                    cached_mcp_json: "{}",
                    alert_rule: &mut rule,
                    channels: &channels,
                    show_alert_drawer: &mut show_drawer,
                },
            );
        });
        assert_fits("anomaly dark", w, m);

        let mut l_sel = 7usize; // USDC with peg badge
        let mut mode = BoxPlotViewMode::AllAssetsDeviationBps;
        let mut l_comp: Vec<String> = Vec::new();
        let mut fw = false;
        let mut l_sort = LiquiditySortState::default();
        let mut l_rule = LiquidityAlertRule::default();
        let mut l_drawer = false;
        let m_liq = measure_themed(w, 900.0, TerminalTheme::DeepSapphireDark, |ui| {
            render_liquidity_tab(
                ui,
                LiquidityViewContext {
                    has_api_key: true,
                    in_flight_rwa: false,
                    reports: &reports,
                    trackers: &trackers,
                    z_threshold: 2.5,
                    selected_idx: &mut l_sel,
                    boxplot_mode: &mut mode,
                    compared_assets: &mut l_comp,
                    full_width_chart: &mut fw,
                    sort_state: &mut l_sort,
                    alert_rule: &mut l_rule,
                    channels: &channels,
                    show_alert_drawer: &mut l_drawer,
                },
            );
        });
        assert_fits("liquidity dark", w, m_liq);
    }
}

#[test]
fn alert_hub_tab_fits_every_window_width() {
    let trackers = trackers();
    let anomalies: VecDeque<AnomalyEvent> = VecDeque::new();
    let logs: VecDeque<AlertDeliveryRecord> = vec![AlertDeliveryRecord {
        timestamp_utc: "2026-12-05T07:00:00Z".into(),
        channel: ChannelKind::Telegram,
        symbol: "BTC".into(),
        title: "[CMC Rule Alert] BTC · 1h Change +5.40%".into(),
        success: false,
        detail: "HTTP 400 · chat not found → Verify chat_id and send a message to the bot first".into(),
    }]
    .into();
    for &w in &CONTENT_WIDTHS {
        let mut key = "x".repeat(32);
        let mut poll = 300.0_f32;
        let mut liq = 900.0_f32;
        let mut rules = vec![CustomAlertRule::new(1), CustomAlertRule::new(2)];
        rules[1].metric = crate::alerts::CustomMetric::ChangeFromReferencePct;
        let mut channels = AlertChannelsConfig::default();
        let bind = BridgeBindState::Listening;
        // A long watchlist exercises the wrapping of the extra-symbols row.
        let mut extras = "PAXG, XAUT, ONDO, USDY, LINK, AAVE, UNI, ARB, OP, TIA".to_string();
        let m = measure(w, 900.0, |ui| {
            render_mcp_settings_tab(
                ui,
                HubViewContext {
                    has_api_key: true,
                    api_key: &mut key,
                    focus_api_key: false,
                    key_info: None,
                    last_latency_ms: Some(1956),
                    poll_interval_secs: &mut poll,
                    liquidity_interval_secs: &mut liq,
                    liquidity_auto_refresh: false,
                    extra_watch_symbols: &mut extras,
                    budget: BudgetPlan::unbudgeted(300.0, None),
                    custom_rules: &mut rules,
                    trackers: &trackers,
                    default_symbol: "BTC",
                    z_threshold: 2.5,
                    anomalies: &anomalies,
                    cached_mcp_json: "{}",
                    mcp_port: 8787,
                    mcp_bind_state: &bind,
                    channels: &mut channels,
                    delivery_logs: &logs,
                    sqlite_db_label: r"C:\Users\USER\AppData\Local\CMCPrivateQuantTerminal\quant_terminal.db",
                },
            );
        });
        assert_fits("alert hub", w, m);
    }
}
