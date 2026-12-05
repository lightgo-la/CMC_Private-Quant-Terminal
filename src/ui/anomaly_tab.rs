use crate::alerts::{
    matches_symbol_filter, AlertChannelsConfig, AnomalyAlertRule, AnomalyTriggerScope,
    CustomAlertRule, CustomComparator, CustomMetric,
};
use crate::data::models::{AnomalyEvent, GlobalMarketSnapshot};
use crate::stats::liquidity::AssetLiquidityReport;
use crate::stats::online::{
    AssetAnomalyTracker, MarketBreadthSummary, SignalRegime, TickMetricPoint,
};
use crate::ui::theme::{legend_headroom_x, PLOT_LEGEND_RESERVE_PX};
use crate::ui::theme::{
    accent_bar, alert_drawer_frame_in, breadth_bar, card_frame_in, channel_toggle_chip,
    dual_signal_meter, ensure_room_in_row, gold_action_button, insight_banner, kpi_card,
    leading_trailing_row, loading_card, mini_sparkline, palette, plain_columns, regime_color,
    regime_color_pal, section_heading, segmented_control, signed_z_color, slider_room,
    sortable_header, status_pill, text_width, ToastKind, ToastNotice, ACCENT_DISCORD,
    ACCENT_TELEGRAM, ACCENT_WHATSAPP,
};
use crate::ui::{format_price, format_timestamp_hms, format_usd_compact};
use egui::{
    Color32, CornerRadius, CursorIcon, Frame, Id, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
    Vec2,
};
use egui_extras::{Column, TableBuilder};
use egui_plot::{
    HLine, Legend, Line, LineStyle, MarkerShape, Plot, PlotPoint, PlotPoints, Points, Polygon,
    Text, VLine,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub fn comparison_palette(dark: bool) -> [Color32; 8] {
    let pal = crate::ui::theme::palette_for(dark);
    [
        pal.accent_gold,
        pal.accent_cyan,
        pal.accent_violet,
        pal.accent_emerald,
        pal.accent_crimson,
        pal.accent_amber,
        pal.accent_rose,
        if dark {
            Color32::from_rgb(92, 214, 198)
        } else {
            Color32::from_rgb(14, 98, 168)
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchlistFilter {
    All,
    AnomaliesOnly,
    SpotOnly,
    DexOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AnomalyChartView {
    #[default]
    Dual,
    MarketHeatmap,
    MultiAssetZScore,
    MultiRelativePricePct,
    MultiVolumeRatio,
    CrossSectionalQuadrant,
    SingleFocus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MultiZMetric {
    #[default]
    DominantSignedZ,
    LogReturnPriceZ,
    LogVolumeZ,
    RobustMadZ,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SingleFocusKind {
    #[default]
    PricePins,
    ZScore,
    VolumeBand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum IndividualLayout {
    #[default]
    TrioWithVolume,
    PriceAndZ,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HeatmapSort {
    #[default]
    VolumeDesc,
    AbsZDesc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchlistSortCol {
    Symbol,
    Price,
    MaxAbsZ,
}

#[derive(Debug, Clone, Copy)]
pub struct WatchlistSortState {
    pub col: WatchlistSortCol,
    pub desc: bool,
}

impl Default for WatchlistSortState {
    fn default() -> Self {
        Self {
            col: WatchlistSortCol::MaxAbsZ,
            desc: true,
        }
    }
}

impl WatchlistSortState {
    pub fn toggle(&mut self, col: WatchlistSortCol) {
        if self.col == col {
            self.desc = !self.desc;
        } else {
            self.col = col;
            self.desc = true;
        }
    }
}

pub fn tracker_comparison_key(tr: &AssetAnomalyTracker) -> String {
    format!("{}|{}", tr.symbol, tr.source)
}

pub fn compute_visible_watchlist_indices(
    trackers: &[AssetAnomalyTracker],
    z_threshold: f64,
    filter_mode: WatchlistFilter,
    sort_state: WatchlistSortState,
    search_query: &str,
) -> Vec<usize> {
    let q_lower = search_query.trim().to_lowercase();
    let mut visible: Vec<usize> = trackers
        .iter()
        .enumerate()
        .filter(|(_, tr)| {
            let is_anom = tr.latest_max_abs_z >= z_threshold;
            let ok_filter = match filter_mode {
                WatchlistFilter::All => true,
                WatchlistFilter::AnomaliesOnly => is_anom,
                WatchlistFilter::SpotOnly => tr.source.contains("Spot"),
                WatchlistFilter::DexOnly => !tr.source.contains("Spot"),
            };
            let ok_q = q_lower.is_empty()
                || tr.symbol.to_lowercase().contains(&q_lower)
                || tr.name.to_lowercase().contains(&q_lower)
                || tr.source.to_lowercase().contains(&q_lower);
            ok_filter && ok_q
        })
        .map(|(i, _)| i)
        .collect();

    visible.sort_by(|&a, &b| {
        let ta = &trackers[a];
        let tb = &trackers[b];
        let ord = match sort_state.col {
            WatchlistSortCol::Symbol => ta.symbol.cmp(&tb.symbol),
            WatchlistSortCol::Price => ta.latest_price.total_cmp(&tb.latest_price),
            WatchlistSortCol::MaxAbsZ => ta.latest_max_abs_z.total_cmp(&tb.latest_max_abs_z),
        };
        if sort_state.desc {
            ord.reverse()
        } else {
            ord
        }
    });

    visible
}

pub struct AnomalyViewContext<'a> {
    pub has_api_key: bool,
    pub in_flight_ticks: bool,
    pub trackers: &'a [AssetAnomalyTracker],
    pub selected_idx: &'a mut usize,
    pub z_threshold: &'a mut f64,
    pub rolling_window: &'a mut usize,
    pub filter_mode: &'a mut WatchlistFilter,
    pub chart_view: &'a mut AnomalyChartView,
    pub multi_z_metric: &'a mut MultiZMetric,
    pub compared_keys: &'a mut Vec<String>,
    pub pin_selected_in_compare: &'a mut bool,
    pub sort_state: &'a mut WatchlistSortState,
    pub search_query: &'a mut String,
    pub total_anomalies: usize,
    pub anomalies: &'a VecDeque<AnomalyEvent>,
    pub liquidity_reports: &'a [AssetLiquidityReport],
    /// Whole-market context for the banner (hourly `global-metrics`), if fetched.
    pub global_metrics: Option<&'a GlobalMarketSnapshot>,
    pub custom_rules: &'a [CustomAlertRule],
    pub tick_flashes: &'a HashMap<String, (Instant, i8)>,
    pub cached_mcp_json: &'a str,
    pub alert_rule: &'a mut AnomalyAlertRule,
    pub channels: &'a AlertChannelsConfig,
    pub show_alert_drawer: &'a mut bool,
}

#[derive(Default)]
pub struct AnomalyTabActions {
    pub refresh_live_now: bool,
    pub reset_stats: bool,
    pub open_mcp_center: bool,
    pub focus_api_key: bool,
    pub rolling_window_changed: Option<usize>,
    pub alert_rule_changed: bool,
    pub comparison_changed: bool,
    pub send_test_alert_for_selected: bool,
    pub jump_to_liquidity_symbol: Option<String>,
    pub new_toast: Option<ToastNotice>,
}

pub fn render_anomaly_tab(ui: &mut Ui, ctx: AnomalyViewContext<'_>) -> AnomalyTabActions {
    let mut actions = AnomalyTabActions::default();
    let pal = palette(ui);

    if ctx.trackers.is_empty() {
        if !ctx.has_api_key {
            card_frame_in(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                accent_bar(ui, pal.accent_gold);
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0_f32);
                    ui.label(
                        RichText::new("Live CoinMarketCap API Key Connection Required")
                            .strong()
                            .size(16.0_f32)
                            .color(pal.text_primary),
                    );
                    ui.add_space(6.0_f32);
                    ui.label(
                        RichText::new(
                            "This terminal operates exclusively on 100% live CMC Spot and on-chain DEX streams with zero simulated data.\nRegister your CMC Pro API key in '03 Alerts · MCP Hub' to begin real-time surveillance immediately.",
                        )
                        .size(12.0_f32)
                        .color(pal.text_secondary),
                    );
                    ui.add_space(14.0_f32);
                    if gold_action_button(ui, "Configure API Key in 03 Alerts · MCP Hub", true) {
                        actions.open_mcp_center = true;
                        actions.focus_api_key = true;
                    }
                    ui.add_space(28.0_f32);
                });
            });
        } else if ctx.in_flight_ticks {
            loading_card(
                ui,
                "Connecting to live CMC Spot and on-chain DEX streams...",
                "Fetching top spot listings alongside Ethereum and Solana DEX liquidity pools in parallel.",
            );
        } else {
            loading_card(
                ui,
                "No live market ticks received yet",
                "Click below to query the live CMC stream immediately.",
            );
            ui.add_space(6.0_f32);
            if gold_action_button(ui, "Fetch Live CMC Stream Now", true) {
                actions.refresh_live_now = true;
            }
        }
        return actions;
    }

    if *ctx.selected_idx >= ctx.trackers.len() {
        *ctx.selected_idx = 0;
    }

    // Seed default multi-comparison set on first live arrival
    if ctx.compared_keys.is_empty() {
        for tr in ctx.trackers.iter().take(4) {
            ctx.compared_keys.push(tracker_comparison_key(tr));
        }
    }

    render_briefing_banner(
        ui,
        BriefingBannerInput {
            trackers: ctx.trackers,
            selected_idx: ctx.selected_idx,
            z_threshold: *ctx.z_threshold,
            total_anomalies: ctx.total_anomalies,
            anomalies: ctx.anomalies,
            cached_mcp_json: ctx.cached_mcp_json,
            alert_enabled: ctx.alert_rule.enabled,
            show_alert_drawer: ctx.show_alert_drawer,
            chart_view: ctx.chart_view,
            global_metrics: ctx.global_metrics,
        },
        &mut actions,
    );

    if *ctx.show_alert_drawer {
        ui.add_space(8.0_f32);
        render_anomaly_alert_drawer(
            ui,
            ctx.trackers,
            *ctx.selected_idx,
            *ctx.z_threshold,
            ctx.alert_rule,
            ctx.channels,
            &mut actions,
        );
    }

    ui.add_space(8.0_f32);

    let avail_w = ui.available_width();
    let left_w = (avail_w * 0.34_f32).clamp(310.0_f32, 430.0_f32);

    egui::SidePanel::left("anomaly_watchlist_panel")
        .resizable(true)
        .default_width(left_w)
        .min_width(295.0_f32)
        .max_width(520.0_f32)
        .frame(egui::Frame::NONE.fill(pal.bg_canvas))
        .show_inside(ui, |ui| {
            render_watchlist_panel(
                ui,
                ctx.trackers,
                ctx.selected_idx,
                *ctx.z_threshold,
                ctx.filter_mode,
                ctx.sort_state,
                ctx.search_query,
                ctx.compared_keys,
                ctx.tick_flashes,
                &mut actions,
            );
        });

    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(pal.bg_canvas)
                .inner_margin(egui::Margin {
                    left: 12,
                    right: 0,
                    top: 0,
                    bottom: 0,
                }),
        )
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("anomaly_inspector_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    render_inspector_panel(
                        ui,
                        InspectorInput {
                            trackers: ctx.trackers,
                            selected_idx: ctx.selected_idx,
                            z_threshold: ctx.z_threshold,
                            rolling_window: ctx.rolling_window,
                            chart_view: ctx.chart_view,
                            multi_z_metric: ctx.multi_z_metric,
                            compared_keys: ctx.compared_keys,
                            pin_selected_in_compare: ctx.pin_selected_in_compare,
                            liquidity_reports: ctx.liquidity_reports,
                            custom_rules: ctx.custom_rules,
                        },
                        &mut actions,
                    );
                });
        });

    actions
}

struct BriefingBannerInput<'a> {
    trackers: &'a [AssetAnomalyTracker],
    selected_idx: &'a mut usize,
    z_threshold: f64,
    total_anomalies: usize,
    anomalies: &'a VecDeque<AnomalyEvent>,
    cached_mcp_json: &'a str,
    alert_enabled: bool,
    show_alert_drawer: &'a mut bool,
    chart_view: &'a mut AnomalyChartView,
    global_metrics: Option<&'a GlobalMarketSnapshot>,
}

/// The banner's "Recent Anomalies" strip only shows breaches from this window; older events
/// (e.g. restored from SQLite after a restart, possibly scored by an older engine) stay in the
/// Tab 03 timeline but no longer read as "just happened".
pub const RECENT_ANOMALY_WINDOW_SECS: i64 = 2 * 3600;

/// Up to `limit` events newer than `now - window_secs`, newest first. Events whose timestamp
/// cannot be parsed are treated as old.
fn recent_anomalies<'a>(
    events: impl DoubleEndedIterator<Item = &'a AnomalyEvent>,
    now: chrono::DateTime<chrono::Utc>,
    window_secs: i64,
    limit: usize,
) -> Vec<&'a AnomalyEvent> {
    let cutoff = now - chrono::Duration::seconds(window_secs);
    events
        .rev()
        .filter(|ev| {
            chrono::DateTime::parse_from_rfc3339(&ev.timestamp_utc)
                .map(|t| t.with_timezone(&chrono::Utc) >= cutoff)
                .unwrap_or(false)
        })
        .take(limit)
        .collect()
}

/// First and last tick index in a tracker's chart history (`(0, 0)` when empty).
fn tick_span(tr: &AssetAnomalyTracker) -> (f64, f64) {
    match (tr.plot_history.front(), tr.plot_history.back()) {
        (Some(a), Some(b)) => (a.tick_index as f64, b.tick_index as f64),
        _ => (0.0, 0.0),
    }
}

