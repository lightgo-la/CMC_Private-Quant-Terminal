use crate::alerts::{AlertChannelsConfig, ConditionJoinMode, LiquidityAlertRule};
use crate::stats::liquidity::{AssetLiquidityReport, ConcentrationGrade, MarketType, RiskLevel};
use crate::stats::online::AssetAnomalyTracker;
use crate::ui::theme::{
    category_grid_marks, legend_headroom_x, HELP_HHI, HELP_RISK, HELP_SPREAD,
    PLOT_LEGEND_RESERVE_PX,
};
use crate::ui::theme::{
    accent_bar, alert_drawer_frame_in, card_frame_in, channel_toggle_chip, delta_pill,
    ensure_room_in_row, fitted_label, gold_action_button, hhi_gauge, insight_banner,
    leading_trailing_row, loading_card, mini_sparkline, palette, plain_columns, section_heading,
    segmented_control, slider_room, sortable_header, status_pill, text_width, ACCENT_DISCORD,
    ACCENT_TELEGRAM, ACCENT_WHATSAPP, KPI_CARD_MIN_HEIGHT,
};
use crate::ui::{abbreviate_venue_label, format_price, format_usd_compact};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Margin, ProgressBar, Rect,
    RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder};
use egui_plot::{
    AxisHints, Bar, BarChart, BoxElem, BoxPlot, BoxSpread, HLine, Legend, LineStyle, MarkerShape, Plot,
    PlotPoint, Points, Text, VLine,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BoxPlotViewMode {
    #[default]
    AllAssetsDeviationBps,
    MultiExchangeGroupedBps,
    MultiAssetShareStack,
    HhiVsSpreadMatrix,
    SelectedAssetUsdPrice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VenueSortCol {
    Exchange,
    Price,
    VwapDev,
    Volume,
    Share,
}

#[derive(Debug, Clone, Copy)]
pub struct LiquiditySortState {
    pub venue_col: VenueSortCol,
    pub venue_desc: bool,
}

impl Default for LiquiditySortState {
    fn default() -> Self {
        Self {
            venue_col: VenueSortCol::Share,
            venue_desc: true,
        }
    }
}

impl LiquiditySortState {
    pub fn toggle_venue(&mut self, col: VenueSortCol) {
        if self.venue_col == col {
            self.venue_desc = !self.venue_desc;
        } else {
            self.venue_col = col;
            self.venue_desc = true;
        }
    }
}

pub struct LiquidityViewContext<'a> {
    pub has_api_key: bool,
    pub in_flight_rwa: bool,
    pub reports: &'a [AssetLiquidityReport],
    pub trackers: &'a [AssetAnomalyTracker],
    pub z_threshold: f64,
    pub selected_idx: &'a mut usize,
    pub boxplot_mode: &'a mut BoxPlotViewMode,
    pub compared_assets: &'a mut Vec<String>,
    pub full_width_chart: &'a mut bool,
    pub sort_state: &'a mut LiquiditySortState,
    pub alert_rule: &'a mut LiquidityAlertRule,
    pub channels: &'a AlertChannelsConfig,
    pub show_alert_drawer: &'a mut bool,
}

#[derive(Default)]
pub struct LiquidityTabActions {
    pub refresh_rwa_data: bool,
    pub export_liquidity_json: bool,
    pub alert_rule_changed: bool,
    pub view_prefs_changed: bool,
    pub send_test_alert_for_selected: bool,
    pub open_mcp_center: bool,
    pub focus_api_key: bool,
    pub jump_to_anomaly_symbol: Option<String>,
}

pub fn render_liquidity_tab(ui: &mut Ui, ctx: LiquidityViewContext<'_>) -> LiquidityTabActions {
    let mut actions = LiquidityTabActions::default();
    let pal = palette(ui);

    if ctx.reports.is_empty() {
        if !ctx.has_api_key {
            card_frame_in(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                accent_bar(ui, pal.accent_gold);
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0_f32);
                    ui.label(
                        RichText::new("CMC API Key Required for Live Cross-Venue Liquidity & Dispersion Analysis")
                            .strong()
                            .size(16.0_f32)
                            .color(pal.text_primary),
                    );
                    ui.add_space(6.0_f32);
                    ui.label(
                        RichText::new(
                            "Cross-validates 100% live CMC Spot, 5 global CEXs, and on-chain DEX pools in parallel with zero simulated data.\nConnect your API key in '03 Alerts · MCP Hub'.",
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
        } else if ctx.in_flight_rwa {
            loading_card(
                ui,
                "Cross-analyzing live global CEX books (Binance · Bybit · OKX · Kraken · Bitfinex) and DEX pools...",
                "Computing HHI concentration and quartile dispersion against CMC reference quotes in parallel.",
            );
        } else {
            loading_card(
                ui,
                "No live liquidity snapshot received yet",
                "Click below to fetch live CEX/DEX venue pairs and Box Plot dispersion statistics immediately.",
            );
            ui.add_space(6.0_f32);
            if gold_action_button(ui, "Fetch Live Venue Pairs Now", true) {
                actions.refresh_rwa_data = true;
            }
        }
        return actions;
    }

    if *ctx.selected_idx >= ctx.reports.len() {
        *ctx.selected_idx = 0;
    }

    if ctx.compared_assets.is_empty() {
        for r in ctx.reports {
            ctx.compared_assets.push(r.symbol.clone());
        }
    }

    render_asset_selector_strip(
        ui,
        ctx.reports,
        ctx.selected_idx,
        ctx.alert_rule.enabled,
        ctx.show_alert_drawer,
        &mut actions,
    );

    if *ctx.show_alert_drawer {
        ui.add_space(8.0_f32);
        render_liquidity_alert_drawer(
            ui,
            ctx.reports,
            *ctx.selected_idx,
            ctx.alert_rule,
            ctx.channels,
            &mut actions,
        );
    }

    ui.add_space(8.0_f32);

    {
        let selected = &ctx.reports[*ctx.selected_idx];
        render_liquidity_verdict_banner(
            ui,
            selected,
            ctx.trackers,
            ctx.z_threshold,
            &mut actions,
        );
        ui.add_space(8.0_f32);
        render_liquidity_kpis(ui, selected);
    }
    ui.add_space(8.0_f32);

    let remaining_h = ui.available_height().max(390.0_f32);
    let plot_height = (remaining_h * 0.49_f32).clamp(190.0_f32, 345.0_f32);

    // Side by side needs ~1,050 px; narrower windows stack both charts at full width.
    let auto_stacked = !*ctx.full_width_chart && ui.available_width() < 1_050.0_f32;
    if auto_stacked {
        render_unified_comparison_card(
            ui,
            ctx.reports,
            ctx.selected_idx,
            ctx.boxplot_mode,
            ctx.compared_assets,
            ctx.full_width_chart,
            plot_height,
            &mut actions,
        );
        ui.add_space(8.0_f32);
        let selected = &ctx.reports[*ctx.selected_idx];
        render_share_barchart_card(ui, selected, plot_height + 28.0_f32);
    } else if *ctx.full_width_chart {
        render_unified_comparison_card(
            ui,
            ctx.reports,
            ctx.selected_idx,
            ctx.boxplot_mode,
            ctx.compared_assets,
            ctx.full_width_chart,
            plot_height,
            &mut actions,
        );
    } else {
        plain_columns(ui, 2, |cols| {
            render_unified_comparison_card(
                &mut cols[0],
                ctx.reports,
                ctx.selected_idx,
                ctx.boxplot_mode,
                ctx.compared_assets,
                ctx.full_width_chart,
                plot_height,
                &mut actions,
            );
            let selected = &ctx.reports[*ctx.selected_idx];
            render_share_barchart_card(&mut cols[1], selected, plot_height + 28.0_f32);
        });
    }

    ui.add_space(8.0_f32);

    let table_h = (ui.available_height() - 46.0_f32).clamp(120.0_f32, 310.0_f32);
    let selected = &ctx.reports[*ctx.selected_idx];
    render_venue_breakdown_table(ui, selected, ctx.sort_state, table_h);

    actions
}

fn render_asset_selector_strip(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    selected_idx: &mut usize,
    alert_enabled: bool,
    show_alert_drawer: &mut bool,
    actions: &mut LiquidityTabActions,
) {
    let pal = palette(ui);
    leading_trailing_row(ui, "liquidity_asset_strip", 300.0_f32, |ui| {
        ui.label(
            RichText::new("Inspect Asset")
                .strong()
                .size(12.5_f32)
                .color(pal.text_secondary),
        );

        for (idx, r) in reports.iter().enumerate() {
            let is_sel = idx == *selected_idx;
            let r_col = risk_color_ui(ui, r.risk_level);
            let bg = if is_sel {
                Color32::from_rgba_unmultiplied(
                    pal.accent_gold.r(),
                    pal.accent_gold.g(),
                    pal.accent_gold.b(),
                    if pal.dark { 58 } else { 44 },
                )
            } else {
                pal.bg_card
            };
            let stroke = if is_sel {
                Stroke::new(1.6_f32, pal.accent_gold)
            } else {
                Stroke::new(1.0_f32, pal.border_subtle)
            };

            ensure_room_in_row(
                ui,
                text_width(ui, &r.symbol, 12.5_f32)
                    + text_width(ui, short_risk(r.risk_level), 11.0_f32)
                    + 34.0_f32,
            );
            let resp = Frame::NONE
                .fill(bg)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(11, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&r.symbol)
                                .strong()
                                .size(12.5_f32)
                                .color(if is_sel {
                                    pal.text_gold_strong
                                } else {
                                    pal.text_primary
                                }),
                        );
                        ui.label(
                            RichText::new(short_risk(r.risk_level))
                                .size(11.0_f32)
                                .strong()
                                .color(r_col),
                        );
                    });
                })
                .response;

            let click_resp = resp
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "{} ({})\nLive venues: {} · HHI: {:.0} · Spread: {:.1} bps (full range {:.1} bps)",
                    r.name,
                    r.category,
                    r.market_count,
                    r.hhi.hhi_10000,
                    r.spread.robust_spread_bps,
                    r.spread.spread_bps
                ));
            if click_resp.hovered() && !is_sel {
                ui.painter().rect_stroke(
                    click_resp.rect,
                    CornerRadius::same(9),
                    Stroke::new(1.2_f32, pal.accent_gold),
                    egui::StrokeKind::Inside,
                );
            }
            if click_resp.clicked() {
                *selected_idx = idx;
            }
        }
    }, |ui| {
        {
            let alert_btn = if alert_enabled {
                "Liquidity Alerts ON · Rules"
            } else if *show_alert_drawer {
                "Hide Alert Rules"
            } else {
                "Configure Alert Rules"
            };
            if gold_action_button(ui, alert_btn, alert_enabled || *show_alert_drawer) {
                *show_alert_drawer = !*show_alert_drawer;
            }
            if ui
                .button("Export JSON")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.export_liquidity_json = true;
            }
            if ui
                .button("Refresh Live")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.refresh_rwa_data = true;
            }
        }
    });
}

