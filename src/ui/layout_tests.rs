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
    render_anomaly_tab, AnomalyChartView, AnomalyViewContext, MultiZMetric, WatchlistFilter,
    WatchlistSortState,
};
use crate::ui::liquidity_tab::{render_liquidity_tab, BoxPlotViewMode, LiquiditySortState, LiquidityViewContext};
use crate::ui::mcp_settings_tab::{render_mcp_settings_tab, HubViewContext};
use egui::{Pos2, Rect, Vec2};
use std::collections::VecDeque;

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
            analyze_asset_liquidity((*sym).into(), format!("{sym} Token"), "RWA · Tokenized Gold".into(), &quotes)
        })
        .collect()
}

/// Renders `f` in a central panel of `width` for a few frames (helpers remember sizes across
/// frames) and returns (used width, available width) of the last frame.
fn measure(width: f32, height: f32, mut f: impl FnMut(&mut egui::Ui)) -> (f32, f32) {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    crate::ui::theme::apply_institutional_theme(&ctx);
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

#[test]
fn liquidity_tab_fits_every_window_width() {
    let reports = reports();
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
    for &w in &CONTENT_WIDTHS {
        for (view, drawer) in [(AnomalyChartView::Dual, false), (AnomalyChartView::MultiAssetZScore, true)] {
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
                        total_anomalies: 3,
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
fn alert_hub_tab_fits_every_window_width() {
    let trackers = trackers();
    let anomalies: VecDeque<AnomalyEvent> = VecDeque::new();
    let logs: VecDeque<AlertDeliveryRecord> = vec![AlertDeliveryRecord {
        timestamp_utc: "2026-12-05T07:00:00Z".into(),
        channel: ChannelKind::Telegram,
        symbol: "BTC".into(),
        title: "[CMC 조건 알림] BTC · 1시간 변동률 +5.40%".into(),
        success: false,
        detail: "HTTP 400 · chat not found → chat_id를 확인하고 봇에게 먼저 메시지를 보내세요".into(),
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