fn render_briefing_banner(
    ui: &mut Ui,
    input: BriefingBannerInput<'_>,
    actions: &mut AnomalyTabActions,
) {
    let BriefingBannerInput {
        trackers,
        selected_idx,
        z_threshold,
        total_anomalies,
        anomalies,
        cached_mcp_json,
        alert_enabled,
        show_alert_drawer,
        chart_view,
        global_metrics,
    } = input;
    let pal = palette(ui);
    let breadth = MarketBreadthSummary::compute(trackers, z_threshold);

    let active_anomalies: Vec<(usize, &AssetAnomalyTracker)> = trackers
        .iter()
        .enumerate()
        .filter(|(_, t)| t.latest_max_abs_z >= z_threshold)
        .collect();

    let alert_btn_label = if alert_enabled {
        "Alerts ON · Rules"
    } else if *show_alert_drawer {
        "Hide Alert Rules"
    } else {
        "Configure Alert Rules"
    };

    if let Some(&(peak_i, peak_tr)) = active_anomalies
        .iter()
        .max_by(|a, b| a.1.latest_max_abs_z.total_cmp(&b.1.latest_max_abs_z))
    {
        let (dom_chan, dom_z) = peak_tr.dominant_channel_and_z();
        let peak_regime = peak_tr.signal_regime(z_threshold);
        let banner_accent = regime_color(ui, peak_regime);
        let context_metric = if dom_chan.is_price() {
            format!("tick return {:+.2} bps", peak_tr.latest_log_return_bps)
        } else {
            let ratio = if peak_tr.volume_welford.mean() > 1.0 {
                peak_tr.latest_volume / peak_tr.volume_welford.mean()
            } else {
                1.0
            };
            format!("{ratio:.2}x avg volume")
        };

        let headline = format!(
            "{} Live Anomal{} Detected — {} [{}] ({} {:+.2}σ, {})",
            active_anomalies.len(),
            if active_anomalies.len() == 1 { "y" } else { "ies" },
            peak_tr.symbol,
            peak_regime.short_tag(),
            dom_chan.label(),
            dom_z,
            context_metric
        );
        let sub = format!(
            "Regime: {} · Up {} · Flat {} · Down {} (Vol-weighted 1h {:+.2}%) · Total events {}",
            breadth.regime_label(),
            breadth.advancing,
            breadth.flat,
            breadth.declining,
            breadth.vol_weighted_change_1h,
            total_anomalies
        );
        insight_banner(ui, banner_accent, peak_regime.short_tag(), &headline, &sub, |ui| {
            if gold_action_button(ui, alert_btn_label, alert_enabled || *show_alert_drawer) {
                *show_alert_drawer = !*show_alert_drawer;
            }
            if ui
                .button("Heatmap Overview")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                *chart_view = AnomalyChartView::MarketHeatmap;
                actions.comparison_changed = true;
            }
            if ui
                .button("Copy MCP JSON")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                ui.ctx().copy_text(cached_mcp_json.to_string());
                actions.new_toast = Some(ToastNotice::new(
                    "Copied anomaly MCP context JSON to clipboard.",
                    ToastKind::Success,
                ));
            }
            if ui
                .button(format!("Inspect {}", peak_tr.symbol))
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                *selected_idx = peak_i;
                *chart_view = AnomalyChartView::Dual;
            }
        });
    } else {
        let warming = trackers.iter().all(|t| t.volume_welford.count() < 5);
        let (accent, badge, headline, sub) = if warming {
            (
                pal.accent_gold,
                "Warming Up Baselines",
                format!(
                    "Collecting baseline volatility samples across {} live CMC assets",
                    trackers.len()
                ),
                "Real-time log-return and log-volume Z-score detection activates after 5 samples (auto-persisted to SQLite)."
                    .to_string(),
            )
        } else {
            let regime_col = if breadth.vol_weighted_change_1h > 0.25 {
                pal.accent_emerald
            } else if breadth.vol_weighted_change_1h < -0.25 {
                pal.accent_crimson
            } else {
                pal.accent_cyan
            };
            (
                regime_col,
                breadth.regime_label(),
                format!(
                    "{} Tracked Assets Within Normal Bounds (±{:.1}σ) — Up {} · Flat {} · Down {} (1h Wtd {:+.2}%)",
                    trackers.len(),
                    z_threshold,
                    breadth.advancing,
                    breadth.flat,
                    breadth.declining,
                    breadth.vol_weighted_change_1h
                ),
                format!(
                    "Avg Price Z {:+.2}σ · Vol Z {:+.2}σ · Compare flows via Heatmap, Quadrant Comet Trails, and 3-Pane Pin Charts ({total_anomalies} total events)",
                    breadth.avg_price_z, breadth.avg_vol_z
                ),
            )
        };
        insight_banner(ui, accent, badge, &headline, &sub, |ui| {
            if gold_action_button(ui, alert_btn_label, alert_enabled || *show_alert_drawer) {
                *show_alert_drawer = !*show_alert_drawer;
            }
            if ui
                .button(if *chart_view == AnomalyChartView::MarketHeatmap {
                    "Individual Charts"
                } else {
                    "Heatmap Tiles"
                })
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                *chart_view = if *chart_view == AnomalyChartView::MarketHeatmap {
                    AnomalyChartView::Dual
                } else {
                    AnomalyChartView::MarketHeatmap
                };
                actions.comparison_changed = true;
            }
        });
    }

    // Inline Market Breadth + Recent Anomaly Stream Ticker Strip (P0-3 + P1-2)
    ui.add_space(5.0_f32);
    Frame::NONE
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Market Breadth:")
                        .size(10.8_f32)
                        .strong()
                        .color(pal.text_secondary),
                );
                breadth_bar(
                    ui,
                    breadth.advancing,
                    breadth.flat,
                    breadth.declining,
                    92.0_f32,
                    &format!(
                        "Advancing {} · Flat {} · Declining {}\nVolume-weighted 1h change: {:+.2}%",
                        breadth.advancing,
                        breadth.flat,
                        breadth.declining,
                        breadth.vol_weighted_change_1h
                    ),
                );
                ui.label(
                    RichText::new(format!(
                        "▲{} · ━{} · ▼{}",
                        breadth.advancing, breadth.flat, breadth.declining
                    ))
                    .monospace()
                    .size(10.5_f32)
                    .color(pal.text_muted),
                );

                if let Some(g) = global_metrics {
                    ui.separator();
                    let chg_col = if g.market_cap_change_24h_pct >= 0.0 {
                        pal.accent_emerald
                    } else {
                        pal.accent_crimson
                    };
                    ui.label(
                        RichText::new(format!(
                            "Market {} ",
                            format_usd_compact(g.total_market_cap_usd)
                        ))
                        .size(10.8_f32)
                        .color(pal.text_secondary),
                    );
                    ui.label(
                        RichText::new(format!("{:+.1}%", g.market_cap_change_24h_pct))
                            .monospace()
                            .size(10.5_f32)
                            .color(chg_col),
                    );
                    ui.label(
                        RichText::new(format!(
                            "· BTC dom {:.1}% · Stables {}",
                            g.btc_dominance_pct,
                            format_usd_compact(g.stablecoin_market_cap_usd)
                        ))
                        .size(10.8_f32)
                        .color(pal.text_secondary),
                    )
                    .on_hover_text(format!(
                        "CoinMarketCap /v1/global-metrics/quotes/latest\nTotal market cap {} ({:+.2}% vs yesterday)\n24h volume {}\nBTC dominance {:.2}% · ETH {:.2}%\nStablecoin market cap {}\nUpdated {} UTC · refreshed hourly (1 credit)",
                        format_usd_compact(g.total_market_cap_usd),
                        g.market_cap_change_24h_pct,
                        format_usd_compact(g.total_volume_24h_usd),
                        g.btc_dominance_pct,
                        g.eth_dominance_pct,
                        format_usd_compact(g.stablecoin_market_cap_usd),
                        g.last_updated.as_deref().map(format_timestamp_hms).unwrap_or_default()
                    ));
                }

                ui.separator();
                ui.label(
                    RichText::new("Recent Anomalies:")
                        .size(10.8_f32)
                        .strong()
                        .color(pal.text_secondary),
                );
                let recent = recent_anomalies(
                    anomalies.iter(),
                    chrono::Utc::now(),
                    RECENT_ANOMALY_WINDOW_SECS,
                    6,
                );
                if recent.is_empty() {
                    ui.label(
                        RichText::new(if anomalies.is_empty() {
                            "No threshold breaches recorded yet (live anomaly chips appear here automatically)"
                        } else {
                            "No threshold breaches in the last 2 h (older events: Tab 03 timeline)"
                        })
                        .size(10.5_f32)
                        .color(pal.text_muted),
                    );
                } else {
                    for ev in recent {
                        let pz = if ev.rolling_price_z.abs() >= ev.welford_price_z.abs() {
                            ev.rolling_price_z
                        } else {
                            ev.welford_price_z
                        };
                        let vz = if ev.rolling_vol_z.abs() >= ev.welford_vol_z.abs() {
                            ev.rolling_vol_z
                        } else {
                            ev.welford_vol_z
                        };
                        let is_price = pz.abs() >= vz.abs();
                        let (arrow, col) = if is_price {
                            if pz >= 0.0 {
                                ("▲", pal.accent_emerald)
                            } else {
                                ("▼", pal.accent_crimson)
                            }
                        } else {
                            ("⚡", pal.accent_amber)
                        };
                        let signed_z = if is_price { pz } else { vz };
                        let chip_txt = format!(
                            "{} {} {}{:+.1}σ",
                            format_timestamp_hms(&ev.timestamp_utc),
                            ev.symbol,
                            arrow,
                            signed_z
                        );
                        ensure_room_in_row(ui, text_width(ui, &chip_txt, 10.5_f32) + 22.0_f32);
                        let resp = Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(
                                col.r(),
                                col.g(),
                                col.b(),
                                if pal.dark { 36 } else { 20 },
                            ))
                            .stroke(Stroke::new(1.0_f32, col))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&chip_txt)
                                        .monospace()
                                        .size(10.3_f32)
                                        .strong()
                                        .color(col),
                                );
                            })
                            .response;
                        let click = resp
                            .interact(Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(format!(
                                "{} ({})\nTime: {} UTC · Price: {}\nVolume: {} ({:.2}x)\nReason: {}\nClick to jump to asset chart",
                                ev.symbol,
                                ev.source,
                                format_timestamp_hms(&ev.timestamp_utc),
                                format_price(ev.price_usd),
                                format_usd_compact(ev.volume_24h_usd),
                                ev.volume_vs_mean_ratio,
                                ev.trigger_reason
                            ));
                        if click.clicked() {
                            if let Some(pos) = trackers
                                .iter()
                                .position(|t| t.symbol == ev.symbol && t.source == ev.source)
                                .or_else(|| trackers.iter().position(|t| t.symbol == ev.symbol))
                            {
                                *selected_idx = pos;
                                if *chart_view == AnomalyChartView::MarketHeatmap {
                                    *chart_view = AnomalyChartView::Dual;
                                }
                            }
                        }
                    }
                }
            });
        });
}