fn render_liquidity_alert_drawer(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    selected_idx: usize,
    rule: &mut LiquidityAlertRule,
    channels: &AlertChannelsConfig,
    actions: &mut LiquidityTabActions,
) {
    let pal = palette(ui);
    let sel_sym = reports
        .get(selected_idx)
        .map(|r| r.symbol.as_str())
        .unwrap_or("PAXG");
    let matching_now = reports
        .iter()
        .filter(|rep| {
            let mut probe = rule.clone();
            probe.enabled = true;
            probe.evaluate(rep).is_some()
        })
        .count();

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
        leading_trailing_row(ui, "liquidity_alert_drawer_head", 360.0_f32, |ui| {
            if ui
                .checkbox(
                    &mut rule.enabled,
                    RichText::new("Liquidity · Box Plot Conditional Push Alerts")
                        .strong()
                        .size(13.0_f32)
                        .color(pal.text_primary),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            if segmented_control(
                ui,
                &mut rule.join_mode,
                &[
                    (ConditionJoinMode::Any, "OR (Any Match)"),
                    (ConditionJoinMode::All, "AND (All Match)"),
                ],
            ) {
                actions.alert_rule_changed = true;
            }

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
            if ui
                .checkbox(&mut rule.check_spread, "Outlier-Free Spread ≥")
                .on_hover_cursor(CursorIcon::PointingHand)
                .changed()
            {
                actions.alert_rule_changed = true;
            }
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add_enabled(
                    rule.check_spread,
                    egui::Slider::new(&mut rule.min_spread_bps, 5.0..=300.0)
                        .step_by(1.0)
                        .fixed_decimals(0)
                        .suffix(" bps"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            ui.separator();
            if ui
                .checkbox(&mut rule.check_hhi, "HHI ≥")
                .on_hover_cursor(CursorIcon::PointingHand)
                .changed()
            {
                actions.alert_rule_changed = true;
            }
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add_enabled(
                    rule.check_hhi,
                    egui::Slider::new(&mut rule.min_hhi, 1000.0..=9000.0)
                        .step_by(50.0)
                        .fixed_decimals(0),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            ui.separator();
            if ui
                .checkbox(&mut rule.check_outliers, "Outlier Pools ≥")
                .on_hover_cursor(CursorIcon::PointingHand)
                .changed()
            {
                actions.alert_rule_changed = true;
            }
            let mut out_i32 = rule.min_outlier_venues as i32;
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add_enabled(
                    rule.check_outliers,
                    egui::Slider::new(&mut out_i32, 1..=5).suffix(" pools"),
                )
                .changed()
            {
                rule.min_outlier_venues = out_i32 as usize;
                actions.alert_rule_changed = true;
            }

            ui.separator();
            if ui
                .checkbox(&mut rule.check_risk_score, "Risk ≥")
                .on_hover_cursor(CursorIcon::PointingHand)
                .changed()
            {
                actions.alert_rule_changed = true;
            }
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add_enabled(
                    rule.check_risk_score,
                    egui::Slider::new(&mut rule.min_risk_score, 20.0..=95.0)
                        .step_by(1.0)
                        .fixed_decimals(0)
                        .suffix(" pts"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            let mut cd_i32 = rule.cooldown_secs as i32;
            ui.label(RichText::new("Cooldown:").size(11.5_f32).color(pal.text_secondary));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(egui::Slider::new(&mut cd_i32, 30..=900).suffix("s"))
                .changed()
            {
                rule.cooldown_secs = cd_i32 as u64;
                actions.alert_rule_changed = true;
            }

            ui.label(RichText::new("Asset Filter:").size(11.5_f32).color(pal.text_secondary));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut rule.symbol_filter)
                        .desired_width(130.0_f32)
                        .hint_text("All (e.g. PAXG, USDY)"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }
        });
    });
}

fn find_matching_anomaly_tracker<'a>(
    trackers: &'a [AssetAnomalyTracker],
    symbol: &str,
) -> Option<&'a AssetAnomalyTracker> {
    trackers
        .iter()
        .find(|t| t.source.contains("Spot") && t.symbol.eq_ignore_ascii_case(symbol))
        .or_else(|| trackers.iter().find(|t| t.symbol.eq_ignore_ascii_case(symbol)))
        .or_else(|| {
            trackers.iter().find(|t| {
                t.symbol
                    .split(['/', ' ', '['])
                    .any(|tok| tok.eq_ignore_ascii_case(symbol))
            })
        })
}

fn render_liquidity_verdict_banner(
    ui: &mut Ui,
    selected: &AssetLiquidityReport,
    trackers: &[AssetAnomalyTracker],
    z_threshold: f64,
    actions: &mut LiquidityTabActions,
) {
    let pal = palette(ui);
    let top_venue = selected
        .market_rows
        .iter()
        .find(|r| !r.aggregate)
        .map(|r| r.exchange.as_str())
        .unwrap_or("-");
    let min_venue = selected
        .market_rows
        .iter()
        .filter(|r| !r.aggregate)
        .min_by(|a, b| a.price_usd.total_cmp(&b.price_usd));
    let max_venue = selected
        .market_rows
        .iter()
        .filter(|r| !r.aggregate)
        .max_by(|a, b| a.price_usd.total_cmp(&b.price_usd));

    let conc_desc = if !selected.hhi.is_reliable() {
        "concentration cannot be rated reliably"
    } else {
        match selected.hhi.grade {
            ConcentrationGrade::Competitive => "liquidity is well distributed across venues",
            ConcentrationGrade::Moderate => "liquidity is moderately concentrated in leading venues",
            ConcentrationGrade::HighlyConcentrated => {
                "liquidity is heavily concentrated in top venues"
            }
        }
    };

    let headline = format!(
        "{} ({}) — {} (Risk {:.0}/100)",
        selected.symbol,
        selected.name,
        selected.risk_level.label(),
        selected.risk_score
    );

    let price_detail = match (min_venue, max_venue) {
        (Some(lo), Some(hi)) if selected.market_count > 1 => format!(
            "Spread {:.1} bps without outlier venues; full range Low {} ({}) ↔ High {} ({}) {:.1} bps.",
            selected.spread.robust_spread_bps,
            lo.exchange,
            format_price(lo.price_usd),
            hi.exchange,
            format_price(hi.price_usd),
            selected.spread.spread_bps
        ),
        _ => "Single venue reference.".to_string(),
    };

    let coverage_note = if selected.hhi.is_reliable() {
        String::new()
    } else {
        format!(" (coverage {:.0}%)", selected.hhi.coverage_pct)
    };
    let subtext = format!(
        "Across {} identified venues, top venue ({}) holds {:.1}% share ({}); {}{}",
        selected.market_count,
        top_venue,
        selected.hhi.top1_share_pct,
        conc_desc,
        price_detail,
        coverage_note
    );

    let matched_tr = find_matching_anomaly_tracker(trackers, &selected.symbol);
    let mut jump_sym: Option<String> = None;

    insight_banner(
        ui,
        risk_color_ui(ui, selected.risk_level),
        short_risk(selected.risk_level),
        &headline,
        &subtext,
        |ui| {
            if let Some(tr) = matched_tr {
                let reg = tr.signal_regime(z_threshold);
                let (_, dz) = tr.dominant_channel_and_z();
                let btn_txt = format!(
                    "Series {} ({dz:+.1}σ) ↗",
                    reg.short_tag()
                );
                if gold_action_button(ui, &btn_txt, reg.is_breach()) {
                    jump_sym = Some(tr.symbol.clone());
                }
            }
            status_pill(ui, &selected.category, pal.accent_gold);
        },
    );
    if let Some(sym) = jump_sym {
        actions.jump_to_anomaly_symbol = Some(sym);
    }
}

/// Visual horizontal execution bridge: `[min_venue] ━━━[Q1..Q3]━━●(VWAP)━━▶ [max_venue]`.
fn render_spread_bridge_bar(ui: &mut Ui, selected: &AssetLiquidityReport) {
    let pal = palette(ui);
    let width = ui.available_width().max(110.0_f32);
    let (full_rect, resp) = ui.allocate_exact_size(Vec2::new(width, 26.0_f32), Sense::hover());
    let track = Rect::from_min_max(
        egui::pos2(full_rect.left() + 2.0_f32, full_rect.top() + 3.0_f32),
        egui::pos2(full_rect.right() - 2.0_f32, full_rect.top() + 12.0_f32),
    );
    let p = ui.painter();

    p.rect_filled(track, CornerRadius::same(4), pal.bg_inset);
    p.rect_stroke(
        track,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, pal.border_subtle),
        egui::StrokeKind::Inside,
    );

    let lo = selected.spread.min_price;
    let hi = selected.spread.max_price;
    let span = (hi - lo).max(0.0);
    if span > 1e-12 && track.width() > 12.0_f32 {
        let q1_f = ((selected.price_percentiles.q1 - lo) / span).clamp(0.0, 1.0) as f32;
        let q3_f = ((selected.price_percentiles.q3 - lo) / span).clamp(0.0, 1.0) as f32;
        let vwap_f = ((selected.spread.vwap - lo) / span).clamp(0.0, 1.0) as f32;

        let iqr_rect = Rect::from_min_max(
            egui::pos2(track.left() + q1_f * track.width(), track.top() + 1.0_f32),
            egui::pos2(
                (track.left() + q3_f * track.width()).max(track.left() + q1_f * track.width() + 3.0_f32),
                track.bottom() - 1.0_f32,
            ),
        );
        p.rect_filled(
            iqr_rect,
            CornerRadius::same(3),
            Color32::from_rgba_unmultiplied(
                pal.accent_cyan.r(),
                pal.accent_cyan.g(),
                pal.accent_cyan.b(),
                if pal.dark { 95 } else { 70 },
            ),
        );

        // Min (cheap buy) dot on left, Max (rich sell) dot on right, VWAP pin in middle
        p.circle_filled(
            egui::pos2(track.left() + 3.0_f32, track.center().y),
            3.0_f32,
            pal.accent_emerald,
        );
        p.circle_filled(
            egui::pos2(track.right() - 3.0_f32, track.center().y),
            3.0_f32,
            pal.accent_crimson,
        );
        let vx = (track.left() + vwap_f * track.width())
            .clamp(track.left() + 4.0_f32, track.right() - 4.0_f32);
        p.line_segment(
            [
                egui::pos2(vx, track.top() - 2.0_f32),
                egui::pos2(vx, track.bottom() + 2.0_f32),
            ],
            Stroke::new(2.2_f32, pal.accent_gold),
        );
    }

    let font = FontId::monospace(9.0_f32);
    let min_lbl = if selected.spread.min_venue.is_empty() {
        "Low".to_string()
    } else {
        format!("Low {}", abbreviate_venue_label(&selected.spread.min_venue, 12))
    };
    let max_lbl = if selected.spread.max_venue.is_empty() {
        "High".to_string()
    } else {
        format!("High {}", abbreviate_venue_label(&selected.spread.max_venue, 12))
    };
    let ly = track.bottom() + 2.0_f32;
    p.text(
        egui::pos2(track.left(), ly),
        Align2::LEFT_TOP,
        min_lbl,
        font.clone(),
        pal.accent_emerald,
    );
    p.text(
        egui::pos2(track.center().x, ly),
        Align2::CENTER_TOP,
        "VWAP",
        font.clone(),
        pal.accent_gold,
    );
    p.text(
        egui::pos2(track.right(), ly),
        Align2::RIGHT_TOP,
        max_lbl,
        font,
        pal.accent_crimson,
    );

    resp.on_hover_text(format!(
        "Execution Price Bridge (Green = Lowest Ask · Cyan Band = Q1~Q3 Core IQR · Gold Pin = VWAP · Red = Highest Bid)\n• Low: {} ({})\n• VWAP: {}\n• High: {} ({})\n• Outlier-Free Spread: {:.1} bps",
        selected.spread.min_venue,
        format_price(selected.spread.min_price),
        format_price(selected.spread.vwap),
        selected.spread.max_venue,
        format_price(selected.spread.max_price),
        selected.spread.robust_spread_bps
    ));
}

fn render_liquidity_kpis(ui: &mut Ui, selected: &AssetLiquidityReport) {
    plain_columns(ui, 3, |cols| {
        let pal0 = palette(&cols[0]);
        card_frame_in(&cols[0]).show(&mut cols[0], |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(KPI_CARD_MIN_HEIGHT);
            let accent = grade_color_ui(ui, selected.hhi.grade);
            accent_bar(ui, accent);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Liquidity Concentration (DOJ/FTC HHI)")
                        .size(11.5_f32)
                        .strong()
                        .color(pal0.text_secondary),
                )
                .on_hover_text(HELP_HHI);
                if selected.hhi.is_reliable() {
                    status_pill(ui, selected.hhi.grade.label(), accent);
                } else {
                    status_pill(ui, "Low Coverage", pal0.accent_amber);
                }
                if selected.delta.has_prior {
                    delta_pill(ui, selected.delta.d_hhi_10000, "", 0, true, 5.0);
                }
            });
            fitted_label(
                ui,
                &format!(
                    "{:.0} pts  ({:.1} effective venues)",
                    selected.hhi.hhi_10000, selected.hhi.effective_markets
                ),
                18.5_f32,
                11.0_f32,
                true,
                true,
                accent,
            );
            hhi_gauge(ui, selected.hhi.hhi_10000);
            ui.label(
                RichText::new(format!(
                    "Top 1 {:.1}% · Top 3 {:.1}% · Total Vol {}",
                    selected.hhi.top1_share_pct,
                    selected.hhi.top3_share_pct,
                    format_usd_compact(selected.total_volume_24h)
                ))
                .size(10.5_f32)
                .color(pal0.text_muted),
            );
            ui.label(
                RichText::new(format!(
                    "Identified coverage {:.0}% (residual bucket excluded from HHI){}",
                    selected.hhi.coverage_pct,
                    if selected.hhi.is_reliable() { "" } else { " · Reference only" }
                ))
                .size(10.0_f32)
                .color(if selected.hhi.is_reliable() {
                    pal0.text_muted
                } else {
                    pal0.accent_amber
                }),
            )
            .on_hover_text(
                "CMC total volume not attributable to an identified exchange or pool is shown as an aggregate residual bucket. \
                 Counting a residual bucket as one venue would inflate HHI, so it is excluded from HHI, spread, and Box Plot math.",
            );
        });

        let pal1 = palette(&cols[1]);
        card_frame_in(&cols[1]).show(&mut cols[1], |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(KPI_CARD_MIN_HEIGHT);
            // Headline = spread without Tukey outlier venues (what risk and alerts use); the
            // full max-min range is often set by one thin wrapped-token pool.
            let headline_bps = selected
                .spread
                .cex_spread_bps
                .unwrap_or(selected.spread.robust_spread_bps);
            let sp_col = if headline_bps > 80.0 {
                pal1.accent_crimson
            } else if headline_bps > 35.0 {
                pal1.accent_amber
            } else {
                pal1.accent_emerald
            };
            accent_bar(ui, sp_col);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Cross-Venue Spread & Execution Bridge")
                        .size(11.5_f32)
                        .strong()
                        .color(pal1.text_secondary),
                )
                .on_hover_text(HELP_SPREAD);
                if selected.delta.has_prior {
                    delta_pill(ui, selected.delta.d_robust_spread_bps, "bps", 1, true, 0.4);
                }
            });
            fitted_label(
                ui,
                &match selected.spread.cex_spread_bps {
                        Some(cex) => format!(
                            "CEX {:.1} bps  (all venues {:.1})",
                            cex, selected.spread.robust_spread_bps
                        ),
                        None => format!(
                            "{:.1} bps  (full range {:.1})",
                            selected.spread.robust_spread_bps, selected.spread.spread_bps
                        ),
                },
                18.0_f32,
                10.8_f32,
                true,
                true,
                sp_col,
            );
            render_spread_bridge_bar(ui, selected);
            ui.horizontal_wrapped(|ui| {
                if let Some(basis) = selected.spread.dex_vs_cex_bps {
                    let (b_txt, b_col) = if basis > 2.0 {
                        (format!("DEX Prem {basis:+.1}bps"), pal1.accent_emerald)
                    } else if basis < -2.0 {
                        (format!("DEX Disc {basis:+.1}bps"), pal1.accent_crimson)
                    } else {
                        (format!("CEX·DEX Parity ({basis:+.1}bps)"), pal1.accent_slate)
                    };
                    status_pill(ui, &b_txt, b_col);
                }
                if let Some(peg_bps) = selected.spread.peg_dev_bps {
                    let p_col = if peg_bps.abs() <= 8.0 {
                        pal1.accent_emerald
                    } else if peg_bps.abs() <= 25.0 {
                        pal1.accent_amber
                    } else {
                        pal1.accent_crimson
                    };
                    status_pill(ui, &format!("$1 Peg {peg_bps:+.1}bps"), p_col);
                }
                ui.label(
                    RichText::new(format!("VWAP {}", format_price(selected.spread.vwap)))
                        .monospace()
                        .size(10.5_f32)
                        .color(pal1.text_secondary),
                );
            });
        });

        let pal2 = palette(&cols[2]);
        card_frame_in(&cols[2]).show(&mut cols[2], |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(KPI_CARD_MIN_HEIGHT);
            let r_col = risk_color_ui(ui, selected.risk_level);
            accent_bar(ui, r_col);
            let p = &selected.price_percentiles;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Composite Risk & Dispersion Trend")
                        .size(11.5_f32)
                        .strong()
                        .color(pal2.text_secondary),
                )
                .on_hover_text(HELP_RISK);
                status_pill(
                    ui,
                    &format!("{} Outliers", p.outliers.len()),
                    if p.outliers.is_empty() {
                        pal2.accent_emerald
                    } else {
                        pal2.accent_crimson
                    },
                );
                if selected.delta.has_prior {
                    delta_pill(ui, selected.delta.d_risk_score, " pts", 1, true, 0.3);
                }
            });
            fitted_label(
                ui,
                &format!(
                    "Risk {:.1}/100  ·  Median {}",
                    selected.risk_score,
                    format_price(p.median)
                ),
                18.0_f32,
                11.0_f32,
                true,
                true,
                r_col,
            );
            ui.add(
                ProgressBar::new((selected.risk_score / 100.0) as f32)
                    .fill(r_col)
                    .desired_height(8.0_f32),
            );
            let hist_spreads: Vec<f64> =
                selected.history.iter().map(|h| h.robust_spread_bps).collect();
            ui.horizontal_wrapped(|ui| {
                if hist_spreads.len() >= 2 {
                    mini_sparkline(
                        ui,
                        &hist_spreads,
                        None,
                        Vec2::new(56.0_f32, 15.0_f32),
                        &format!(
                            "Spread (bps) trend across last {} snapshots",
                            hist_spreads.len()
                        ),
                    );
                }
                ui.label(
                    RichText::new(format!(
                        "Q1 {} ~ Q3 {} (P5~P95: {}~{})",
                        format_price(p.q1),
                        format_price(p.q3),
                        format_price(p.p5),
                        format_price(p.p95)
                    ))
                    .size(10.3_f32)
                    .color(pal2.text_muted),
                );
            });
        });
    });
}