fn render_anomaly_alert_drawer(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: usize,
    chart_z_threshold: f64,
    rule: &mut AnomalyAlertRule,
    channels: &AlertChannelsConfig,
    actions: &mut AnomalyTabActions,
) {
    let sel_sym = trackers
        .get(selected_idx)
        .map(|t| t.symbol.as_str())
        .unwrap_or("BTC");
    let matching_now = trackers
        .iter()
        .filter(|tr| {
            let mut probe = rule.clone();
            probe.enabled = true;
            probe.evaluate(tr).is_some()
        })
        .count();

    let pal = palette(ui);
    alert_drawer_frame_in(ui, rule.enabled).show(ui, |ui| {
        accent_bar(
            ui,
            if rule.enabled {
                pal.accent_gold
            } else {
                pal.accent_gold_metallic
            },
        );

        let mut open_center = false;
        let mut send_now = false;
        leading_trailing_row(ui, "anomaly_alert_drawer_head", 360.0_f32, |ui| {
            if ui
                .checkbox(
                    &mut rule.enabled,
                    RichText::new("Live Anomaly Auto-Push Alerts")
                        .strong()
                        .size(13.0_f32)
                        .color(pal.text_primary),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("Channels:").size(11.5_f32).color(pal.text_secondary));
            if channel_toggle_chip(
                ui,
                &mut rule.use_telegram,
                "Telegram",
                channels.telegram.is_ready(),
                ACCENT_TELEGRAM,
            ) {
                actions.alert_rule_changed = true;
            }
            if channel_toggle_chip(
                ui,
                &mut rule.use_discord,
                "Discord",
                channels.discord.is_ready(),
                ACCENT_DISCORD,
            ) {
                actions.alert_rule_changed = true;
            }
            if channel_toggle_chip(
                ui,
                &mut rule.use_whatsapp,
                "WhatsApp",
                channels.whatsapp.is_ready(),
                ACCENT_WHATSAPP,
            ) {
                actions.alert_rule_changed = true;
            }

            status_pill(
                ui,
                &format!("Matching {matching_now}"),
                if matching_now > 0 {
                    pal.accent_crimson
                } else {
                    pal.accent_emerald
                },
            );

        }, |ui| {
            if ui
                .button("Channel Credentials")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                open_center = true;
            }
            if gold_action_button(ui, &format!("Send {sel_sym} Briefing"), false) {
                send_now = true;
            }
        });
        if open_center {
            actions.open_mcp_center = true;
        }
        if send_now {
            actions.send_test_alert_for_selected = true;
        }

        ui.add_space(6.0_f32);

        ui.horizontal_wrapped(|ui| {
            if segmented_control(
                ui,
                &mut rule.scope,
                &[
                    (AnomalyTriggerScope::AllChannels, "All (Vol & Price)"),
                    (AnomalyTriggerScope::VolumeOnly, "Volume Only"),
                    (AnomalyTriggerScope::PriceOnly, "Price Only"),
                    (AnomalyTriggerScope::SimultaneousBoth, "Both Spike"),
                ],
            ) {
                actions.alert_rule_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("Min |Z|:").size(11.5_f32).color(pal.text_secondary));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(
                    egui::Slider::new(&mut rule.min_abs_z, 1.5..=6.0)
                        .step_by(0.1)
                        .fixed_decimals(1)
                        .suffix("σ"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }
            if (rule.min_abs_z - chart_z_threshold).abs() > 0.05
                && ui
                    .small_button("Sync to Chart Z")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                rule.min_abs_z = chart_z_threshold;
                actions.alert_rule_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("Vol Ratio ≥").size(11.5_f32).color(pal.text_secondary));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(
                    egui::Slider::new(&mut rule.min_volume_ratio, 1.0..=4.0)
                        .step_by(0.05)
                        .fixed_decimals(2)
                        .suffix("x"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            let mut cd_i32 = rule.cooldown_secs as i32;
            ui.label(RichText::new("Cooldown:").size(11.5_f32).color(pal.text_secondary));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(egui::Slider::new(&mut cd_i32, 10..=600).suffix("s"))
                .changed()
            {
                rule.cooldown_secs = cd_i32 as u64;
                actions.alert_rule_changed = true;
            }

            ui.label(RichText::new("Symbol Filter:").size(11.5_f32).color(pal.text_secondary));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut rule.symbol_filter)
                        .desired_width(140.0_f32)
                        .hint_text("All (e.g. BTC, ONDO)"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_watchlist_panel(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: &mut usize,
    z_threshold: f64,
    filter_mode: &mut WatchlistFilter,
    sort_state: &mut WatchlistSortState,
    search_query: &mut String,
    compared_keys: &mut Vec<String>,
    tick_flashes: &HashMap<String, (Instant, i8)>,
    actions: &mut AnomalyTabActions,
) {
    let pal = palette(ui);
    let visible = compute_visible_watchlist_indices(
        trackers,
        z_threshold,
        *filter_mode,
        *sort_state,
        search_query,
    );

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold_metallic);
        leading_trailing_row(
            ui,
            "watchlist_head",
            190.0_f32,
            |ui| {
                section_heading(ui, "Live Surveillance Radar", pal.accent_gold);
                status_pill(
                    ui,
                    &format!("{}/{}", visible.len(), trackers.len()),
                    pal.accent_gold,
                );
            },
            |ui| {
                ui.label(
                    RichText::new("▲Up · ▼Down · ⚡Vol")
                        .size(9.8_f32)
                        .color(pal.text_muted),
                );
            },
        );

        ui.add_space(5.0_f32);
        ui.horizontal(|ui| {
            let has_q = !search_query.is_empty();
            let edit_w = if has_q {
                (ui.available_width() - 34.0_f32).max(120.0_f32)
            } else {
                ui.available_width()
            };
            ui.add(
                egui::TextEdit::singleline(search_query)
                    .desired_width(edit_w)
                    .hint_text("Search symbol, name, or venue..."),
            );
            if has_q
                && ui
                    .small_button("✕")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                search_query.clear();
            }
        });

        ui.add_space(4.0_f32);
        segmented_control(
            ui,
            filter_mode,
            &[
                (WatchlistFilter::All, "All"),
                (WatchlistFilter::AnomaliesOnly, "Anomalies"),
                (WatchlistFilter::SpotOnly, "Spot"),
                (WatchlistFilter::DexOnly, "DEX"),
            ],
        );

        ui.add_space(6.0_f32);

        if visible.is_empty() {
            ui.add_space(24.0_f32);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("No assets match the current filter.")
                        .strong()
                        .size(12.5_f32)
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0_f32);
                if ui
                    .button("Reset Filter & Search")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    *filter_mode = WatchlistFilter::All;
                    search_query.clear();
                }
            });
            return;
        }

        let mut any_flash_active = false;
        let table_h = (ui.available_height() - 6.0_f32).max(200.0_f32);
        // Columns share the panel width so the Signal column stays visible at the default window
        // size (fixed 122/118/84/78 px widths overflowed a ~390 px panel and clipped it).
        let list_w = ui.available_width();
        let col_w = |share: f32, min: f32| (list_w * share).max(min);
        ScrollArea::horizontal()
            .id_salt("watchlist_hscroll")
            .show(ui, |ui| {
                let row_painter = ui.painter().clone();
                TableBuilder::new(ui)
                    .id_salt("watchlist_table")
                    .striped(true)
                    .sense(Sense::click())
                    .max_scroll_height(table_h)
                    .min_scrolled_height(table_h)
                    .column(Column::initial(col_w(0.30, 96.0_f32)).at_least(90.0_f32))
                    .column(Column::initial(col_w(0.29, 96.0_f32)).at_least(92.0_f32))
                    .column(Column::initial(col_w(0.19, 66.0_f32)).at_least(60.0_f32))
                    .column(Column::remainder().at_least(64.0_f32))
                    .header(24.0_f32, |mut header| {
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "Asset (+)",
                                sort_state.col == WatchlistSortCol::Symbol,
                                sort_state.desc,
                            ) {
                                sort_state.toggle(WatchlistSortCol::Symbol);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "Trend · Price",
                                sort_state.col == WatchlistSortCol::Price,
                                sort_state.desc,
                            ) {
                                sort_state.toggle(WatchlistSortCol::Price);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "Price/Vol Z",
                                sort_state.col == WatchlistSortCol::MaxAbsZ,
                                sort_state.desc,
                            ) {
                                sort_state.toggle(WatchlistSortCol::MaxAbsZ);
                            }
                        });
                        header.col(|ui| {
                            ui.label(
                                RichText::new("Signal")
                                    .size(11.2_f32)
                                    .strong()
                                    .color(pal.text_secondary),
                            );
                        });
                    })
                    .body(|mut body| {
                        for &idx in &visible {
                            let tr = &trackers[idx];
                            let is_sel = idx == *selected_idx;
                            let regime = tr.signal_regime(z_threshold);
                            let reg_col = regime_color_pal(pal, regime);
                            let (dom_chan, dom_z) = tr.dominant_channel_and_z();
                            let dom_price_z = tr.dominant_price_z();
                            let dom_vol_z = tr.dominant_volume_z();
                            let is_dex = !tr.source.contains("Spot");
                            let ckey = tracker_comparison_key(tr);
                            let in_cmp = compared_keys.contains(&ckey);

                            let spark_tail: Vec<f64> = tr
                                .plot_history
                                .iter()
                                .rev()
                                .take(24)
                                .map(|p| p.price_usd)
                                .collect::<Vec<_>>()
                                .into_iter()
                                .rev()
                                .collect();
                            let spark_anom: Vec<bool> = tr
                                .plot_history
                                .iter()
                                .rev()
                                .take(24)
                                .map(|p| p.max_abs_z >= z_threshold)
                                .collect::<Vec<_>>()
                                .into_iter()
                                .rev()
                                .collect();

                            body.row(34.0_f32, |mut row| {
                                row.set_selected(is_sel);

                                row.col(|ui| {
                                    ui.horizontal(|ui| {
                                        let cmp_btn = ui
                                            .small_button(
                                                RichText::new(if in_cmp { "✓" } else { "+" })
                                                    .size(10.0_f32)
                                                    .strong()
                                                    .color(if in_cmp {
                                                        pal.accent_gold
                                                    } else {
                                                        pal.text_muted
                                                    }),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text("Add or remove this asset from multi-comparison charts");
                                        if cmp_btn.clicked() {
                                            toggle_compared_key(compared_keys, &ckey);
                                            actions.comparison_changed = true;
                                        }

                                        let label = if is_sel {
                                            RichText::new(&tr.symbol)
                                                .strong()
                                                .color(pal.text_gold_strong)
                                        } else {
                                            RichText::new(&tr.symbol).strong().color(pal.text_primary)
                                        };
                                        if ui.selectable_label(is_sel, label).clicked() {
                                            *selected_idx = idx;
                                        }
                                        if is_dex {
                                            ui.label(
                                                RichText::new("DEX")
                                                    .size(9.5_f32)
                                                    .strong()
                                                    .color(pal.accent_violet),
                                            );
                                        }
                                    });
                                });
                                row.col(|ui| {
                                    ui.horizontal(|ui| {
                                        mini_sparkline(
                                            ui,
                                            &spark_tail,
                                            Some(&spark_anom),
                                            Vec2::new(40.0_f32, 16.0_f32),
                                            &format!(
                                                "{} last {} ticks (amber dot = anomaly tick)\n1h {:+.2}% · 24h {:+.2}%",
                                                tr.symbol,
                                                spark_tail.len(),
                                                tr.latest_change_1h,
                                                tr.latest_change_24h
                                            ),
                                        );
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 0.0_f32;
                                            ui.label(
                                                RichText::new(format_price(tr.latest_price))
                                                    .monospace()
                                                    .size(11.0_f32)
                                                    .strong(),
                                            );
                                            let chg_1h = tr.latest_change_1h;
                                            let chg_col = if chg_1h > 0.05 {
                                                pal.accent_emerald
                                            } else if chg_1h < -0.05 {
                                                pal.accent_crimson
                                            } else {
                                                pal.text_muted
                                            };
                                            ui.label(
                                                RichText::new(format!("1h {chg_1h:+.2}%"))
                                                    .monospace()
                                                    .size(9.4_f32)
                                                    .color(chg_col),
                                            );
                                        });
                                    });
                                });
                                row.col(|ui| {
                                    let detail = format!(
                                        "Top bar = Return Z ({:+.2}σ) · Bottom bar = Volume Change Z ({:+.2}σ)\nDominant: {} ({:+.2}σ / threshold ±{:.1}σ)\n• Welford Log-Vol Z: {:+.2}σ / Rolling {:+.2}σ\n• Welford Log-Return Z: {:+.2}σ / Rolling {:+.2}σ\n• Robust MAD Z: Price {:+.2}σ / Vol {:+.2}σ",
                                        dom_price_z,
                                        dom_vol_z,
                                        dom_chan.label(),
                                        dom_z,
                                        z_threshold,
                                        tr.latest_welford_vol_z,
                                        tr.latest_rolling_vol_z,
                                        tr.latest_welford_price_z,
                                        tr.latest_rolling_price_z,
                                        tr.latest_robust_price_z,
                                        tr.latest_robust_vol_z
                                    );
                                    dual_signal_meter(
                                        ui,
                                        dom_price_z,
                                        dom_vol_z,
                                        z_threshold,
                                        &detail,
                                    );
                                });
                                row.col(|ui| {
                                    let tag = match regime {
                                        SignalRegime::BreakoutSurge => {
                                            format!("🔥{:+.1}σ", dom_price_z)
                                        }
                                        SignalRegime::PriceJumpUp => {
                                            format!("▲{:+.1}σ", dom_price_z)
                                        }
                                        SignalRegime::CapitulationDump => {
                                            format!("💥{:+.1}σ", dom_price_z)
                                        }
                                        SignalRegime::PriceDropDown => {
                                            format!("▼{:+.1}σ", dom_price_z)
                                        }
                                        SignalRegime::VolumeBurst | SignalRegime::VolumeDryUp => {
                                            format!("⚡{:+.1}σ", dom_vol_z)
                                        }
                                        SignalRegime::WatchUp => format!("▲{:+.1}σ", dom_price_z),
                                        SignalRegime::WatchDown => format!("▼{:+.1}σ", dom_price_z),
                                        SignalRegime::WatchVolume => {
                                            format!("⚡{:+.1}σ", dom_vol_z)
                                        }
                                        SignalRegime::Calm => "Calm".into(),
                                        SignalRegime::Warmup => "Warmup".into(),
                                    };
                                    status_pill(ui, &tag, reg_col);
                                });

                                let row_resp = row.response();
                                if let Some(&(t_inst, dir)) = tick_flashes.get(&ckey) {
                                    let elapsed = t_inst.elapsed().as_secs_f32();
                                    if elapsed < 1.4_f32 && dir != 0 {
                                        any_flash_active = true;
                                        let fade = (1.0_f32 - elapsed / 1.4_f32).clamp(0.0, 1.0);
                                        let flash_col = if dir > 0 {
                                            pal.accent_emerald
                                        } else {
                                            pal.accent_crimson
                                        };
                                        let alpha = (fade * if pal.dark { 58.0 } else { 42.0 }) as u8;
                                        row_painter.rect_filled(
                                            row_resp.rect,
                                            CornerRadius::same(4),
                                            Color32::from_rgba_unmultiplied(
                                                flash_col.r(),
                                                flash_col.g(),
                                                flash_col.b(),
                                                alpha,
                                            ),
                                        );
                                    }
                                }

                                let row_click = row_resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "{} ({})\nSignal: {} · 24h Vol: {} · 1h {:+.2}% / 24h {:+.2}%\nDominant: {} ({:+.2}σ)",
                                        tr.name,
                                        tr.source,
                                        regime.short_tag(),
                                        format_usd_compact(tr.latest_volume),
                                        tr.latest_change_1h,
                                        tr.latest_change_24h,
                                        dom_chan.label(),
                                        dom_z
                                    ));
                                if row_click.clicked() {
                                    *selected_idx = idx;
                                }
                            });
                        }
                    });
            });
        if any_flash_active {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
    });
}

fn toggle_compared_key(compared_keys: &mut Vec<String>, key: &str) {
    if let Some(pos) = compared_keys.iter().position(|k| k == key) {
        if compared_keys.len() > 1 {
            compared_keys.remove(pos);
        }
    } else {
        if compared_keys.len() >= 8 {
            compared_keys.remove(0);
        }
        compared_keys.push(key.to_string());
    }
}

struct InspectorInput<'a> {
    trackers: &'a [AssetAnomalyTracker],
    selected_idx: &'a mut usize,
    z_threshold: &'a mut f64,
    rolling_window: &'a mut usize,
    chart_view: &'a mut AnomalyChartView,
    multi_z_metric: &'a mut MultiZMetric,
    compared_keys: &'a mut Vec<String>,
    pin_selected_in_compare: &'a mut bool,
    liquidity_reports: &'a [AssetLiquidityReport],
    custom_rules: &'a [CustomAlertRule],
}