#[derive(Clone)]
struct VenueHoverMeta {
    x: f64,
    y: f64,
    symbol: String,
    exchange: String,
    chain: String,
    price_usd: f64,
    dev_bps: f64,
    volume_usd: f64,
    share_pct: f64,
    is_outlier: bool,
}

fn resolve_filtered_report_indices(
    reports: &[AssetLiquidityReport],
    compared_assets: &[String],
    selected_idx: usize,
) -> Vec<usize> {
    let mut idxs: Vec<usize> = reports
        .iter()
        .enumerate()
        .filter(|(_, r)| compared_assets.iter().any(|s| s == &r.symbol))
        .map(|(i, _)| i)
        .collect();
    if idxs.is_empty() && !reports.is_empty() {
        idxs.push(selected_idx.min(reports.len() - 1));
    }
    idxs
}

#[allow(clippy::too_many_arguments)]
fn render_unified_comparison_card(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    selected_idx: &mut usize,
    boxplot_mode: &mut BoxPlotViewMode,
    compared_assets: &mut Vec<String>,
    full_width_chart: &mut bool,
    plot_height: f32,
    actions: &mut LiquidityTabActions,
) {
    let pal = palette(ui);
    let cur_idx = *selected_idx;
    let selected = &reports[cur_idx];

    let overlay_id = Id::new("liq_boxplot_show_exchange_swarm");
    let mut show_exchange_points: bool = ui.data(|d| d.get_temp(overlay_id)).unwrap_or(true);

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold_metallic);

        let usd_label = format!("{} USD Dist.", selected.symbol);
        let mut view_changed = false;
        let mut toggle_full_width = false;
        let full_width_now = *full_width_chart;
        let mode_now = *boxplot_mode;
        leading_trailing_row(ui, "liquidity_compare_head", 300.0_f32, |ui| {
            if segmented_control(
                ui,
                boxplot_mode,
                &[
                    (BoxPlotViewMode::AllAssetsDeviationBps, "Basis Box+Venues"),
                    (BoxPlotViewMode::MultiExchangeGroupedBps, "By-Venue Basis"),
                    (BoxPlotViewMode::MultiAssetShareStack, "Share Stack"),
                    (BoxPlotViewMode::HhiVsSpreadMatrix, "HHI×Spread Map"),
                    (BoxPlotViewMode::SelectedAssetUsdPrice, &usd_label),
                ],
            ) {
                view_changed = true;
            }
        }, |ui| {
            let fw_label = if full_width_now {
                "Split 2-Column"
            } else {
                "Expand Full Width"
            };
            if ui
                .small_button(fw_label)
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                toggle_full_width = true;
            }

            if mode_now == BoxPlotViewMode::AllAssetsDeviationBps
                && ui
                    .checkbox(
                        &mut show_exchange_points,
                        RichText::new("Venue Swarm")
                            .size(10.8_f32)
                            .color(pal.text_secondary),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .changed()
            {
                ui.data_mut(|d| d.insert_temp(overlay_id, show_exchange_points));
            }
        });
        if view_changed {
            actions.view_prefs_changed = true;
        }
        if toggle_full_width {
            *full_width_chart = !*full_width_chart;
            actions.view_prefs_changed = true;
        }

        // Multi-asset filter chips for all multi-asset comparison modes
        if *boxplot_mode != BoxPlotViewMode::SelectedAssetUsdPrice {
            ui.add_space(3.0_f32);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Compare:")
                        .size(10.8_f32)
                        .strong()
                        .color(pal.text_muted),
                );
                if ui
                    .small_button("All")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    compared_assets.clear();
                    for r in reports {
                        compared_assets.push(r.symbol.clone());
                    }
                    actions.view_prefs_changed = true;
                }
                if ui
                    .small_button("RWA Only")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    compared_assets.clear();
                    for r in reports.iter().filter(|r| r.category.contains("RWA")) {
                        compared_assets.push(r.symbol.clone());
                    }
                    actions.view_prefs_changed = true;
                }
                if ui
                    .small_button("Majors & Peg")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    compared_assets.clear();
                    for r in reports.iter().filter(|r| !r.category.contains("RWA")) {
                        compared_assets.push(r.symbol.clone());
                    }
                    actions.view_prefs_changed = true;
                }

                for r in reports {
                    let on = compared_assets.contains(&r.symbol);
                    ensure_room_in_row(ui, text_width(ui, &r.symbol, 11.5_f32) + 22.0_f32);
                    let chip = Frame::NONE
                        .fill(if on {
                            Color32::from_rgba_unmultiplied(
                                pal.accent_gold.r(),
                                pal.accent_gold.g(),
                                pal.accent_gold.b(),
                                if pal.dark { 44 } else { 28 },
                            )
                        } else {
                            pal.bg_card
                        })
                        .stroke(if on {
                            Stroke::new(1.2_f32, pal.accent_gold)
                        } else {
                            Stroke::new(1.0_f32, pal.border_subtle)
                        })
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&r.symbol)
                                    .size(10.5_f32)
                                    .strong()
                                    .color(if on { pal.text_gold_strong } else { pal.text_muted }),
                            );
                        })
                        .response;
                    if chip
                        .interact(Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        if let Some(pos) = compared_assets.iter().position(|s| s == &r.symbol) {
                            if compared_assets.len() > 1 {
                                compared_assets.remove(pos);
                            }
                        } else {
                            compared_assets.push(r.symbol.clone());
                        }
                        actions.view_prefs_changed = true;
                    }
                }
            });
        }

        ui.add_space(4.0_f32);
        let filtered_idxs = resolve_filtered_report_indices(reports, compared_assets, cur_idx);

        match *boxplot_mode {
            BoxPlotViewMode::AllAssetsDeviationBps => {
                render_deviation_boxplot_with_venues(
                    ui,
                    reports,
                    &filtered_idxs,
                    selected_idx,
                    show_exchange_points,
                    plot_height,
                );
            }
            BoxPlotViewMode::MultiExchangeGroupedBps => {
                render_multi_exchange_grouped_bps_chart(
                    ui,
                    reports,
                    &filtered_idxs,
                    selected_idx,
                    plot_height,
                );
            }
            BoxPlotViewMode::MultiAssetShareStack => {
                render_multi_asset_share_stack_chart(
                    ui,
                    reports,
                    &filtered_idxs,
                    selected_idx,
                    plot_height,
                );
            }
            BoxPlotViewMode::HhiVsSpreadMatrix => {
                render_hhi_vs_spread_matrix(ui, reports, &filtered_idxs, selected_idx, plot_height);
            }
            BoxPlotViewMode::SelectedAssetUsdPrice => {
                render_single_asset_usd_venue_comparison(ui, selected, plot_height);
            }
        }
    });
}