fn find_matching_liquidity_report<'a>(
    reports: &'a [AssetLiquidityReport],
    symbol: &str,
) -> Option<&'a AssetLiquidityReport> {
    let exact = symbol.trim().to_uppercase();
    if let Some(r) = reports.iter().find(|r| r.symbol.eq_ignore_ascii_case(&exact)) {
        return Some(r);
    }
    // Match DEX pair symbols like "USDC/WETH [e6d8]" or "WBTC/USDT" to canonical liquidity asset
    for tok in exact.split(['/', ' ', '[', ']']) {
        let canon = match tok {
            "WETH" => "ETH",
            "WBTC" => "BTC",
            "WSOL" => "SOL",
            other => other,
        };
        if !canon.is_empty() {
            if let Some(r) = reports.iter().find(|r| r.symbol.eq_ignore_ascii_case(canon)) {
                return Some(r);
            }
        }
    }
    None
}

/// Charts never shrink below this; short windows scroll the inspector instead.
const MIN_CHART_HEIGHT: f32 = 165.0;

fn render_inspector_panel(
    ui: &mut Ui,
    input: InspectorInput<'_>,
    actions: &mut AnomalyTabActions,
) {
    let InspectorInput {
        trackers,
        selected_idx,
        z_threshold,
        rolling_window,
        chart_view,
        multi_z_metric,
        compared_keys,
        pin_selected_in_compare,
        liquidity_reports,
        custom_rules,
    } = input;

    let pal = palette(ui);
    let tr = &trackers[*selected_idx];
    let regime = tr.signal_regime(*z_threshold);
    let reg_col = regime_color(ui, regime);
    let (dom_chan, dom_z) = tr.dominant_channel_and_z();
    let dom_vol_z = tr.dominant_volume_z();
    let dom_price_z = tr.dominant_price_z();
    let vol_breach = dom_vol_z.abs() >= *z_threshold;
    let price_breach = dom_price_z.abs() >= *z_threshold;
    let is_anom = tr.latest_max_abs_z >= *z_threshold;

    let vol_ratio = if tr.volume_welford.mean() > 1.0 {
        tr.latest_volume / tr.volume_welford.mean()
    } else {
        1.0
    };
    let price_mean = tr.price_welford.mean();
    let price_pct_vs_mean = if price_mean > 1e-12 {
        ((tr.latest_price - price_mean) / price_mean) * 100.0
    } else {
        0.0
    };

    let diagnosis = if tr.volume_welford.count() < 5 {
        format!(
            "Collecting initial live samples ({}/5). Four-channel anomaly detection activates at 5 samples.",
            tr.volume_welford.count()
        )
    } else if vol_breach && price_breach {
        format!(
            "[{}] Simultaneous breach of ±{:.1}σ: volume is {:.2}x mean ({}, {:+.2}σ) and tick return is {:+.1} bps ({:+.2}σ).",
            regime.short_tag(),
            *z_threshold,
            vol_ratio,
            format_usd_compact(tr.volume_welford.mean()),
            dom_vol_z,
            tr.latest_log_return_bps,
            dom_price_z,
        )
    } else if price_breach {
        format!(
            "[{}] Price ({}) tick return {:+.1} bps breached ±{:.1}σ via {} {:+.2}σ.",
            regime.short_tag(),
            format_price(tr.latest_price),
            tr.latest_log_return_bps,
            *z_threshold,
            dom_chan.label(),
            dom_z,
        )
    } else if vol_breach {
        format!(
            "[{}] Volume ({}) is {:.2}x mean ({}) and breached ±{:.1}σ via {} {:+.2}σ.",
            regime.short_tag(),
            format_usd_compact(tr.latest_volume),
            vol_ratio,
            format_usd_compact(tr.volume_welford.mean()),
            *z_threshold,
            dom_chan.label(),
            dom_z,
        )
    } else {
        format!(
            "Within normal bounds: volume ({}) is {:.2}x mean ({:+.2}σ), tick return {:+.1} bps ({:+.2}σ).",
            format_usd_compact(tr.latest_volume),
            vol_ratio,
            dom_vol_z,
            tr.latest_log_return_bps,
            dom_price_z
        )
    };

    let matched_liq = find_matching_liquidity_report(liquidity_reports, &tr.symbol);
    let mut jump_liq_sym: Option<String> = None;

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(
            ui,
            if is_anom {
                reg_col
            } else {
                pal.accent_gold_metallic
            },
        );
        leading_trailing_row(ui, "inspector_head", 260.0_f32, |ui| {
            ui.label(
                RichText::new(format!("{} · {}", tr.symbol, tr.name))
                    .strong()
                    .size(17.0_f32)
                    .color(pal.text_primary),
            );
            status_pill(
                ui,
                &tr.source,
                if tr.source.contains("DEX") {
                    pal.accent_violet
                } else {
                    pal.accent_gold
                },
            );
            status_pill(ui, regime.short_tag(), reg_col);
            if tr.latest_gap_reset {
                status_pill(ui, "Gap Reset", pal.accent_amber);
            }
            if let Some(last_pt) = tr.plot_history.back() {
                ui.label(
                    RichText::new(format!(
                        "Updated {} UTC",
                        format_timestamp_hms(&last_pt.timestamp_utc)
                    ))
                    .monospace()
                    .size(11.0_f32)
                    .color(pal.text_muted),
                );
            }
        }, |ui| {
            if let Some(liq) = matched_liq {
                let btn_lbl = format!(
                    "{} {} {:.1}bps · HHI {:.0} ↗",
                    liq.symbol,
                    if liq.spread.cex_spread_bps.is_some() { "CEX spread" } else { "Spread" },
                    liq.spread.cex_spread_bps.unwrap_or(liq.spread.robust_spread_bps),
                    liq.hhi.hhi_10000
                );
                if gold_action_button(ui, &btn_lbl, false) {
                    jump_liq_sym = Some(liq.symbol.clone());
                }
            }
            if tr.latest_change_24h.abs() > 1e-6 {
                status_pill(
                    ui,
                    &format!("24h {:+.2}%", tr.latest_change_24h),
                    if tr.latest_change_24h >= 0.0 {
                        pal.accent_emerald
                    } else {
                        pal.accent_crimson
                    },
                );
            }
            if tr.latest_change_1h.abs() > 1e-6 {
                status_pill(
                    ui,
                    &format!("1h {:+.2}%", tr.latest_change_1h),
                    if tr.latest_change_1h >= 0.0 {
                        pal.accent_emerald
                    } else {
                        pal.accent_crimson
                    },
                );
            }
            ui.label(
                RichText::new(format_price(tr.latest_price))
                    .monospace()
                    .strong()
                    .size(18.0_f32)
                    .color(pal.text_gold_strong),
            );
        });
        ui.add_space(3.0_f32);
        ui.label(
            RichText::new(diagnosis).size(11.8_f32).color(if is_anom {
                reg_col
            } else if tr.latest_max_abs_z >= *z_threshold * 0.72 {
                pal.accent_amber
            } else {
                pal.text_secondary
            }),
        );
    });
    if let Some(sym) = jump_liq_sym {
        actions.jump_to_liquidity_symbol = Some(sym);
    }

    ui.add_space(8.0_f32);

    plain_columns(ui, 3, |cols| {
        let col0_accent = signed_z_color(&cols[0], dom_vol_z, *z_threshold, true);
        kpi_card(
            &mut cols[0],
            "Log-Volume Z-Score (Cumul. / Rolling)",
            &format!("{dom_vol_z:+.2}σ  ({vol_ratio:.2}x)"),
            &format!(
                "Welford {:+.2}σ · Roll({}t) {:+.2}σ · MAD {:+.2}σ",
                tr.latest_welford_vol_z,
                *rolling_window,
                tr.latest_rolling_vol_z,
                tr.latest_robust_vol_z
            ),
            &format!(
                "Now {} · Mean {} (Winsorized)",
                format_usd_compact(tr.latest_volume),
                format_usd_compact(tr.volume_welford.mean())
            ),
            col0_accent,
        );
        let col1_accent = signed_z_color(&cols[1], dom_price_z, *z_threshold, false);
        kpi_card(
            &mut cols[1],
            "Log-Return Z-Score (Trend-Neutral)",
            &format!(
                "{dom_price_z:+.2}σ  ({:+.1} bps)",
                tr.latest_log_return_bps
            ),
            &format!(
                "Welford {:+.2}σ · Roll({}t) {:+.2}σ · MAD {:+.2}σ",
                tr.latest_welford_price_z,
                *rolling_window,
                tr.latest_rolling_price_z,
                tr.latest_robust_price_z
            ),
            &format!(
                "Mean {} ± σ {} ({price_pct_vs_mean:+.2}%)",
                format_price(price_mean),
                format_price(tr.price_welford.std_dev())
            ),
            col1_accent,
        );
        let col2_accent = regime_color(&cols[2], regime);
        kpi_card(
            &mut cols[2],
            "Signal Regime & Warm-Start History",
            &format!("{} ({dom_z:+.2}σ)", regime.short_tag()),
            &format!(
                "Dominant: {} · Composite MAD {:+.2}σ",
                dom_chan.label(),
                tr.dominant_robust_z()
            ),
            &format!(
                "{} ticks (O(1)) · {} total anomalies",
                tr.volume_welford.count(),
                tr.anomaly_count
            ),
            col2_accent,
        );
    });

    ui.add_space(8.0_f32);

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold_metallic);
        ui.horizontal_wrapped(|ui| {
            if segmented_control(
                ui,
                chart_view,
                &[
                    (AnomalyChartView::Dual, "Individual (Price·Z)"),
                    (AnomalyChartView::MarketHeatmap, "Heatmap Tiles"),
                    (AnomalyChartView::MultiAssetZScore, "Multi-Z Compare"),
                    (AnomalyChartView::MultiRelativePricePct, "Rel. Return (%)"),
                    (AnomalyChartView::MultiVolumeRatio, "Vol Ratio (x)"),
                    (AnomalyChartView::CrossSectionalQuadrant, "Quadrant Map"),
                    (AnomalyChartView::SingleFocus, "Single Zoom"),
                ],
            ) {
                actions.comparison_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("Threshold").size(11.0_f32).color(pal.text_secondary));
            ensure_room_in_row(ui, slider_room(ui));
            ui.add(
                egui::Slider::new(z_threshold, 1.5..=5.0)
                    .step_by(0.1)
                    .fixed_decimals(1)
                    .suffix("σ"),
            );

            let mut win_i32 = *rolling_window as i32;
            ui.label(RichText::new("Window").size(11.0_f32).color(pal.text_secondary));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(egui::Slider::new(&mut win_i32, 5..=60).suffix("t"))
                .changed()
            {
                *rolling_window = win_i32 as usize;
                actions.rolling_window_changed = Some(*rolling_window);
            }

            let confirm_id = Id::new("anomaly_reset_confirm_ts");
            let now = Instant::now();
            let armed_at: Option<Instant> = ui.data(|d| d.get_temp(confirm_id));
            let is_armed = armed_at.is_some_and(|t| now.duration_since(t) < Duration::from_secs(4));

            if is_armed {
                if ui
                    .button(RichText::new("Confirm Reset").strong().color(pal.accent_crimson))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.data_mut(|d| d.remove::<Instant>(confirm_id));
                    actions.reset_stats = true;
                }
            } else if ui
                .button("Reset Stats")
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Reset cumulative statistics (click twice to confirm)")
                .clicked()
            {
                ui.data_mut(|d| d.insert_temp(confirm_id, now));
            }
        });

        let is_multi_series = matches!(
            *chart_view,
            AnomalyChartView::MultiAssetZScore
                | AnomalyChartView::MultiRelativePricePct
                | AnomalyChartView::MultiVolumeRatio
        );

        if is_multi_series {
            ui.add_space(5.0_f32);
            render_comparison_selector_bar(
                ui,
                trackers,
                *selected_idx,
                *chart_view,
                multi_z_metric,
                compared_keys,
                pin_selected_in_compare,
                actions,
            );
        }

        ui.add_space(6.0_f32);
        let avail_h = (ui.available_height() - 18.0_f32).max(2.0_f32 * MIN_CHART_HEIGHT);
        let axis_link_id = Id::new("anomaly_dual_chart_axis_link");

        match *chart_view {
            AnomalyChartView::Dual => {
                let layout_id = Id::new("anomaly_individual_pane_layout");
                let mut pane_layout: IndividualLayout = ui
                    .data(|d| d.get_temp(layout_id))
                    .unwrap_or(IndividualLayout::TrioWithVolume);
                ui.horizontal_wrapped(|ui| {
                    if segmented_control(
                        ui,
                        &mut pane_layout,
                        &[
                            (IndividualLayout::TrioWithVolume, "3-Pane Synced (Price+Pins · Z-Score · Volume)"),
                            (IndividualLayout::PriceAndZ, "2-Pane Focus (Price+Pins · Z-Score)"),
                        ],
                    ) {
                        ui.data_mut(|d| d.insert_temp(layout_id, pane_layout));
                    }
                    ui.label(
                        RichText::new("Crosshair and time axis are synchronized 1:1 across panes")
                            .size(10.5_f32)
                            .color(pal.text_muted),
                    );
                });
                ui.add_space(4.0_f32);
                let tr_sel = &trackers[*selected_idx];
                match pane_layout {
                    IndividualLayout::TrioWithVolume => {
                        let h = ((avail_h - 68.0_f32) / 3.0_f32).max(152.0_f32);
                        render_price_band_and_pins_plot(
                            ui,
                            tr_sel,
                            *z_threshold,
                            custom_rules,
                            h,
                            axis_link_id,
                        );
                        ui.add_space(6.0_f32);
                        render_zscore_plot(ui, tr_sel, *z_threshold, custom_rules, h, axis_link_id);
                        ui.add_space(6.0_f32);
                        render_volume_band_plot(ui, tr_sel, *z_threshold, h, axis_link_id);
                    }
                    IndividualLayout::PriceAndZ => {
                        let h = ((avail_h - 46.0_f32) * 0.5_f32).max(MIN_CHART_HEIGHT);
                        render_price_band_and_pins_plot(
                            ui,
                            tr_sel,
                            *z_threshold,
                            custom_rules,
                            h,
                            axis_link_id,
                        );
                        ui.add_space(6.0_f32);
                        render_zscore_plot(ui, tr_sel, *z_threshold, custom_rules, h, axis_link_id);
                    }
                }
            }
            AnomalyChartView::MarketHeatmap => {
                render_market_heatmap_tiles(
                    ui,
                    trackers,
                    selected_idx,
                    chart_view,
                    *z_threshold,
                );
            }
            AnomalyChartView::MultiAssetZScore => {
                render_multi_asset_zscore_plot(
                    ui,
                    trackers,
                    *selected_idx,
                    compared_keys,
                    *pin_selected_in_compare,
                    *multi_z_metric,
                    *z_threshold,
                    avail_h - 24.0_f32,
                );
            }
            AnomalyChartView::MultiRelativePricePct => {
                render_multi_relative_price_plot(
                    ui,
                    trackers,
                    *selected_idx,
                    compared_keys,
                    *pin_selected_in_compare,
                    avail_h - 24.0_f32,
                );
            }
            AnomalyChartView::MultiVolumeRatio => {
                render_multi_volume_ratio_plot(
                    ui,
                    trackers,
                    *selected_idx,
                    compared_keys,
                    *pin_selected_in_compare,
                    avail_h - 24.0_f32,
                );
            }
            AnomalyChartView::CrossSectionalQuadrant => {
                render_cross_sectional_quadrant_plot(
                    ui,
                    trackers,
                    selected_idx,
                    *z_threshold,
                    avail_h - 24.0_f32,
                );
            }
            AnomalyChartView::SingleFocus => {
                let focus_id = Id::new("anomaly_single_focus_subkind");
                let mut kind: SingleFocusKind = ui
                    .data(|d| d.get_temp(focus_id))
                    .unwrap_or(SingleFocusKind::PricePins);
                ui.horizontal_wrapped(|ui| {
                    if segmented_control(
                        ui,
                        &mut kind,
                        &[
                            (SingleFocusKind::PricePins, "Live Price & Anomaly Pins"),
                            (SingleFocusKind::ZScore, "4-Channel Z-Score"),
                            (SingleFocusKind::VolumeBand, "24h Volume Band"),
                        ],
                    ) {
                        ui.data_mut(|d| d.insert_temp(focus_id, kind));
                    }
                });
                let tr_sel = &trackers[*selected_idx];
                let plot_h = (avail_h - 46.0_f32).max(180.0_f32);
                match kind {
                    SingleFocusKind::PricePins => {
                        render_price_band_and_pins_plot(
                            ui,
                            tr_sel,
                            *z_threshold,
                            custom_rules,
                            plot_h,
                            axis_link_id,
                        );
                    }
                    SingleFocusKind::ZScore => {
                        render_zscore_plot(
                            ui,
                            tr_sel,
                            *z_threshold,
                            custom_rules,
                            plot_h,
                            axis_link_id,
                        );
                    }
                    SingleFocusKind::VolumeBand => {
                        render_volume_band_plot(ui, tr_sel, *z_threshold, plot_h, axis_link_id);
                    }
                }
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_comparison_selector_bar(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: usize,
    chart_view: AnomalyChartView,
    multi_z_metric: &mut MultiZMetric,
    compared_keys: &mut Vec<String>,
    pin_selected_in_compare: &mut bool,
    actions: &mut AnomalyTabActions,
) {
    let pal = palette(ui);
    let cmp_pal = comparison_palette(pal.dark);
    ui.horizontal_wrapped(|ui| {
        if chart_view == AnomalyChartView::MultiAssetZScore
            && segmented_control(
                ui,
                multi_z_metric,
                &[
                    (MultiZMetric::DominantSignedZ, "Dominant Z"),
                    (MultiZMetric::LogReturnPriceZ, "Return Z"),
                    (MultiZMetric::LogVolumeZ, "Volume Z"),
                    (MultiZMetric::RobustMadZ, "Live MAD Z"),
                ],
            )
        {
            actions.comparison_changed = true;
        }

        if ui
            .small_button("Top 4 |Z|")
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Overlay the 4 assets with the strongest current |Z| intensity")
            .clicked()
        {
            let mut idxs: Vec<usize> = (0..trackers.len()).collect();
            idxs.sort_by(|&a, &b| {
                trackers[b]
                    .latest_max_abs_z
                    .total_cmp(&trackers[a].latest_max_abs_z)
            });
            compared_keys.clear();
            for i in idxs.into_iter().take(4) {
                compared_keys.push(tracker_comparison_key(&trackers[i]));
            }
            actions.comparison_changed = true;
        }

        if ui
            .small_button("Top 4 Majors")
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            compared_keys.clear();
            for tr in trackers.iter().filter(|t| t.source.contains("Spot")).take(4) {
                compared_keys.push(tracker_comparison_key(tr));
            }
            actions.comparison_changed = true;
        }

        if ui
            .small_button("Spot vs DEX")
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Compare top spot listings directly against on-chain DEX pools")
            .clicked()
        {
            compared_keys.clear();
            for tr in trackers.iter().filter(|t| t.source.contains("Spot")).take(2) {
                compared_keys.push(tracker_comparison_key(tr));
            }
            for tr in trackers.iter().filter(|t| !t.source.contains("Spot")).take(2) {
                compared_keys.push(tracker_comparison_key(tr));
            }
            if compared_keys.is_empty() {
                for tr in trackers.iter().take(3) {
                    compared_keys.push(tracker_comparison_key(tr));
                }
            }
            actions.comparison_changed = true;
        }

        if ui
            .small_button("Top 8")
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            compared_keys.clear();
            for tr in trackers.iter().take(8) {
                compared_keys.push(tracker_comparison_key(tr));
            }
            actions.comparison_changed = true;
        }

        if ui
            .checkbox(
                pin_selected_in_compare,
                RichText::new("Pin Selected Asset")
                    .size(11.0_f32)
                    .color(pal.text_secondary),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .changed()
        {
            actions.comparison_changed = true;
        }
    });

    let active_indices =
        resolve_compared_tracker_indices(trackers, selected_idx, compared_keys, *pin_selected_in_compare);

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Compare:")
                .size(11.0_f32)
                .strong()
                .color(pal.text_muted),
        );
        for (idx, tr) in trackers.iter().enumerate() {
            let key = tracker_comparison_key(tr);
            let pos_in_active = active_indices.iter().position(|&i| i == idx);
            let is_active = pos_in_active.is_some();
            let series_col = pos_in_active
                .map(|p| cmp_pal[p % cmp_pal.len()])
                .unwrap_or(pal.text_muted);

            let fill = if is_active {
                Color32::from_rgba_unmultiplied(
                    series_col.r(),
                    series_col.g(),
                    series_col.b(),
                    if pal.dark { 46 } else { 30 },
                )
            } else {
                pal.bg_card
            };
            let stroke = if is_active {
                Stroke::new(1.3_f32, series_col)
            } else {
                Stroke::new(1.0_f32, pal.border_subtle)
            };

            let chip_label = if idx == selected_idx {
                format!("★ {}", tr.symbol)
            } else {
                tr.symbol.clone()
            };

            ensure_room_in_row(ui, text_width(ui, &chip_label, 11.5_f32) + 20.0_f32);
            let resp = Frame::NONE
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(11))
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(chip_label)
                            .size(10.8_f32)
                            .strong()
                            .color(if is_active { series_col } else { pal.text_secondary }),
                    );
                })
                .response;

            if resp
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "Toggle {} ({}) comparison series",
                    tr.name, tr.source
                ))
                .clicked()
            {
                toggle_compared_key(compared_keys, &key);
                actions.comparison_changed = true;
            }
        }
    });
}

fn resolve_compared_tracker_indices(
    trackers: &[AssetAnomalyTracker],
    selected_idx: usize,
    compared_keys: &[String],
    pin_selected: bool,
) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    if pin_selected && selected_idx < trackers.len() {
        out.push(selected_idx);
    }
    for key in compared_keys {
        if out.len() >= 8 {
            break;
        }
        if let Some(pos) = trackers.iter().position(|t| tracker_comparison_key(t) == *key) {
            if !out.contains(&pos) {
                out.push(pos);
            }
        }
    }
    if out.is_empty() && !trackers.is_empty() {
        out.push(selected_idx.min(trackers.len() - 1));
    }
    out
}

fn build_global_tick_time_lookup(trackers: &[AssetAnomalyTracker]) -> HashMap<i64, String> {
    let mut map = HashMap::new();
    for tr in trackers {
        for p in &tr.plot_history {
            map.entry(p.tick_index as i64)
                .or_insert_with(|| format_timestamp_hms(&p.timestamp_utc));
        }
    }
    map
}

/// First and last tick index present in a global tick lookup (`(0, 0)` when empty).
fn global_tick_span(map: &HashMap<i64, String>) -> (f64, f64) {
    let lo = map.keys().min().copied().unwrap_or(0);
    let hi = map.keys().max().copied().unwrap_or(0);
    (lo as f64, hi as f64)
}

fn point_z_for_metric(pt: &TickMetricPoint, metric: MultiZMetric) -> f64 {
    match metric {
        MultiZMetric::DominantSignedZ => {
            let candidates = [
                pt.welford_vol_z,
                pt.rolling_vol_z,
                pt.welford_price_z,
                pt.rolling_price_z,
            ];
            candidates
                .into_iter()
                .max_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap_or(0.0)
        }
        MultiZMetric::LogReturnPriceZ => {
            if pt.rolling_price_z.abs() >= pt.welford_price_z.abs() {
                pt.rolling_price_z
            } else {
                pt.welford_price_z
            }
        }
        MultiZMetric::LogVolumeZ => {
            if pt.rolling_vol_z.abs() >= pt.welford_vol_z.abs() {
                pt.rolling_vol_z
            } else {
                pt.welford_vol_z
            }
        }
        MultiZMetric::RobustMadZ => pt.dominant_robust_z(),
    }
}