/// Body text (used by egui_plot for tick labels, legend and hover) at 11 pt inside the
/// current scope.
fn compact_plot_text(ui: &mut Ui) {
    ui.style_mut()
        .text_styles
        .insert(egui::TextStyle::Body, FontId::proportional(11.0_f32));
}

fn render_deviation_boxplot_with_venues(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    filtered_idxs: &[usize],
    selected_idx: &mut usize,
    show_exchange_points: bool,
    plot_height: f32,
) {
    let pal = palette(ui);
    ui.label(
        RichText::new("Quartile box + live venue deviation overlay (Binance · Bybit · OKX · Kraken · DEX) · Click legend to toggle venues")
            .size(10.8_f32)
            .color(pal.text_muted),
    );

    let mut boxes = Vec::with_capacity(filtered_idxs.len());
    let mut labels = Vec::with_capacity(filtered_idxs.len());
    let mut venue_meta: Vec<VenueHoverMeta> = Vec::new();

    let mut binance_pts = Vec::new();
    let mut bybit_pts = Vec::new();
    let mut okx_pts = Vec::new();
    let mut kraken_pts = Vec::new();
    let mut bitfinex_pts = Vec::new();
    let mut dex_pts = Vec::new();
    let mut outlier_pts = Vec::new();

    for (slot, &rep_i) in filtered_idxs.iter().enumerate() {
        let r = &reports[rep_i];
        let x = (slot + 1) as f64;
        let dp = &r.deviation_bps_percentiles;
        let is_sel = rep_i == *selected_idx;
        let stroke_col = if is_sel {
            pal.accent_gold
        } else {
            risk_color_ui(ui, r.risk_level)
        };
        let fill_base = if is_sel {
            pal.accent_gold_metallic
        } else {
            stroke_col
        };
        let fill_col = Color32::from_rgba_unmultiplied(
            fill_base.r(),
            fill_base.g(),
            fill_base.b(),
            if is_sel { 112 } else { 46 },
        );

        boxes.push(
            BoxElem::new(
                x,
                BoxSpread::new(
                    dp.whisker_low,
                    dp.q1,
                    dp.median,
                    dp.q3,
                    dp.whisker_high,
                ),
            )
            .name(format!(
                "{} | HHI {:.0} | Spread {:.1}bps",
                r.symbol, r.hhi.hhi_10000, r.spread.robust_spread_bps
            ))
            .box_width(0.48)
            .whisker_width(0.28)
            .fill(fill_col)
            .stroke(Stroke::new(if is_sel { 2.4_f32 } else { 1.6_f32 }, stroke_col)),
        );
        labels.push(r.symbol.clone());

        let lo_fence = dp.q1 - 1.5 * dp.iqr;
        let hi_fence = dp.q3 + 1.5 * dp.iqr;
        for (j, row) in r.market_rows.iter().filter(|m| !m.aggregate).enumerate() {
            let is_out = row.vwap_dev_bps < lo_fence - 1e-9 || row.vwap_dev_bps > hi_fence + 1e-9;
            // Deterministic subtle horizontal jitter so overlapping venues separate visually
            let jitter = ((j as f64 % 5.0) - 2.0) * 0.045;
            let px = x + if show_exchange_points { jitter } else { 0.0 };

            if is_out {
                outlier_pts.push([px, row.vwap_dev_bps]);
            } else if show_exchange_points {
                match row.exchange.as_str() {
                    "Binance" => binance_pts.push([px, row.vwap_dev_bps]),
                    "Bybit" => bybit_pts.push([px, row.vwap_dev_bps]),
                    "OKX" => okx_pts.push([px, row.vwap_dev_bps]),
                    "Kraken" => kraken_pts.push([px, row.vwap_dev_bps]),
                    "Bitfinex" => bitfinex_pts.push([px, row.vwap_dev_bps]),
                    _ if row.market_type == MarketType::Dex => {
                        dex_pts.push([px, row.vwap_dev_bps]);
                    }
                    _ => {}
                }
            }

            venue_meta.push(VenueHoverMeta {
                x: px,
                y: row.vwap_dev_bps,
                symbol: r.symbol.clone(),
                exchange: row.exchange.clone(),
                chain: row.chain.clone(),
                price_usd: row.price_usd,
                dev_bps: row.vwap_dev_bps,
                volume_usd: row.volume_24h_usd,
                share_pct: row.share_pct,
                is_outlier: is_out,
            });
        }
    }

    let labels_axis = labels;
    let meta_hover = venue_meta;
    let idxs_click = filtered_idxs.to_vec();

    let legend_room_x = legend_headroom_x(
        0.5,
        labels_axis.len() as f64 + 0.5,
        ui.available_width(),
        PLOT_LEGEND_RESERVE_PX,
    );
    // 11 pt axis/legend text: egui_plot skips an X label wider than the tick spacing
    // (ONDO vanished between USDY and ETH at the default window width).
    let plot_resp = ui
        .scope(|ui| {
            compact_plot_text(ui);
        Plot::new("rwa_deviation_boxplot")
                .height(plot_height)
                .legend(Legend::default())
                .include_x(0.5)
                .include_x(legend_room_x)
                .x_grid_spacer(category_grid_marks(labels_axis.len()))
                // Default X labels hide below 60 px spacing; short asset tickers fit in ~24 px.
                .custom_x_axes(vec![AxisHints::new_x().label_spacing(22.0..=30.0)])
                .y_axis_label("Deviation vs VWAP (bps)")
                .x_axis_formatter(move |mark, _range| {
                    let slot = mark.value.round() as isize - 1;
                    if (mark.value - mark.value.round()).abs() < 0.01
                        && slot >= 0
                        && (slot as usize) < labels_axis.len()
                    {
                        labels_axis[slot as usize].clone()
                    } else {
                        String::new()
                    }
                })
                .label_formatter(move |name, pt| {
                    if let Some(best) = meta_hover
                        .iter()
                        .filter(|m| (m.x - pt.x).abs() < 0.28 && (m.y - pt.y).abs() < 4.5)
                        .min_by(|a, b| {
                            let da = (a.y - pt.y).abs() - if a.is_outlier { 0.8 } else { 0.0 };
                            let db = (b.y - pt.y).abs() - if b.is_outlier { 0.8 } else { 0.0 };
                            da.total_cmp(&db)
                        })
                    {
                        let tag = if best.is_outlier { " [Outlier Pool]" } else { "" };
                        return format!(
                            "{} · {} ({}){}\nDeviation: {:+.2} bps  |  Price: {}\n24h Volume: {} (Share {:.1}%)",
                            best.symbol,
                            best.exchange,
                            best.chain,
                            tag,
                            best.dev_bps,
                            format_price(best.price_usd),
                            format_usd_compact(best.volume_usd),
                            best.share_pct
                        );
                    }
                    if name.is_empty() {
                        format!("Deviation: {:+.1} bps", pt.y)
                    } else {
                        format!("{name}\nDeviation: {:+.1} bps", pt.y)
                    }
                })
                .show(ui, |plot_ui| {
                    plot_ui.hline(
                        HLine::new(0.0)
                            .name("VWAP Baseline (0 bps)")
                            .color(pal.border_strong)
                            .style(LineStyle::Dashed { length: 5.0_f32 }),
                    );
                    plot_ui.box_plot(BoxPlot::new(boxes).name("Quartile IQR (Q1~Med~Q3)"));

                    if show_exchange_points {
                        for (pts, label, col, shape) in [
                            (binance_pts, "Binance", pal.accent_gold, MarkerShape::Circle),
                            (bybit_pts, "Bybit", pal.accent_amber, MarkerShape::Square),
                            (okx_pts, "OKX", pal.accent_cyan, MarkerShape::Circle),
                            (kraken_pts, "Kraken", pal.accent_emerald, MarkerShape::Up),
                            (bitfinex_pts, "Bitfinex", pal.accent_rose, MarkerShape::Down),
                            (dex_pts, "On-Chain DEX Pools", pal.accent_violet, MarkerShape::Diamond),
                        ] {
                            if !pts.is_empty() {
                                plot_ui.points(
                                    Points::new(pts)
                                        .name(label)
                                        .shape(shape)
                                        .radius(4.8_f32)
                                        .color(col),
                                );
                            }
                        }
                    }
                    if !outlier_pts.is_empty() {
                        plot_ui.points(
                            Points::new(outlier_pts)
                                .name("Outlier Venues (>1.5·IQR)")
                                .radius(6.0_f32)
                                .color(pal.accent_crimson),
                        );
                    }
                })
        })
        .inner;

    if plot_resp.response.clicked() {
        if let Some(pointer_pos) = plot_resp.response.interact_pointer_pos() {
            let plot_pt = plot_resp.transform.value_from_position(pointer_pos);
            let slot = plot_pt.x.round() as isize - 1;
            if (plot_pt.x - (slot + 1) as f64).abs() <= 0.46
                && slot >= 0
                && (slot as usize) < idxs_click.len()
            {
                *selected_idx = idxs_click[slot as usize];
            }
        }
    }
}

fn render_multi_exchange_grouped_bps_chart(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    filtered_idxs: &[usize],
    selected_idx: &mut usize,
    plot_height: f32,
) {
    let pal = palette(ui);
    ui.label(
        RichText::new("Side-by-side premium/discount (bps vs VWAP) across major CEXs (Binance · Bybit · OKX · Kraken · Bitfinex) and top DEX pools")
            .size(10.8_f32)
            .color(pal.text_muted),
    );

    let venues: [(&str, Color32, f64); 6] = [
        ("Binance", pal.accent_gold, -0.30),
        ("Bybit", pal.accent_amber, -0.18),
        ("OKX", pal.accent_cyan, -0.06),
        ("Kraken", pal.accent_emerald, 0.06),
        ("Bitfinex", pal.accent_rose, 0.18),
        ("Top DEX", pal.accent_violet, 0.30),
    ];

    let mut labels = Vec::with_capacity(filtered_idxs.len());
    let mut series_bars: Vec<Vec<Bar>> = vec![Vec::new(); venues.len()];

    for (slot, &rep_i) in filtered_idxs.iter().enumerate() {
        let r = &reports[rep_i];
        let base_x = (slot + 1) as f64;
        labels.push(r.symbol.clone());

        for (v_idx, &(v_name, v_col, x_off)) in venues.iter().enumerate() {
            let matched = if v_name == "Top DEX" {
                r.market_rows
                    .iter()
                    .find(|m| m.market_type == MarketType::Dex && !m.exchange.starts_with("Other"))
            } else {
                r.market_rows.iter().find(|m| m.exchange == v_name)
            };

            if let Some(row) = matched {
                series_bars[v_idx].push(
                    Bar::new(base_x + x_off, row.vwap_dev_bps)
                        .width(0.105)
                        .fill(v_col)
                        .name(format!(
                            "{} · {} ({:+.2} bps, {})",
                            r.symbol,
                            row.exchange,
                            row.vwap_dev_bps,
                            format_price(row.price_usd)
                        )),
                );
            }
        }
    }

    let idxs_click = filtered_idxs.to_vec();
    let legend_room_x = legend_headroom_x(
        0.5,
        labels.len() as f64 + 0.5,
        ui.available_width(),
        PLOT_LEGEND_RESERVE_PX,
    );
    // 11 pt axis/legend text: egui_plot skips an X label wider than the tick spacing
    // (ONDO vanished between USDY and ETH at the default window width).
    let plot_resp = ui
        .scope(|ui| {
            compact_plot_text(ui);
        Plot::new("multi_exchange_grouped_bps_plot")
                .height(plot_height)
                .legend(Legend::default())
                .include_x(0.5)
                .include_x(legend_room_x)
                .x_grid_spacer(category_grid_marks(labels.len()))
                // Default X labels hide below 60 px spacing; short asset tickers fit in ~24 px.
                .custom_x_axes(vec![AxisHints::new_x().label_spacing(22.0..=30.0)])
                .y_axis_label("Deviation vs VWAP (bps)")
                .x_axis_formatter(move |mark, _range| {
                    let slot = mark.value.round() as isize - 1;
                    if (mark.value - mark.value.round()).abs() < 0.01
                        && slot >= 0
                        && (slot as usize) < labels.len()
                    {
                        labels[slot as usize].clone()
                    } else {
                        String::new()
                    }
                })
                .show(ui, |plot_ui| {
                    plot_ui.hline(
                        HLine::new(0.0)
                            .name("VWAP (0 bps)")
                            .color(pal.border_strong)
                            .style(LineStyle::Dashed { length: 5.0_f32 }),
                    );
                    for (v_idx, (v_name, v_col, _)) in venues.iter().enumerate() {
                        if !series_bars[v_idx].is_empty() {
                            plot_ui.bar_chart(
                                BarChart::new(std::mem::take(&mut series_bars[v_idx]))
                                    .name(*v_name)
                                    .color(*v_col),
                            );
                        }
                    }
                })
        })
        .inner;

    if plot_resp.response.clicked() {
        if let Some(pos) = plot_resp.response.interact_pointer_pos() {
            let pt = plot_resp.transform.value_from_position(pos);
            let slot = pt.x.round() as isize - 1;
            if slot >= 0 && (slot as usize) < idxs_click.len() {
                *selected_idx = idxs_click[slot as usize];
            }
        }
    }
}

fn render_multi_asset_share_stack_chart(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    filtered_idxs: &[usize],
    selected_idx: &mut usize,
    plot_height: f32,
) {
    let pal = palette(ui);
    ui.label(
        RichText::new("Cross-asset liquidity share structure (Top 1 CEX · #2-#3 CEX · Residual CEX · On-Chain DEX %)")
            .size(10.8_f32)
            .color(pal.text_muted),
    );

    let mut labels = Vec::with_capacity(filtered_idxs.len());
    let mut top1_bars = Vec::new();
    let mut top23_bars = Vec::new();
    let mut rest_cex_bars = Vec::new();
    let mut dex_bars = Vec::new();

    for (slot, &rep_i) in filtered_idxs.iter().enumerate() {
        let r = &reports[rep_i];
        let x = (slot + 1) as f64;
        labels.push(r.symbol.clone());

        let dex_pct: f64 = r
            .market_rows
            .iter()
            .filter(|m| m.market_type == MarketType::Dex)
            .map(|m| m.share_pct)
            .sum();
        let cex_rows: Vec<_> = r
            .market_rows
            .iter()
            .filter(|m| m.market_type != MarketType::Dex)
            .collect();
        let top1_cex = cex_rows.first().map(|m| m.share_pct).unwrap_or(0.0);
        let top23_cex: f64 = cex_rows.iter().skip(1).take(2).map(|m| m.share_pct).sum();
        let rest_cex = (100.0 - dex_pct - top1_cex - top23_cex).max(0.0);

        let mut base = 0.0;
        top1_bars.push(
            Bar::new(x, top1_cex)
                .base_offset(base)
                .width(0.52)
                .fill(pal.accent_gold),
        );
        base += top1_cex;

        top23_bars.push(
            Bar::new(x, top23_cex)
                .base_offset(base)
                .width(0.52)
                .fill(pal.accent_cyan),
        );
        base += top23_cex;

        rest_cex_bars.push(
            Bar::new(x, rest_cex)
                .base_offset(base)
                .width(0.52)
                .fill(pal.accent_emerald),
        );
        base += rest_cex;

        dex_bars.push(
            Bar::new(x, dex_pct)
                .base_offset(base)
                .width(0.52)
                .fill(pal.accent_violet),
        );
    }

    let idxs_click = filtered_idxs.to_vec();
    let legend_room_x = legend_headroom_x(
        0.5,
        labels.len() as f64 + 0.5,
        ui.available_width(),
        PLOT_LEGEND_RESERVE_PX,
    );
    // 11 pt axis/legend text: egui_plot skips an X label wider than the tick spacing
    // (ONDO vanished between USDY and ETH at the default window width).
    let plot_resp = ui
        .scope(|ui| {
            compact_plot_text(ui);
        Plot::new("multi_asset_share_stack_plot")
                .height(plot_height)
                .legend(Legend::default())
                .include_x(0.5)
                .include_x(legend_room_x)
                .x_grid_spacer(category_grid_marks(labels.len()))
                .custom_x_axes(vec![AxisHints::new_x().label_spacing(22.0..=30.0)])
                .y_axis_label("Volume Share (100%)")
                .x_axis_formatter(move |mark, _range| {
                    let slot = mark.value.round() as isize - 1;
                    if (mark.value - mark.value.round()).abs() < 0.01
                        && slot >= 0
                        && (slot as usize) < labels.len()
                    {
                        labels[slot as usize].clone()
                    } else {
                        String::new()
                    }
                })
                .show(ui, |plot_ui| {
                    plot_ui.bar_chart(BarChart::new(top1_bars).name("Top 1 CEX Share (%)").color(pal.accent_gold));
                    plot_ui.bar_chart(
                        BarChart::new(top23_bars)
                            .name("#2~#3 CEX Share (%)")
                            .color(pal.accent_cyan),
                    );
                    plot_ui.bar_chart(
                        BarChart::new(rest_cex_bars)
                            .name("Residual Global CEX (%)")
                            .color(pal.accent_emerald),
                    );
                    plot_ui.bar_chart(
                        BarChart::new(dex_bars)
                            .name("On-Chain DEX Share (%)")
                            .color(pal.accent_violet),
                    );
                })
        })
        .inner;

    if plot_resp.response.clicked() {
        if let Some(pos) = plot_resp.response.interact_pointer_pos() {
            let pt = plot_resp.transform.value_from_position(pos);
            let slot = pt.x.round() as isize - 1;
            if slot >= 0 && (slot as usize) < idxs_click.len() {
                *selected_idx = idxs_click[slot as usize];
            }
        }
    }
}