/// Pre-attentive Cross-Sectional Market Heatmap Tile Grid (P0-3).
fn render_market_heatmap_tiles(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: &mut usize,
    chart_view: &mut AnomalyChartView,
    z_threshold: f64,
) {
    let pal = palette(ui);
    let sort_id = Id::new("market_heatmap_sort_mode");
    let mut sort_mode: HeatmapSort = ui
        .data(|d| d.get_temp(sort_id))
        .unwrap_or(HeatmapSort::VolumeDesc);

    ui.horizontal_wrapped(|ui| {
        section_heading(
            ui,
            "Cross-Market Signal Heatmap Tiles (Color = Signed Z · Border = Threshold Breach)",
            pal.accent_emerald,
        );
        if segmented_control(
            ui,
            &mut sort_mode,
            &[
                (HeatmapSort::VolumeDesc, "By 24h Volume"),
                (HeatmapSort::AbsZDesc, "By |Z| Intensity"),
            ],
        ) {
            ui.data_mut(|d| d.insert_temp(sort_id, sort_mode));
        }
        ui.label(
            RichText::new("Click to select · Double-click to open 3-pane detail chart")
                .size(10.5_f32)
                .color(pal.text_muted),
        );
    });
    ui.add_space(6.0_f32);

    let mut order: Vec<usize> = (0..trackers.len()).collect();
    match sort_mode {
        HeatmapSort::VolumeDesc => {
            order.sort_by(|&a, &b| trackers[b].latest_volume.total_cmp(&trackers[a].latest_volume));
        }
        HeatmapSort::AbsZDesc => {
            order.sort_by(|&a, &b| {
                trackers[b]
                    .latest_max_abs_z
                    .total_cmp(&trackers[a].latest_max_abs_z)
            });
        }
    }

    let max_log_vol = trackers
        .iter()
        .map(|t| t.latest_volume.max(1.0).log10())
        .fold(6.0_f64, f64::max);
    let min_log_vol = trackers
        .iter()
        .map(|t| t.latest_volume.max(1.0).log10())
        .fold(max_log_vol, f64::min);
    let log_span = (max_log_vol - min_log_vol).max(0.5);

    let avail_w = ui.available_width().max(240.0_f32);
    let num_cols = ((avail_w / 192.0_f32).floor() as usize).clamp(2, 5);

    for chunk in order.chunks(num_cols) {
        plain_columns(ui, num_cols, |cols| {
            for (slot, col_ui) in cols.iter_mut().enumerate() {
                let Some(&idx) = chunk.get(slot) else {
                    continue;
                };
                let tr = &trackers[idx];
                let is_sel = idx == *selected_idx;
                let regime = tr.signal_regime(z_threshold);
                let reg_col = regime_color(col_ui, regime);
                let pz = tr.dominant_price_z();
                let vz = tr.dominant_volume_z();

                let intensity = (tr.latest_max_abs_z / (z_threshold * 1.35).max(1.0)).clamp(0.0, 1.0);
                let heat_alpha = if regime.is_breach() {
                    if pal.dark {
                        (44.0 + 48.0 * intensity) as u8
                    } else {
                        (26.0 + 36.0 * intensity) as u8
                    }
                } else if !matches!(regime, SignalRegime::Calm | SignalRegime::Warmup) {
                    if pal.dark { 28 } else { 16 }
                } else {
                    0
                };

                let fill = if heat_alpha > 0 {
                    Color32::from_rgba_unmultiplied(
                        reg_col.r(),
                        reg_col.g(),
                        reg_col.b(),
                        heat_alpha,
                    )
                } else {
                    pal.bg_inset
                };
                let stroke = if is_sel {
                    Stroke::new(2.0_f32, pal.accent_gold)
                } else if regime.is_breach() {
                    Stroke::new(1.6_f32, reg_col)
                } else {
                    Stroke::new(1.0_f32, pal.border_subtle)
                };

                let spark: Vec<f64> = tr
                    .plot_history
                    .iter()
                    .rev()
                    .take(24)
                    .map(|p| p.price_usd)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                let vol_weight = ((tr.latest_volume.max(1.0).log10() - min_log_vol) / log_span)
                    .clamp(0.12, 1.0) as f32;

                let resp = Frame::NONE
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(col_ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(&tr.symbol)
                                    .strong()
                                    .size(12.8_f32)
                                    .color(if is_sel {
                                        pal.text_gold_strong
                                    } else {
                                        pal.text_primary
                                    }),
                            );
                            status_pill(ui, regime.short_tag(), reg_col);
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format_price(tr.latest_price))
                                    .monospace()
                                    .strong()
                                    .size(12.2_f32)
                                    .color(pal.text_primary),
                            );
                            let chg = tr.latest_change_1h;
                            let chg_col = if chg > 0.05 {
                                pal.accent_emerald
                            } else if chg < -0.05 {
                                pal.accent_crimson
                            } else {
                                pal.text_muted
                            };
                            ui.label(
                                RichText::new(format!("{chg:+.2}%"))
                                    .monospace()
                                    .size(10.5_f32)
                                    .strong()
                                    .color(chg_col),
                            );
                        });
                        let sp_w = ui.available_width().max(60.0_f32);
                        mini_sparkline(ui, &spark, None, Vec2::new(sp_w, 20.0_f32), "");
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("PriceZ {pz:+.1}σ · VolZ {vz:+.1}σ"))
                                    .monospace()
                                    .size(9.8_f32)
                                    .color(pal.text_secondary),
                            );
                        });
                        // Volume scale bar indicating liquidity depth weight
                        let (v_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width().max(40.0_f32), 3.5_f32),
                            Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(v_rect, CornerRadius::same(2), pal.bg_canvas);
                        let vw = v_rect.width() * vol_weight;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                v_rect.min,
                                egui::pos2(v_rect.left() + vw, v_rect.bottom()),
                            ),
                            CornerRadius::same(2),
                            pal.accent_gold_metallic,
                        );
                    })
                    .response;

                let interact = resp
                    .interact(Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!(
                        "{} ({})\nPrice: {} · 24h Vol: {}\n1h {:+.2}% · 24h {:+.2}%\nPrice Z {:+.2}σ · Vol Z {:+.2}σ\nClick: Select / Double-click: Open 3-pane chart",
                        tr.name,
                        tr.source,
                        format_price(tr.latest_price),
                        format_usd_compact(tr.latest_volume),
                        tr.latest_change_1h,
                        tr.latest_change_24h,
                        pz,
                        vz
                    ));
                if interact.double_clicked() {
                    *selected_idx = idx;
                    *chart_view = AnomalyChartView::Dual;
                } else if interact.clicked() {
                    *selected_idx = idx;
                }
            }
        });
        ui.add_space(6.0_f32);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_multi_asset_zscore_plot(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: usize,
    compared_keys: &[String],
    pin_selected: bool,
    metric: MultiZMetric,
    z_threshold: f64,
    height: f32,
) {
    let pal = palette(ui);
    let cmp_pal = comparison_palette(pal.dark);
    let metric_title = match metric {
        MultiZMetric::DominantSignedZ => "Multi-Asset Dominant Signed Z-Score Comparison",
        MultiZMetric::LogReturnPriceZ => "Multi-Asset Log-Return Z-Score Comparison",
        MultiZMetric::LogVolumeZ => "Multi-Asset Log-Volume Z-Score Comparison",
        MultiZMetric::RobustMadZ => "Multi-Asset Live Robust MAD Z-Score Comparison",
    };
    let active = resolve_compared_tracker_indices(trackers, selected_idx, compared_keys, pin_selected);

    ui.horizontal_wrapped(|ui| {
        section_heading(ui, metric_title, pal.accent_gold);
        ui.label(
            RichText::new(format!(
                "{} assets overlaid · Threshold ±{z_threshold:.1}σ (click legend to toggle series)",
                active.len()
            ))
            .size(11.0_f32)
            .color(pal.text_muted),
        );
    });

    let time_map_axis = build_global_tick_time_lookup(trackers);
    let time_map_hover = time_map_axis.clone();
    let (first_tick, last_tick) = global_tick_span(&time_map_axis);
    let legend_room_x =
        legend_headroom_x(first_tick, last_tick, ui.available_width(), PLOT_LEGEND_RESERVE_PX);

    Plot::new("multi_asset_zscore_comparison_plot")
        .height(height.max(150.0_f32))
        .legend(Legend::default())
        .include_x(legend_room_x)
        .y_axis_label("Z-Score (σ)")
        .x_axis_label("Time (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 && tick as f64 <= last_tick {
                if let Some(hms) = time_map_axis.get(&tick) {
                    return format!("{hms}\n(#{tick})");
                }
                return format!("#{tick}");
            }
            String::new()
        })
        .label_formatter(move |name, pt| {
            let tick = pt.x.round() as i64;
            let time_str = time_map_hover
                .get(&tick)
                .map(|s| format!("{s} UTC (Tick #{tick})"))
                .unwrap_or_else(|| format!("Tick #{:.0}", pt.x));
            if name.is_empty() {
                format!("{time_str}\n{:+.2}σ", pt.y)
            } else {
                format!("{name}\n{time_str}\n{:+.2}σ", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(z_threshold)
                    .name(format!("Upper Alert (+{z_threshold:.1}σ)"))
                    .color(pal.accent_emerald)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(-z_threshold)
                    .name(format!("Lower Alert (-{z_threshold:.1}σ)"))
                    .color(pal.accent_crimson)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(0.0)
                    .color(pal.border_strong)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );

            for (rank, &idx) in active.iter().enumerate() {
                let tr = &trackers[idx];
                let col = cmp_pal[rank % cmp_pal.len()];
                let is_sel = idx == selected_idx;
                let pts: PlotPoints = tr
                    .plot_history
                    .iter()
                    .map(|p| [p.tick_index as f64, point_z_for_metric(p, metric)])
                    .collect();
                let mut line = Line::new(pts)
                    .name(format!("{} ({})", tr.symbol, tr.source))
                    .color(col)
                    .width(if is_sel { 2.8_f32 } else { 2.0_f32 });
                if !tr.source.contains("Spot") {
                    line = line.style(LineStyle::Dashed { length: 7.5_f32 });
                }
                plot_ui.line(line);
            }
        });
}

fn render_multi_relative_price_plot(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: usize,
    compared_keys: &[String],
    pin_selected: bool,
    height: f32,
) {
    let pal = palette(ui);
    let cmp_pal = comparison_palette(pal.dark);
    let active = resolve_compared_tracker_indices(trackers, selected_idx, compared_keys, pin_selected);
    ui.horizontal_wrapped(|ui| {
        section_heading(
            ui,
            "Multi-Asset Relative Return (%) Comparison (Start = 0.00%)",
            pal.accent_cyan,
        );
        ui.label(
            RichText::new("Compare relative strength and decoupling across assets at different price scales (BTC · ETH · Alts · DEX)")
                .size(11.0_f32)
                .color(pal.text_muted),
        );
    });

    let time_map_axis = build_global_tick_time_lookup(trackers);
    let time_map_hover = time_map_axis.clone();
    let (first_tick, last_tick) = global_tick_span(&time_map_axis);
    let legend_room_x =
        legend_headroom_x(first_tick, last_tick, ui.available_width(), PLOT_LEGEND_RESERVE_PX);

    Plot::new("multi_asset_relative_return_plot")
        .height(height.max(150.0_f32))
        .legend(Legend::default())
        .include_x(legend_room_x)
        .y_axis_label("Cumulative Relative Return (%)")
        .x_axis_label("Time (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 && tick as f64 <= last_tick {
                if let Some(hms) = time_map_axis.get(&tick) {
                    return format!("{hms}\n(#{tick})");
                }
                return format!("#{tick}");
            }
            String::new()
        })
        .label_formatter(move |name, pt| {
            let tick = pt.x.round() as i64;
            let time_str = time_map_hover
                .get(&tick)
                .map(|s| format!("{s} UTC (Tick #{tick})"))
                .unwrap_or_else(|| format!("Tick #{:.0}", pt.x));
            if name.is_empty() {
                format!("{time_str}\nRel. Return: {:+.3}%", pt.y)
            } else {
                format!("{name}\n{time_str}\nRel. Return: {:+.3}%", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(0.0)
                    .name("Baseline (0.00%)")
                    .color(pal.border_strong)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );

            for (rank, &idx) in active.iter().enumerate() {
                let tr = &trackers[idx];
                let Some(base_price) = tr.plot_history.front().map(|p| p.price_usd).filter(|&p| p > 1e-12) else {
                    continue;
                };
                let col = cmp_pal[rank % cmp_pal.len()];
                let is_sel = idx == selected_idx;
                let latest_pct = ((tr.latest_price / base_price) - 1.0) * 100.0;
                let pts: PlotPoints = tr
                    .plot_history
                    .iter()
                    .map(|p| [p.tick_index as f64, ((p.price_usd / base_price) - 1.0) * 100.0])
                    .collect();

                let mut line = Line::new(pts)
                    .name(format!("{} ({:+.2}%)", tr.symbol, latest_pct))
                    .color(col)
                    .width(if is_sel { 2.8_f32 } else { 2.0_f32 });
                if !tr.source.contains("Spot") {
                    line = line.style(LineStyle::Dashed { length: 7.5_f32 });
                }
                plot_ui.line(line);
            }
        });
}

fn render_multi_volume_ratio_plot(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: usize,
    compared_keys: &[String],
    pin_selected: bool,
    height: f32,
) {
    let pal = palette(ui);
    let cmp_pal = comparison_palette(pal.dark);
    let active = resolve_compared_tracker_indices(trackers, selected_idx, compared_keys, pin_selected);
    ui.horizontal_wrapped(|ui| {
        section_heading(
            ui,
            "Multi-Asset Volume Surge Ratio (x) Comparison",
            pal.accent_emerald,
        );
        ui.label(
            RichText::new("Compares current 24h volume against each asset's cumulative mean (1.00x = baseline)")
                .size(11.0_f32)
                .color(pal.text_muted),
        );
    });

    let time_map_axis = build_global_tick_time_lookup(trackers);
    let time_map_hover = time_map_axis.clone();
    let (first_tick, last_tick) = global_tick_span(&time_map_axis);
    let legend_room_x =
        legend_headroom_x(first_tick, last_tick, ui.available_width(), PLOT_LEGEND_RESERVE_PX);

    Plot::new("multi_asset_volume_ratio_plot")
        .height(height.max(150.0_f32))
        .legend(Legend::default())
        .include_x(legend_room_x)
        .y_axis_label("Volume vs Mean (x)")
        .x_axis_label("Time (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 && tick as f64 <= last_tick {
                if let Some(hms) = time_map_axis.get(&tick) {
                    return format!("{hms}\n(#{tick})");
                }
                return format!("#{tick}");
            }
            String::new()
        })
        .label_formatter(move |name, pt| {
            let tick = pt.x.round() as i64;
            let time_str = time_map_hover
                .get(&tick)
                .map(|s| format!("{s} UTC (Tick #{tick})"))
                .unwrap_or_else(|| format!("Tick #{:.0}", pt.x));
            if name.is_empty() {
                format!("{time_str}\nvs Mean: {:.2}x", pt.y)
            } else {
                format!("{name}\n{time_str}\nvs Mean: {:.2}x", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(1.0)
                    .name("Baseline Mean (1.00x)")
                    .color(pal.border_strong)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );

            for (rank, &idx) in active.iter().enumerate() {
                let tr = &trackers[idx];
                let col = cmp_pal[rank % cmp_pal.len()];
                let is_sel = idx == selected_idx;
                let pts: PlotPoints = tr
                    .plot_history
                    .iter()
                    .map(|p| {
                        let base = p.welford_vol_mean.max(1.0);
                        [p.tick_index as f64, p.volume_24h_usd / base]
                    })
                    .collect();

                let cur_ratio = tr.latest_volume / tr.volume_welford.mean().max(1.0);
                let mut line = Line::new(pts)
                    .name(format!("{} ({:.2}x)", tr.symbol, cur_ratio))
                    .color(col)
                    .width(if is_sel { 2.8_f32 } else { 2.0_f32 });
                if !tr.source.contains("Spot") {
                    line = line.style(LineStyle::Dashed { length: 7.5_f32 });
                }
                plot_ui.line(line);
            }
        });
}