fn render_hhi_vs_spread_matrix(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    filtered_idxs: &[usize],
    selected_idx: &mut usize,
    plot_height: f32,
) {
    let pal = palette(ui);
    ui.label(
        RichText::new("X-Axis: HHI Concentration (1,500 · 2,500 DOJ/FTC thresholds) × Y-Axis: Cross-Venue Spread excl. outliers (bps) · Click bubble to select")
            .size(10.8_f32)
            .color(pal.text_muted),
    );

    #[derive(Clone)]
    struct RiskBubble {
        rep_idx: usize,
        symbol: String,
        hhi: f64,
        spread_bps: f64,
        vol_usd: f64,
        risk_score: f64,
        risk_level: RiskLevel,
    }

    let bubbles: Vec<RiskBubble> = filtered_idxs
        .iter()
        .map(|&i| {
            let r = &reports[i];
            RiskBubble {
                rep_idx: i,
                symbol: r.symbol.clone(),
                hhi: r.hhi.hhi_10000,
                spread_bps: r.spread.robust_spread_bps,
                vol_usd: r.total_volume_24h,
                risk_score: r.risk_score,
                risk_level: r.risk_level,
            }
        })
        .collect();
    let bubbles_hover = bubbles.clone();

    let plot_resp = Plot::new("hhi_vs_spread_risk_matrix")
        .height(plot_height)
        .legend(Legend::default())
        .x_axis_label("HHI Liquidity Concentration (0 ~ 10,000)")
        .y_axis_label("Spread excl. outliers (bps)")
        .label_formatter(move |_name, pt| {
            if let Some(best) = bubbles_hover.iter().min_by(|a, b| {
                let da = ((a.hhi - pt.x) / 300.0).hypot((a.spread_bps - pt.y) / 8.0);
                let db = ((b.hhi - pt.x) / 300.0).hypot((b.spread_bps - pt.y) / 8.0);
                da.total_cmp(&db)
            }) {
                let dist = ((best.hhi - pt.x) / 300.0).hypot((best.spread_bps - pt.y) / 8.0);
                if dist < 1.2 {
                    return format!(
                        "{} (Risk {:.1}/100)\nHHI Concentration: {:.0}  |  Spread: {:.1} bps\n24h Total Volume: {}",
                        best.symbol,
                        best.risk_score,
                        best.hhi,
                        best.spread_bps,
                        format_usd_compact(best.vol_usd)
                    );
                }
            }
            format!("HHI: {:.0}\nSpread: {:.1} bps", pt.x, pt.y)
        })
        .show(ui, |plot_ui| {
            plot_ui.vline(
                VLine::new(1500.0)
                    .name("Competitive Limit (HHI 1,500)")
                    .color(pal.accent_emerald)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.vline(
                VLine::new(2500.0)
                    .name("High Concentration (HHI 2,500)")
                    .color(pal.accent_crimson)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(45.0)
                    .name("Spread Watchline (45 bps)")
                    .color(pal.accent_amber)
                    .style(LineStyle::Dotted { spacing: 4.5_f32 }),
            );

            for b in &bubbles {
                let is_sel = b.rep_idx == *selected_idx;
                let col = if is_sel {
                    pal.accent_gold
                } else {
                    risk_color_pal(pal, b.risk_level)
                };
                let radius = ((b.vol_usd.max(1e5).log10() - 4.5) * 1.6).clamp(5.5, 13.0) as f32;
                plot_ui.points(
                    Points::new(vec![[b.hhi, b.spread_bps]])
                        .name(&b.symbol)
                        .radius(if is_sel { radius + 2.0_f32 } else { radius })
                        .color(col),
                );
                plot_ui.text(Text::new(
                    PlotPoint::new(b.hhi, b.spread_bps + 2.4),
                    RichText::new(&b.symbol)
                        .size(10.8_f32)
                        .strong()
                        .color(if is_sel {
                            pal.text_gold_strong
                        } else {
                            pal.text_primary
                        }),
                ));
            }
        });

    if plot_resp.response.clicked() {
        if let Some(pos) = plot_resp.response.interact_pointer_pos() {
            let pt = plot_resp.transform.value_from_position(pos);
            if let Some(best) = bubbles.iter().min_by(|a, b| {
                let da = ((a.hhi - pt.x) / 400.0).hypot((a.spread_bps - pt.y) / 10.0);
                let db = ((b.hhi - pt.x) / 400.0).hypot((b.spread_bps - pt.y) / 10.0);
                da.total_cmp(&db)
            }) {
                *selected_idx = best.rep_idx;
            }
        }
    }
}

fn render_single_asset_usd_venue_comparison(
    ui: &mut Ui,
    selected: &AssetLiquidityReport,
    plot_height: f32,
) {
    let pal = palette(ui);
    ui.horizontal_wrapped(|ui| {
        status_pill(
            ui,
            &format!("VWAP {}", format_price(selected.spread.vwap)),
            pal.accent_cyan,
        );
        ui.label(
            RichText::new("Quartile box (X=0) alongside live USD execution prices across individual CEXs and DEX pools")
                .size(11.0_f32)
                .color(pal.text_muted),
        );
    });

    let pp = &selected.price_percentiles;
    let elem = BoxElem::new(
        0.0,
        BoxSpread::new(pp.whisker_low, pp.q1, pp.median, pp.q3, pp.whisker_high),
    )
    .name(format!("{} Full IQR", selected.symbol))
    .box_width(0.45)
    .whisker_width(0.28)
    .fill(Color32::from_rgba_unmultiplied(56, 128, 246, 88))
    .stroke(Stroke::new(2.2_f32, pal.accent_gold));

    let rows: Vec<_> = selected
        .market_rows
        .iter()
        .filter(|r| !r.aggregate)
        .take(10)
        .collect();
    let mut x_labels = vec!["Full IQR".to_string()];
    for r in &rows {
        x_labels.push(abbreviate_venue_label(&r.exchange, 11));
    }
    let labels_axis = x_labels;

    Plot::new("single_asset_usd_boxplot")
        .height(plot_height)
        .legend(Legend::default())
        .y_axis_label("Price (USD)")
        .x_axis_formatter(move |mark, _range| {
            let idx = mark.value.round() as isize;
            if (mark.value - mark.value.round()).abs() < 0.01
                && idx >= 0
                && (idx as usize) < labels_axis.len()
            {
                labels_axis[idx as usize].clone()
            } else {
                String::new()
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(selected.spread.vwap)
                    .name(format!("VWAP ({})", format_price(selected.spread.vwap)))
                    .color(pal.accent_cyan)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.box_plot(BoxPlot::new(vec![elem]).name("USD Price IQR"));

            for (i, r) in rows.iter().enumerate() {
                let x = (i + 1) as f64;
                let col = match r.market_type {
                    MarketType::Cex => pal.accent_gold,
                    MarketType::Dex => pal.accent_violet,
                    MarketType::RwaPrimary => pal.accent_emerald,
                };
                plot_ui.points(
                    Points::new(vec![[x, r.price_usd]])
                        .name(format!(
                            "{} ({}, {:+.1} bps)",
                            r.exchange,
                            format_price(r.price_usd),
                            r.vwap_dev_bps
                        ))
                        .radius(6.2_f32)
                        .color(col),
                );
            }
        });
}

fn render_share_barchart_card(ui: &mut Ui, selected: &AssetLiquidityReport, plot_height: f32) {
    let pal = palette(ui);
    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold_metallic);
        ui.horizontal_wrapped(|ui| {
            section_heading(
                ui,
                &format!("{} Venue & Pool Volume Share (%)", selected.symbol),
                pal.accent_cyan,
            );
            status_pill(ui, "CEX", pal.accent_cyan);
            status_pill(ui, "DEX", pal.accent_violet);
            status_pill(ui, "RWA", pal.accent_emerald);
        });
        ui.label(
            RichText::new(format!(
                "Shows identified venues only ({:.0}% of total volume). Remainder is an unattributed aggregate estimate.",
                selected.hhi.coverage_pct
            ))
            .size(11.0_f32)
            .color(pal.text_muted),
        );
        ui.add_space(4.0_f32);

        let top_rows: Vec<_> = selected
            .market_rows
            .iter()
            .filter(|r| !r.aggregate)
            .take(10)
            .collect();
        let mut bars = Vec::with_capacity(top_rows.len());
        let mut x_names = Vec::with_capacity(top_rows.len());

        for (i, row) in top_rows.iter().enumerate() {
            let x = (i + 1) as f64;
            let color = match row.market_type {
                MarketType::Cex => pal.accent_cyan,
                MarketType::Dex => pal.accent_violet,
                MarketType::RwaPrimary => pal.accent_emerald,
            };
            bars.push(
                Bar::new(x, row.share_pct)
                    .width(0.55)
                    .fill(color)
                    .name(format!(
                        "{} ({}) · Share {:.1}% · HHI +{:.0}",
                        row.exchange, row.chain, row.share_pct, row.hhi_contrib_10000
                    )),
            );
            x_names.push(row.exchange.clone());
        }

        let max_share = top_rows.iter().map(|r| r.share_pct).fold(0.0_f64, f64::max);
        let label_gap = (max_share * 0.03).max(0.2);
        let bar_labels: Vec<(f64, f64, String)> = top_rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    (i + 1) as f64,
                    r.share_pct + label_gap,
                    format!("{}\n{:.1}%", abbreviate_venue_label(&r.exchange, 12), r.share_pct),
                )
            })
            .collect();
        let bar_label_top = max_share * 1.22 + label_gap;
        let names_for_axis = x_names;
        let n_share_bars = names_for_axis.len();
        Plot::new("venue_share_barchart")
            .height(plot_height)
            .legend(Legend::default())
            .x_grid_spacer(category_grid_marks(n_share_bars))
            .y_axis_label("Share (%)")
            .x_axis_formatter(move |mark, _range| {
                let idx = mark.value.round() as isize - 1;
                if (mark.value - mark.value.round()).abs() < 0.01
                    && idx >= 0
                    && (idx as usize) < names_for_axis.len()
                {
                    abbreviate_venue_label(&names_for_axis[idx as usize], 12)
                } else {
                    String::new()
                }
            })
            .include_y(0.0)
            .include_y(bar_label_top)
            .show(ui, |plot_ui| {
                plot_ui.bar_chart(BarChart::new(bars).name("Venue Share (%)"));
                for (x, y, label) in bar_labels {
                    plot_ui.text(
                        Text::new(PlotPoint::new(x, y), label)
                            .color(pal.text_secondary)
                            .anchor(egui::Align2::CENTER_BOTTOM),
                    );
                }
            });
    });
}

fn render_venue_breakdown_table(
    ui: &mut Ui,
    selected: &AssetLiquidityReport,
    sort_state: &mut LiquiditySortState,
    table_h: f32,
) {
    let pal = palette(ui);
    let mut order: Vec<usize> = (0..selected.market_rows.len()).collect();
    order.sort_by(|&a, &b| {
        let ra = &selected.market_rows[a];
        let rb = &selected.market_rows[b];
        let ord = match sort_state.venue_col {
            VenueSortCol::Exchange => ra.exchange.cmp(&rb.exchange),
            VenueSortCol::Price => ra.price_usd.total_cmp(&rb.price_usd),
            VenueSortCol::VwapDev => ra.vwap_dev_bps.abs().total_cmp(&rb.vwap_dev_bps.abs()),
            VenueSortCol::Volume => ra.volume_24h_usd.total_cmp(&rb.volume_24h_usd),
            VenueSortCol::Share => ra.share_pct.total_cmp(&rb.share_pct),
        };
        if sort_state.venue_desc {
            ord.reverse()
        } else {
            ord
        }
    });

    let dp = &selected.deviation_bps_percentiles;
    let lo_fence = dp.q1 - 1.5 * dp.iqr;
    let hi_fence = dp.q3 + 1.5 * dp.iqr;

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold_metallic);
        ui.horizontal_wrapped(|ui| {
            section_heading(
                ui,
                &format!(
                    "{} Live Cross-Venue & Chain Market Pairs ({} venues)",
                    selected.symbol, selected.market_count
                ),
                pal.accent_gold,
            );
            ui.label(
                RichText::new("Click headers to sort · Venues outside 1.5·IQR are flagged as outliers")
                    .size(11.0_f32)
                    .color(pal.text_muted),
            );
        });
        ui.add_space(4.0_f32);

        ScrollArea::horizontal()
            .id_salt("venue_breakdown_hscroll")
            .show(ui, |ui| {
                TableBuilder::new(ui)
                    .id_salt("venue_breakdown_table")
                    .striped(true)
                    .resizable(true)
                    .max_scroll_height(table_h)
                    .min_scrolled_height(table_h)
                    .column(Column::initial(165.0_f32).at_least(110.0_f32))
                    .column(Column::initial(110.0_f32).at_least(85.0_f32))
                    .column(Column::initial(115.0_f32).at_least(85.0_f32))
                    .column(Column::initial(100.0_f32).at_least(80.0_f32))
                    .column(Column::initial(145.0_f32).at_least(105.0_f32))
                    .column(Column::initial(105.0_f32).at_least(85.0_f32))
                    .column(Column::remainder().at_least(110.0_f32))
                    .header(24.0_f32, |mut header| {
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "Exchange / DEX Pool",
                                sort_state.venue_col == VenueSortCol::Exchange,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::Exchange);
                            }
                        });
                        header.col(|ui| {
                            ui.label(
                                RichText::new("Type · Chain")
                                    .size(11.5_f32)
                                    .strong()
                                    .color(pal.text_secondary),
                            );
                        });
                        header.col(|ui| {
                            ui.label(
                                RichText::new("Market Pair")
                                    .size(11.5_f32)
                                    .strong()
                                    .color(pal.text_secondary),
                            );
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "Last Price",
                                sort_state.venue_col == VenueSortCol::Price,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::Price);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "VWAP Dev",
                                sort_state.venue_col == VenueSortCol::VwapDev,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::VwapDev);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "24h Volume",
                                sort_state.venue_col == VenueSortCol::Volume,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::Volume);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "Share",
                                sort_state.venue_col == VenueSortCol::Share,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::Share);
                            }
                        });
                    })
                    .body(|mut body| {
                        for &idx in &order {
                            let row = &selected.market_rows[idx];
                            let is_outlier = !row.aggregate
                                && (row.vwap_dev_bps < lo_fence - 1e-9
                                    || row.vwap_dev_bps > hi_fence + 1e-9);

                            body.row(26.5_f32, |mut r| {
                                r.col(|ui| {
                                    if row.aggregate {
                                        ui.label(
                                            RichText::new(format!("{} · Aggregate Est.", row.exchange))
                                                .italics()
                                                .color(pal.text_muted),
                                        )
                                        .on_hover_text(
                                            "Residual volume not attributed to an identified venue. Uses CMC reference price and is excluded from HHI and spread math.",
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new(&row.exchange).strong().color(pal.text_primary),
                                        );
                                    }
                                });
                                r.col(|ui| {
                                    let t_col = match row.market_type {
                                        MarketType::Cex => pal.accent_cyan,
                                        MarketType::Dex => pal.accent_violet,
                                        MarketType::RwaPrimary => pal.accent_emerald,
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(row.market_type.label())
                                                .strong()
                                                .size(11.0_f32)
                                                .color(t_col),
                                        );
                                        ui.label(
                                            RichText::new(&row.chain)
                                                .size(11.0_f32)
                                                .color(pal.text_secondary),
                                        );
                                    });
                                });
                                r.col(|ui| {
                                    ui.label(
                                        RichText::new(&row.pair)
                                            .monospace()
                                            .size(11.0_f32)
                                            .color(pal.text_secondary),
                                    );
                                });
                                r.col(|ui| {
                                    ui.label(
                                        RichText::new(format_price(row.price_usd))
                                            .monospace()
                                            .size(11.5_f32),
                                    );
                                });
                                r.col(|ui| {
                                    let dev_col = if is_outlier {
                                        pal.accent_crimson
                                    } else if row.vwap_dev_bps.abs() > 25.0 {
                                        pal.accent_amber
                                    } else if row.vwap_dev_bps > 4.0 {
                                        pal.accent_emerald
                                    } else if row.vwap_dev_bps < -4.0 {
                                        pal.accent_rose
                                    } else {
                                        pal.accent_slate
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{:+.1} bps", row.vwap_dev_bps))
                                                .monospace()
                                                .strong()
                                                .color(dev_col),
                                        );
                                        if is_outlier {
                                            status_pill(ui, "Outlier", pal.accent_crimson);
                                        }
                                    });
                                });
                                r.col(|ui| {
                                    ui.label(
                                        RichText::new(format_usd_compact(row.volume_24h_usd))
                                            .monospace()
                                            .size(11.5_f32),
                                    );
                                });
                                r.col(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            ProgressBar::new((row.share_pct / 100.0) as f32)
                                                .fill(pal.accent_gold_metallic)
                                                .desired_width(54.0_f32)
                                                .desired_height(7.5_f32),
                                        );
                                        ui.label(
                                            RichText::new(format!("{:.1}%", row.share_pct))
                                                .monospace()
                                                .size(11.0_f32),
                                        );
                                    });
                                });
                            });
                        }
                    });
            });
    });
}

fn grade_color_ui(ui: &Ui, g: ConcentrationGrade) -> Color32 {
    let pal = palette(ui);
    match g {
        ConcentrationGrade::Competitive => pal.accent_emerald,
        ConcentrationGrade::Moderate => pal.accent_amber,
        ConcentrationGrade::HighlyConcentrated => pal.accent_crimson,
    }
}

fn risk_color_pal(pal: crate::ui::theme::ThemePalette, r: RiskLevel) -> Color32 {
    match r {
        RiskLevel::Low => pal.accent_emerald,
        RiskLevel::Medium => pal.accent_amber,
        RiskLevel::High => {
            if pal.dark {
                Color32::from_rgb(250, 122, 54)
            } else {
                Color32::from_rgb(206, 74, 14)
            }
        }
        RiskLevel::Critical => pal.accent_crimson,
    }
}

fn risk_color_ui(ui: &Ui, r: RiskLevel) -> Color32 {
    risk_color_pal(palette(ui), r)
}

fn short_risk(r: RiskLevel) -> &'static str {
    match r {
        RiskLevel::Low => "Low",
        RiskLevel::Medium => "Watch",
        RiskLevel::High => "High",
        RiskLevel::Critical => "Crit",
    }
}