fn render_cross_sectional_quadrant_plot(
    ui: &mut Ui,
    trackers: &[AssetAnomalyTracker],
    selected_idx: &mut usize,
    z_threshold: f64,
    height: f32,
) {
    let pal = palette(ui);
    let trail_id = Id::new("quadrant_show_comet_trails");
    let mut show_trails: bool = ui.data(|d| d.get_temp(trail_id)).unwrap_or(true);

    ui.horizontal_wrapped(|ui| {
        section_heading(
            ui,
            "Cross-Sectional Quadrant Map (X: Volume Z × Y: Return Z)",
            pal.accent_violet,
        );
        if ui
            .checkbox(
                &mut show_trails,
                RichText::new("Comet Trails (6-Tick Momentum)")
                    .size(10.8_f32)
                    .color(pal.text_secondary),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .changed()
        {
            ui.data_mut(|d| d.insert_temp(trail_id, show_trails));
        }
        ui.label(
            RichText::new("Bubble size = 24h volume scale · Tail = trajectory · Click dot to select")
                .size(10.5_f32)
                .color(pal.text_muted),
        );
    });

    #[derive(Clone)]
    struct QuadMeta {
        idx: usize,
        x: f64,
        y: f64,
        symbol: String,
        source: String,
        price_usd: f64,
        vol_usd: f64,
        regime: SignalRegime,
        trail: Vec<[f64; 2]>,
    }

    let mut metas = Vec::with_capacity(trackers.len());
    for (idx, tr) in trackers.iter().enumerate() {
        let trail: Vec<[f64; 2]> = tr
            .plot_history
            .iter()
            .rev()
            .take(6)
            .map(|p| {
                let vx = if p.rolling_vol_z.abs() >= p.welford_vol_z.abs() {
                    p.rolling_vol_z
                } else {
                    p.welford_vol_z
                };
                let py = if p.rolling_price_z.abs() >= p.welford_price_z.abs() {
                    p.rolling_price_z
                } else {
                    p.welford_price_z
                };
                [vx, py]
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();

        metas.push(QuadMeta {
            idx,
            x: tr.dominant_volume_z(),
            y: tr.dominant_price_z(),
            symbol: tr.symbol.clone(),
            source: tr.source.clone(),
            price_usd: tr.latest_price,
            vol_usd: tr.latest_volume,
            regime: tr.signal_regime(z_threshold),
            trail,
        });
    }
    let metas_hover = metas.clone();

    let plot_resp = Plot::new("cross_sectional_quadrant_map")
        .height(height.max(155.0_f32))
        .legend(Legend::default())
        .x_axis_label("Log-Volume Z-Score (σ)")
        .y_axis_label("Log-Return Z-Score (σ)")
        .label_formatter(move |name, pt| {
            if let Some(best) = metas_hover
                .iter()
                .filter(|m| (m.x - pt.x).hypot(m.y - pt.y) < 0.45)
                .min_by(|a, b| {
                    (a.x - pt.x)
                        .hypot(a.y - pt.y)
                        .total_cmp(&(b.x - pt.x).hypot(b.y - pt.y))
                })
            {
                return format!(
                    "{} ({}) [{}]\nPrice: {}  |  24h Volume: {}\nVolume Z: {:+.2}σ  |  Return Z: {:+.2}σ",
                    best.symbol,
                    best.source,
                    best.regime.short_tag(),
                    format_price(best.price_usd),
                    format_usd_compact(best.vol_usd),
                    best.x,
                    best.y
                );
            }
            if name.is_empty() {
                format!("Volume Z: {:+.2}σ\nReturn Z: {:+.2}σ", pt.x, pt.y)
            } else {
                format!("{name}\nVolume Z: {:+.2}σ · Return Z: {:+.2}σ", pt.x, pt.y)
            }
        })
        .show(ui, |plot_ui| {
            let box_pts = vec![
                [-z_threshold, -z_threshold],
                [z_threshold, -z_threshold],
                [z_threshold, z_threshold],
                [-z_threshold, z_threshold],
            ];
            plot_ui.polygon(
                Polygon::new(box_pts)
                    .name(format!("Normal Zone (±{z_threshold:.1}σ)"))
                    .fill_color(Color32::from_rgba_unmultiplied(
                        pal.accent_slate.r(),
                        pal.accent_slate.g(),
                        pal.accent_slate.b(),
                        if pal.dark { 22 } else { 15 },
                    ))
                    .stroke(Stroke::new(1.1_f32, pal.border_strong)),
            );
            plot_ui.hline(
                HLine::new(0.0)
                    .color(pal.border_strong)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );
            plot_ui.vline(
                VLine::new(0.0)
                    .color(pal.border_strong)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );

            // Semantic 4-quadrant watermarks anchored just outside the normal threshold box
            let wm_x = z_threshold * 1.12;
            let wm_y = z_threshold * 1.12;
            for (wx, wy, txt, col) in [
                (wm_x, wm_y, "↗ High-Volume Breakout (Accumulation)", pal.accent_emerald),
                (wm_x, -wm_y, "↘ High-Volume Selloff (Capitulation)", pal.accent_crimson),
                (-wm_x, wm_y, "↖ Thin-Volume Drift Up", pal.accent_cyan),
                (-wm_x, -wm_y, "↙ Quiet Pullback · Low Activity", pal.text_muted),
            ] {
                plot_ui.text(Text::new(
                    PlotPoint::new(wx, wy),
                    RichText::new(txt).size(10.0_f32).strong().color(
                        Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 190),
                    ),
                ));
            }

            // Comet trails for selected asset and watch/anomaly assets
            if show_trails {
                for m in &metas {
                    let notable = m.idx == *selected_idx
                        || m.regime.is_breach()
                        || !matches!(m.regime, SignalRegime::Calm | SignalRegime::Warmup);
                    if !notable || m.trail.len() < 2 {
                        continue;
                    }
                    let base_col = if m.idx == *selected_idx {
                        pal.accent_gold
                    } else {
                        regime_color_pal(pal, m.regime)
                    };
                    let seg_cnt = m.trail.len() - 1;
                    for (s, win) in m.trail.windows(2).enumerate() {
                        let frac = (s + 1) as f32 / seg_cnt as f32;
                        let alpha = (35.0 + 165.0 * frac) as u8;
                        let width = 1.0_f32 + 1.6_f32 * frac;
                        plot_ui.line(
                            Line::new(vec![win[0], win[1]])
                                .color(Color32::from_rgba_unmultiplied(
                                    base_col.r(),
                                    base_col.g(),
                                    base_col.b(),
                                    alpha,
                                ))
                                .width(width),
                        );
                    }
                }
            }

            for m in &metas {
                let is_sel = m.idx == *selected_idx;
                let is_dex = !m.source.contains("Spot");
                let radius = ((m.vol_usd.max(1e5).log10() - 5.0) * 1.15).clamp(4.8, 11.2) as f32;
                let col = if is_sel {
                    pal.accent_gold
                } else if m.regime.is_breach() {
                    regime_color_pal(pal, m.regime)
                } else if is_dex {
                    pal.accent_violet
                } else {
                    pal.accent_cyan
                };
                let shape = if is_dex {
                    MarkerShape::Diamond
                } else {
                    MarkerShape::Circle
                };
                plot_ui.points(
                    Points::new(vec![[m.x, m.y]])
                        .name(format!("{} [{}]", m.symbol, m.regime.short_tag()))
                        .shape(shape)
                        .radius(if is_sel { radius + 2.0_f32 } else { radius })
                        .color(col),
                );

                let lbl_col = if is_sel {
                    pal.text_gold_strong
                } else if m.regime.is_breach() {
                    regime_color_pal(pal, m.regime)
                } else {
                    pal.text_primary
                };
                plot_ui.text(
                    Text::new(
                        PlotPoint::new(m.x, m.y + 0.17),
                        RichText::new(&m.symbol).size(10.5_f32).strong().color(lbl_col),
                    )
                    .highlight(is_sel),
                );
            }
        });

    if plot_resp.response.clicked() {
        if let Some(pos) = plot_resp.response.interact_pointer_pos() {
            let pt = plot_resp.transform.value_from_position(pos);
            if let Some(best) = metas
                .iter()
                .min_by(|a, b| {
                    (a.x - pt.x)
                        .hypot(a.y - pt.y)
                        .total_cmp(&(b.x - pt.x).hypot(b.y - pt.y))
                })
            {
                if (best.x - pt.x).hypot(best.y - pt.y) < 0.85 {
                    *selected_idx = best.idx;
                }
            }
        }
    }
}

fn build_tick_time_lookup(tr: &AssetAnomalyTracker) -> HashMap<i64, String> {
    tr.plot_history
        .iter()
        .map(|p| (p.tick_index as i64, format_timestamp_hms(&p.timestamp_utc)))
        .collect()
}

/// Synchronized Real-Time Price + Volatility Band + Anomaly Event Pins + User Alert Guidelines (P0-2 & P2).
fn render_price_band_and_pins_plot(
    ui: &mut Ui,
    tr: &AssetAnomalyTracker,
    z_threshold: f64,
    custom_rules: &[CustomAlertRule],
    height: f32,
    link_id: Id,
) {
    let pal = palette(ui);
    let breach_cnt = tr
        .plot_history
        .iter()
        .filter(|p| p.max_abs_z >= z_threshold)
        .count();

    ui.horizontal_wrapped(|ui| {
        section_heading(
            ui,
            "Live Price · Rolling Volatility Band & Anomaly Pins",
            pal.accent_cyan,
        );
        if breach_cnt > 0 {
            status_pill(
                ui,
                &format!("{breach_cnt} Pins"),
                pal.accent_amber,
            );
        }
        ui.label(
            RichText::new("▲Surge Pin · ▼Drop Pin · ◆Vol Pin · Dashed = Custom Price Alert")
                .size(10.6_f32)
                .color(pal.text_muted),
        );
    });

    let price_pts: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.price_usd])
        .collect();
    let rolling_mean_pts: PlotPoints = tr
        .plot_history
        .iter()
        .filter(|p| p.rolling_price_mean > 0.0)
        .map(|p| [p.tick_index as f64, p.rolling_price_mean])
        .collect();
    let upper_pts: Vec<[f64; 2]> = tr
        .plot_history
        .iter()
        .filter(|p| p.rolling_price_mean > 0.0)
        .map(|p| {
            [
                p.tick_index as f64,
                p.rolling_price_mean + z_threshold * p.rolling_price_std,
            ]
        })
        .collect();
    let lower_pts: Vec<[f64; 2]> = tr
        .plot_history
        .iter()
        .filter(|p| p.rolling_price_mean > 0.0)
        .map(|p| {
            [
                p.tick_index as f64,
                (p.rolling_price_mean - z_threshold * p.rolling_price_std).max(0.0),
            ]
        })
        .collect();

    let mut band_poly: Vec<[f64; 2]> = Vec::with_capacity(upper_pts.len() + lower_pts.len());
    band_poly.extend_from_slice(&upper_pts);
    for &pt in lower_pts.iter().rev() {
        band_poly.push(pt);
    }

    let mut up_pins = Vec::new();
    let mut down_pins = Vec::new();
    let mut vol_pins = Vec::new();
    let mut gap_ticks = Vec::new();
    let mut pin_lookup: HashMap<i64, (f64, f64, f64, f64)> = HashMap::new();

    for p in &tr.plot_history {
        if p.gap_reset {
            gap_ticks.push(p.tick_index as f64);
        }
        if p.max_abs_z >= z_threshold {
            let pz = if p.rolling_price_z.abs() >= p.welford_price_z.abs() {
                p.rolling_price_z
            } else {
                p.welford_price_z
            };
            let vz = if p.rolling_vol_z.abs() >= p.welford_vol_z.abs() {
                p.rolling_vol_z
            } else {
                p.welford_vol_z
            };
            pin_lookup.insert(p.tick_index as i64, (p.price_usd, p.log_return_bps, pz, vz));
            if pz.abs() >= z_threshold {
                if pz >= 0.0 {
                    up_pins.push([p.tick_index as f64, p.price_usd]);
                } else {
                    down_pins.push([p.tick_index as f64, p.price_usd]);
                }
            } else {
                vol_pins.push([p.tick_index as f64, p.price_usd]);
            }
        }
    }

    // Collect matching custom price/reference alert horizontal lines (P2)
    let mut alert_hlines: Vec<(f64, String, Color32)> = Vec::new();
    for rule in custom_rules {
        if !rule.enabled || !matches_symbol_filter(&rule.symbol_filter, &tr.symbol) {
            continue;
        }
        let tag = if rule.name.trim().is_empty() {
            "Alert Target".to_string()
        } else {
            rule.name.trim().to_string()
        };
        match rule.metric {
            CustomMetric::PriceUsd if rule.threshold > 0.0 => {
                let col = match rule.comparator {
                    CustomComparator::AtLeast => pal.accent_emerald,
                    CustomComparator::AtMost => pal.accent_crimson,
                    CustomComparator::AbsAtLeast => pal.accent_amber,
                };
                alert_hlines.push((
                    rule.threshold,
                    format!("{tag} ({})", format_price(rule.threshold)),
                    col,
                ));
            }
            CustomMetric::ChangeFromReferencePct if rule.reference_price > 0.0 => {
                alert_hlines.push((
                    rule.reference_price,
                    format!("Ref Price ({})", format_price(rule.reference_price)),
                    pal.accent_gold,
                ));
                let frac = rule.threshold / 100.0;
                match rule.comparator {
                    CustomComparator::AtLeast | CustomComparator::AtMost => {
                        let target = rule.reference_price * (1.0 + frac);
                        if target > 0.0 {
                            alert_hlines.push((
                                target,
                                format!("{tag} ({:+.1}% → {})", rule.threshold, format_price(target)),
                                if frac >= 0.0 {
                                    pal.accent_emerald
                                } else {
                                    pal.accent_crimson
                                },
                            ));
                        }
                    }
                    CustomComparator::AbsAtLeast => {
                        let up_t = rule.reference_price * (1.0 + frac.abs());
                        let dn_t = rule.reference_price * (1.0 - frac.abs());
                        alert_hlines.push((
                            up_t,
                            format!("{tag} Upper (+{:.1}%)", rule.threshold.abs()),
                            pal.accent_emerald,
                        ));
                        if dn_t > 0.0 {
                            alert_hlines.push((
                                dn_t,
                                format!("{tag} Lower (-{:.1}%)", rule.threshold.abs()),
                                pal.accent_crimson,
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let time_map_axis = build_tick_time_lookup(tr);
    let time_map_hover = time_map_axis.clone();
    let (first_tick, last_tick) = tick_span(tr);
    let legend_room_x =
        legend_headroom_x(first_tick, last_tick, ui.available_width(), PLOT_LEGEND_RESERVE_PX);

    Plot::new("price_band_and_pins_plot")
        .height(height)
        .legend(Legend::default())
        .include_x(legend_room_x)
        .link_axis(link_id, [true, false])
        .link_cursor(link_id, [true, false])
        .y_axis_label("Price (USD)")
        .x_axis_label("Time (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 && tick as f64 <= last_tick {
                if let Some(hms) = time_map_axis.get(&tick) {
                    return format!("{hms}\n(#{tick})");
                }
                return format!("#{tick}");
            }
            String::new()
        })
        .label_formatter(move |name, pt| {
            let tick = pt.x.round() as i64;
            let time_str = time_map_hover
                .get(&tick)
                .map(|s| format!("{s} UTC (Tick #{tick})"))
                .unwrap_or_else(|| format!("Tick #{:.0}", pt.x));
            if let Some(&(price, bps, pz, vz)) = pin_lookup.get(&tick) {
                if (pt.y - price).abs() <= price.abs() * 0.01 + 1e-6 {
                    return format!(
                        "[Anomaly Event] {time_str}\nPrice: {} ({:+.1} bps)\nPrice Z: {:+.2}σ · Volume Z: {:+.2}σ",
                        format_price(price),
                        bps,
                        pz,
                        vz
                    );
                }
            }
            if name.is_empty() {
                format!("{time_str}\n{}", format_price(pt.y))
            } else {
                format!("{name}\n{time_str}\n{}", format_price(pt.y))
            }
        })
        .show(ui, |plot_ui| {
            if band_poly.len() >= 4 {
                plot_ui.polygon(
                    Polygon::new(band_poly)
                        .name(format!("Rolling Volatility Band (±{z_threshold:.1}σ)"))
                        .fill_color(Color32::from_rgba_unmultiplied(
                            pal.accent_gold.r(),
                            pal.accent_gold.g(),
                            pal.accent_gold.b(),
                            if pal.dark { 24 } else { 18 },
                        ))
                        .stroke(Stroke::new(
                            0.9_f32,
                            Color32::from_rgba_unmultiplied(
                                pal.accent_gold.r(),
                                pal.accent_gold.g(),
                                pal.accent_gold.b(),
                                90,
                            ),
                        )),
                );
            }
            plot_ui.line(
                Line::new(rolling_mean_pts)
                    .name("Rolling Mean Price")
                    .color(pal.accent_gold)
                    .style(LineStyle::Dotted { spacing: 4.5_f32 })
                    .width(1.4_f32),
            );
            plot_ui.line(
                Line::new(price_pts)
                    .name("Live Price")
                    .color(pal.accent_cyan)
                    .width(2.4_f32),
            );

            for gt in gap_ticks {
                plot_ui.vline(
                    VLine::new(gt)
                        .name("Gap Reset")
                        .color(pal.accent_amber)
                        .style(LineStyle::Dotted { spacing: 3.5_f32 }),
                );
            }
            for (y_val, lbl, col) in alert_hlines {
                plot_ui.hline(
                    HLine::new(y_val)
                        .name(lbl)
                        .color(col)
                        .style(LineStyle::Dashed { length: 6.5_f32 })
                        .width(1.5_f32),
                );
            }

            if !up_pins.is_empty() {
                plot_ui.points(
                    Points::new(up_pins)
                        .name("▲ Upside Anomaly Pin")
                        .shape(MarkerShape::Up)
                        .radius(6.8_f32)
                        .color(pal.accent_emerald),
                );
            }
            if !down_pins.is_empty() {
                plot_ui.points(
                    Points::new(down_pins)
                        .name("▼ Downside Anomaly Pin")
                        .shape(MarkerShape::Down)
                        .radius(6.8_f32)
                        .color(pal.accent_crimson),
                );
            }
            if !vol_pins.is_empty() {
                plot_ui.points(
                    Points::new(vol_pins)
                        .name("◆ Volume Spike Pin")
                        .shape(MarkerShape::Diamond)
                        .radius(6.2_f32)
                        .color(pal.accent_amber),
                );
            }
        });
}

fn render_zscore_plot(
    ui: &mut Ui,
    tr: &AssetAnomalyTracker,
    z_threshold: f64,
    custom_rules: &[CustomAlertRule],
    height: f32,
    link_id: Id,
) {
    let pal = palette(ui);
    ui.horizontal_wrapped(|ui| {
        section_heading(ui, "Live 4-Channel Z-Score Series", pal.accent_gold);
        ui.label(
            RichText::new(format!("Upper +{z_threshold:.1}σ (Green) / Lower -{z_threshold:.1}σ (Red)"))
                .size(11.0_f32)
                .color(pal.text_muted),
        );
    });

    let welford_vol_z: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.welford_vol_z])
        .collect();
    let rolling_vol_z: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.rolling_vol_z])
        .collect();
    let welford_price_z: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.welford_price_z])
        .collect();
    let rolling_price_z: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.rolling_price_z])
        .collect();

    let custom_z_lines: Vec<(f64, String)> = custom_rules
        .iter()
        .filter(|r| {
            r.enabled
                && r.metric == CustomMetric::ZScore
                && matches_symbol_filter(&r.symbol_filter, &tr.symbol)
        })
        .map(|r| (r.threshold, r.describe()))
        .collect();

    let time_map_axis = build_tick_time_lookup(tr);
    let time_map_hover = time_map_axis.clone();
    let (first_tick, last_tick) = tick_span(tr);
    let legend_room_x =
        legend_headroom_x(first_tick, last_tick, ui.available_width(), PLOT_LEGEND_RESERVE_PX);

    Plot::new("zscore_series_plot")
        .height(height)
        .legend(Legend::default())
        .include_x(legend_room_x)
        .link_axis(link_id, [true, false])
        .link_cursor(link_id, [true, false])
        .y_axis_label("Z-Score (σ)")
        .x_axis_label("Time (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 && tick as f64 <= last_tick {
                if let Some(hms) = time_map_axis.get(&tick) {
                    return format!("{hms}\n(#{tick})");
                }
                return format!("#{tick}");
            }
            String::new()
        })
        .label_formatter(move |name, pt| {
            let tick = pt.x.round() as i64;
            let time_str = time_map_hover
                .get(&tick)
                .map(|s| format!("{s} UTC (Tick #{tick})"))
                .unwrap_or_else(|| format!("Tick #{:.0}", pt.x));
            if name.is_empty() {
                format!("{time_str}\nZ-Score: {:+.2}σ", pt.y)
            } else {
                format!("{name}\n{time_str}\n{:+.2}σ", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(z_threshold)
                    .name(format!("Upper Alert (+{z_threshold:.1}σ)"))
                    .color(pal.accent_emerald)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(-z_threshold)
                    .name(format!("Lower Alert (-{z_threshold:.1}σ)"))
                    .color(pal.accent_crimson)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(0.0)
                    .color(pal.border_strong)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );
            for (zv, desc) in custom_z_lines {
                plot_ui.hline(
                    HLine::new(zv)
                        .name(format!("Rule Alert ({desc})"))
                        .color(pal.accent_amber)
                        .style(LineStyle::Dotted { spacing: 3.5_f32 }),
                );
            }
            plot_ui.line(
                Line::new(welford_vol_z)
                    .name("Welford Log-Vol Z")
                    .color(pal.accent_amber)
                    .width(2.2_f32),
            );
            plot_ui.line(
                Line::new(rolling_vol_z)
                    .name("Rolling Log-Vol Z")
                    .color(pal.accent_gold)
                    .width(1.9_f32),
            );
            plot_ui.line(
                Line::new(welford_price_z)
                    .name("Welford Log-Return Z")
                    .color(pal.accent_rose)
                    .style(LineStyle::Dashed { length: 7.0_f32 })
                    .width(1.8_f32),
            );
            plot_ui.line(
                Line::new(rolling_price_z)
                    .name("Rolling Log-Return Z")
                    .color(pal.accent_cyan)
                    .width(2.1_f32),
            );
        });
}

fn render_volume_band_plot(
    ui: &mut Ui,
    tr: &AssetAnomalyTracker,
    z_threshold: f64,
    height: f32,
    link_id: Id,
) {
    let pal = palette(ui);
    ui.horizontal_wrapped(|ui| {
        section_heading(ui, "24h Volume vs Rolling Mean Band ($M)", pal.accent_emerald);
        ui.label(
            RichText::new("Excursions beyond ±Zσ around the rolling baseline indicate abnormal volume surges")
                .size(11.0_f32)
                .color(pal.text_muted),
        );
    });

    let scale = 1_000_000.0;
    let vol_pts: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.volume_24h_usd / scale])
        .collect();
    let rolling_mean_pts: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.rolling_vol_mean / scale])
        .collect();
    let welford_mean_pts: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| [p.tick_index as f64, p.welford_vol_mean / scale])
        .collect();
    let upper_pts: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| {
            [
                p.tick_index as f64,
                (p.rolling_vol_mean + z_threshold * p.rolling_vol_std) / scale,
            ]
        })
        .collect();
    let lower_pts: PlotPoints = tr
        .plot_history
        .iter()
        .map(|p| {
            [
                p.tick_index as f64,
                (p.rolling_vol_mean - z_threshold * p.rolling_vol_std).max(0.0) / scale,
            ]
        })
        .collect();

    let time_map_axis = build_tick_time_lookup(tr);
    let time_map_hover = time_map_axis.clone();
    let (first_tick, last_tick) = tick_span(tr);
    let legend_room_x =
        legend_headroom_x(first_tick, last_tick, ui.available_width(), PLOT_LEGEND_RESERVE_PX);

    Plot::new("volume_band_series_plot")
        .height(height)
        .legend(Legend::default())
        .include_x(legend_room_x)
        .link_axis(link_id, [true, false])
        .link_cursor(link_id, [true, false])
        .y_axis_label("Volume ($M)")
        .x_axis_label("Time (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 && tick as f64 <= last_tick {
                if let Some(hms) = time_map_axis.get(&tick) {
                    return format!("{hms}\n(#{tick})");
                }
                return format!("#{tick}");
            }
            String::new()
        })
        .label_formatter(move |name, pt| {
            let tick = pt.x.round() as i64;
            let time_str = time_map_hover
                .get(&tick)
                .map(|s| format!("{s} UTC (Tick #{tick})"))
                .unwrap_or_else(|| format!("Tick #{:.0}", pt.x));
            if name.is_empty() {
                format!("{time_str}\nVolume: ${:.2}M", pt.y)
            } else {
                format!("{name}\n{time_str}\n${:.2}M", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.line(
                Line::new(vol_pts)
                    .name("Live 24h Volume")
                    .color(pal.accent_emerald)
                    .width(2.4_f32),
            );
            plot_ui.line(
                Line::new(rolling_mean_pts)
                    .name("Rolling Mean (Band Center)")
                    .color(pal.accent_gold)
                    .width(1.9_f32),
            );
            plot_ui.line(
                Line::new(welford_mean_pts)
                    .name("Long-Run Mean (Welford)")
                    .color(pal.text_muted)
                    .style(LineStyle::Dotted { spacing: 4.5_f32 })
                    .width(1.4_f32),
            );
            plot_ui.line(
                Line::new(upper_pts)
                    .name(format!("Upper Band (+{z_threshold:.1}σ)"))
                    .color(pal.accent_amber)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.line(
                Line::new(lower_pts)
                    .name(format!("Lower Band (-{z_threshold:.1}σ)"))
                    .color(pal.accent_amber)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_visible_watchlist_respects_filter_and_sort_order() {
        let mut a = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 10);
        a.latest_price = 96_000.0;
        a.latest_max_abs_z = 1.2;

        let mut b =
            AssetAnomalyTracker::new("WETH/USDC".into(), "Uniswap".into(), "DEX Uniswap".into(), 10);
        b.latest_price = 3_400.0;
        b.latest_max_abs_z = 3.6;

        let trackers = vec![a, b];

        let all = compute_visible_watchlist_indices(
            &trackers,
            2.5,
            WatchlistFilter::All,
            WatchlistSortState::default(),
            "",
        );
        assert_eq!(all, vec![1, 0]);

        let dex = compute_visible_watchlist_indices(
            &trackers,
            2.5,
            WatchlistFilter::DexOnly,
            WatchlistSortState::default(),
            "",
        );
        assert_eq!(dex, vec![1]);
    }

    #[test]
    fn test_resolve_compared_tracker_indices_pins_selected_and_deduplicates() {
        let a = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 10);
        let b = AssetAnomalyTracker::new("ETH".into(), "Ethereum".into(), "CMC Spot".into(), 10);
        let c = AssetAnomalyTracker::new("SOL".into(), "Solana".into(), "CMC Spot".into(), 10);
        let trackers = vec![a, b, c];
        let keys = vec![
            "ETH|CMC Spot".to_string(),
            "SOL|CMC Spot".to_string(),
            "ETH|CMC Spot".to_string(),
        ];
        let resolved = resolve_compared_tracker_indices(&trackers, 0, &keys, true);
        assert_eq!(resolved, vec![0, 1, 2]);
    }

    fn event_at(id: u64, ts: &str, symbol: &str) -> AnomalyEvent {
        AnomalyEvent {
            id,
            timestamp_utc: ts.into(),
            symbol: symbol.into(),
            name: symbol.into(),
            source: "CMC Spot".into(),
            price_usd: 1.0,
            volume_24h_usd: 1.0,
            welford_vol_z: 108.4,
            rolling_vol_z: 108.4,
            welford_price_z: 0.0,
            rolling_price_z: 0.0,
            max_abs_z: 108.4,
            volume_vs_mean_ratio: 1.02,
            trigger_reason: String::new(),
        }
    }

    #[test]
    fn test_recent_anomaly_strip_drops_events_older_than_window() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-05T13:44:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        let events: VecDeque<AnomalyEvent> = [
            event_at(1, "2026-12-05T05:41:34.238146300+00:00", "LEO"), // restored, 8 h old
            event_at(2, "not a timestamp", "BAD"),
            event_at(3, "2026-12-05T12:00:00Z", "TRX"),
            event_at(4, "2026-12-05T13:40:00Z", "BTC"),
            event_at(5, "2026-12-05T13:43:00Z", "ETH"),
        ]
        .into_iter()
        .collect();
        let got: Vec<&str> = recent_anomalies(events.iter(), now, RECENT_ANOMALY_WINDOW_SECS, 6)
            .iter()
            .map(|e| e.symbol.as_str())
            .collect();
        assert_eq!(got, vec!["ETH", "BTC", "TRX"], "newest first, 8 h-old and unparsable dropped");
        let capped = recent_anomalies(events.iter(), now, RECENT_ANOMALY_WINDOW_SECS, 2);
        assert_eq!(capped.len(), 2);
    }
}
