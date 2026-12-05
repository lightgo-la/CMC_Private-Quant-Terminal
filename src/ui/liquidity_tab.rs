use crate::alerts::{AlertChannelsConfig, ConditionJoinMode, LiquidityAlertRule};
use crate::stats::liquidity::{AssetLiquidityReport, ConcentrationGrade, MarketType, RiskLevel};
use crate::ui::theme::{
    accent_bar, alert_drawer_frame, card_frame, channel_toggle_chip, gold_action_button, hhi_gauge,
    ensure_room_in_row, insight_banner, slider_room, leading_trailing_row, fitted_label, loading_card, plain_columns, text_width, section_heading, segmented_control, sortable_header, status_pill,
    ACCENT_AMBER, ACCENT_CRIMSON, ACCENT_CYAN, ACCENT_DISCORD, ACCENT_EMERALD, ACCENT_GOLD,
    ACCENT_GOLD_METALLIC, ACCENT_ROSE, ACCENT_TELEGRAM, ACCENT_VIOLET, ACCENT_WHATSAPP, BG_CARD,
    BORDER_HAIRLINE, BORDER_STRONG, BORDER_SUBTLE, KPI_CARD_MIN_HEIGHT, TEXT_GOLD_STRONG,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::{abbreviate_venue_label, format_price, format_usd_compact};
use egui::{
    Color32, CornerRadius, CursorIcon, Frame, Id, Margin, ProgressBar, RichText, ScrollArea,
    Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder};
use egui_plot::{
    Bar, BarChart, BoxElem, BoxPlot, BoxSpread, HLine, Legend, LineStyle, MarkerShape, Plot,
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
}

pub fn render_liquidity_tab(ui: &mut Ui, ctx: LiquidityViewContext<'_>) -> LiquidityTabActions {
    let mut actions = LiquidityTabActions::default();

    if ctx.reports.is_empty() {
        if !ctx.has_api_key {
            card_frame().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                accent_bar(ui, ACCENT_GOLD);
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0_f32);
                    ui.label(
                        RichText::new("실시간 유동성 · 거래소 괴리율 분석을 위해 CMC API Key가 필요합니다")
                            .strong()
                            .size(16.0_f32)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0_f32);
                    ui.label(
                        RichText::new(
                            "시뮬레이션 데이터 없이 100% 실시간 CMC Spot · 5대 글로벌 CEX · 온체인 DEX 풀을 병렬 교차 검증합니다.\n'03 알림 · MCP 센터'에서 API Key를 연결해 주세요.",
                        )
                        .size(12.0_f32)
                        .color(TEXT_SECONDARY),
                    );
                    ui.add_space(14.0_f32);
                    if gold_action_button(ui, "03 알림 · MCP 센터에서 API Key 등록하기", true) {
                        actions.open_mcp_center = true;
                        actions.focus_api_key = true;
                    }
                    ui.add_space(28.0_f32);
                });
            });
        } else if ctx.in_flight_rwa {
            loading_card(
                ui,
                "실시간 멀티거래소(Binance·Bybit·OKX·Kraken·Bitfinex) 및 DEX 풀을 교차 분석 중입니다...",
                "CMC 기준 시세와 온체인 유동성 풀의 HHI 집중도·사분위 괴리율을 병렬 계산하고 있습니다.",
            );
        } else {
            loading_card(
                ui,
                "실시간 유동성 스냅샷이 아직 수신되지 않았습니다",
                "아래 버튼을 눌러 최신 거래소·DEX 마켓 페어와 Box Plot 통계를 즉시 불러오세요.",
            );
            ui.add_space(6.0_f32);
            if gold_action_button(ui, "실시간 마켓 페어 지금 불러오기", true) {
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
        render_liquidity_verdict_banner(ui, selected);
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
    leading_trailing_row(ui, "liquidity_asset_strip", 300.0_f32, |ui| {
        ui.label(
            RichText::new("상세 분석 자산")
                .strong()
                .size(12.5_f32)
                .color(TEXT_SECONDARY),
        );

        for (idx, r) in reports.iter().enumerate() {
            let is_sel = idx == *selected_idx;
            let r_col = risk_color(r.risk_level);
            let bg = if is_sel {
                Color32::from_rgba_unmultiplied(36, 108, 236, 44)
            } else {
                BG_CARD
            };
            let stroke = if is_sel {
                Stroke::new(1.6_f32, ACCENT_GOLD)
            } else {
                Stroke::new(1.0_f32, BORDER_SUBTLE)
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
                                    TEXT_GOLD_STRONG
                                } else {
                                    TEXT_PRIMARY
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
                    "{} ({})\n실시간 마켓 수: {}곳 · HHI: {:.0} · 스프레드: {:.1} bps",
                    r.name, r.category, r.market_count, r.hhi.hhi_10000, r.spread.spread_bps
                ));
            if click_resp.hovered() && !is_sel {
                ui.painter().rect_stroke(
                    click_resp.rect,
                    CornerRadius::same(9),
                    Stroke::new(1.2_f32, ACCENT_GOLD),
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
                "유동성 알림 ON · 조건"
            } else if *show_alert_drawer {
                "알림 조건 접기"
            } else {
                "메신저 알림 조건 설정"
            };
            if gold_action_button(ui, alert_btn, alert_enabled || *show_alert_drawer) {
                *show_alert_drawer = !*show_alert_drawer;
            }
            if ui
                .button("JSON 내보내기")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.export_liquidity_json = true;
            }
            if ui
                .button("실시간 새로고침")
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

    alert_drawer_frame(rule.enabled).show(ui, |ui| {
        accent_bar(
            ui,
            if rule.enabled {
                ACCENT_GOLD
            } else {
                ACCENT_GOLD_METALLIC
            },
        );

        let mut open_center = false;
        let mut send_now = false;
        leading_trailing_row(ui, "liquidity_alert_drawer_head", 360.0_f32, |ui| {
            if ui
                .checkbox(
                    &mut rule.enabled,
                    RichText::new("유동성 · Box Plot 조건부 푸시 알림")
                        .strong()
                        .size(13.0_f32)
                        .color(TEXT_PRIMARY),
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
                    (ConditionJoinMode::Any, "OR (단일 충족)"),
                    (ConditionJoinMode::All, "AND (전체 충족)"),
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
                &format!("현재 충족 {matching_now}자산"),
                if matching_now > 0 {
                    ACCENT_CRIMSON
                } else {
                    ACCENT_EMERALD
                },
            );

        }, |ui| {
            if ui
                .button("채널 토큰·웹훅 설정")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                open_center = true;
            }
            if gold_action_button(ui, &format!("{sel_sym} 리포트 즉시 발송"), false) {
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
                .checkbox(&mut rule.check_spread, "스프레드(이상치 제외) ≥")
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
                .checkbox(&mut rule.check_outliers, "이상치 풀 ≥")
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
                    egui::Slider::new(&mut out_i32, 1..=5).suffix("곳"),
                )
                .changed()
            {
                rule.min_outlier_venues = out_i32 as usize;
                actions.alert_rule_changed = true;
            }

            ui.separator();
            if ui
                .checkbox(&mut rule.check_risk_score, "리스크 ≥")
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
                        .suffix("점"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            let mut cd_i32 = rule.cooldown_secs as i32;
            ui.label(RichText::new("쿨다운:").size(11.5_f32).color(TEXT_SECONDARY));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(egui::Slider::new(&mut cd_i32, 30..=900).suffix("초"))
                .changed()
            {
                rule.cooldown_secs = cd_i32 as u64;
                actions.alert_rule_changed = true;
            }

            ui.label(RichText::new("자산 필터:").size(11.5_f32).color(TEXT_SECONDARY));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut rule.symbol_filter)
                        .desired_width(130.0_f32)
                        .hint_text("전체 (예: PAXG, USDY)"),
                )
                .changed()
            {
                actions.alert_rule_changed = true;
            }
        });
    });
}

fn render_liquidity_verdict_banner(ui: &mut Ui, selected: &AssetLiquidityReport) {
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
        "집중도는 판단할 수 없으며"
    } else {
        match selected.hhi.grade {
            ConcentrationGrade::Competitive => "거래소에 고르게 분산되어 있으며",
            ConcentrationGrade::Moderate => "일부 주요 거래소에 다소 집중되어 있으며",
            ConcentrationGrade::HighlyConcentrated => {
                "상위 거래소 쏠림이 강해 유동성 집중 리스크가 높으며"
            }
        }
    };

    let headline = format!(
        "{} ({}) — {} (리스크 {:.0}/100)",
        selected.symbol,
        selected.name,
        selected.risk_level.label_ko(),
        selected.risk_score
    );

    let price_detail = match (min_venue, max_venue) {
        (Some(lo), Some(hi)) if selected.market_count > 1 => format!(
            "최저가 {}({})와 최고가 {}({}) 간 가격 차이는 {:.3}% ({:.1} bps)입니다.",
            lo.exchange,
            format_price(lo.price_usd),
            hi.exchange,
            format_price(hi.price_usd),
            selected.spread.max_min_spread_pct,
            selected.spread.spread_bps
        ),
        _ => "단일 집계 기준입니다.".to_string(),
    };

    let coverage_note = if selected.hhi.is_reliable() {
        String::new()
    } else {
        format!(" (커버리지 {:.0}%)", selected.hhi.coverage_pct)
    };
    let subtext = format!(
        "식별된 {}개 마켓 중 1위({}) 점유율 {:.1}%로 {}, {}{}",
        selected.market_count,
        top_venue,
        selected.hhi.top1_share_pct,
        conc_desc,
        price_detail,
        coverage_note
    );

    insight_banner(
        ui,
        risk_color(selected.risk_level),
        short_risk(selected.risk_level),
        &headline,
        &subtext,
        |ui| {
            status_pill(ui, &selected.category, ACCENT_GOLD);
        },
    );
}

fn render_liquidity_kpis(ui: &mut Ui, selected: &AssetLiquidityReport) {
    plain_columns(ui, 3, |cols| {
        card_frame().show(&mut cols[0], |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(KPI_CARD_MIN_HEIGHT);
            let accent = grade_color(selected.hhi.grade);
            accent_bar(ui, accent);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("유동성 쏠림 지수 (DOJ/FTC HHI)")
                        .size(11.5_f32)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                if selected.hhi.is_reliable() {
                    status_pill(ui, selected.hhi.grade.label_ko(), accent);
                } else {
                    status_pill(ui, "판단 불가 (커버리지 부족)", ACCENT_AMBER);
                }
            });
            fitted_label(
                ui,
                &format!(
                    "{:.0}점  (식별 거래소 기준 실질 {:.1}곳)",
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
                    "1위 {:.1}% · 상위 3곳 {:.1}% · 총 거래량 {}",
                    selected.hhi.top1_share_pct,
                    selected.hhi.top3_share_pct,
                    format_usd_compact(selected.total_volume_24h)
                ))
                .size(10.5_f32)
                .color(TEXT_MUTED),
            );
            ui.label(
                RichText::new(format!(
                    "식별 거래소 커버리지 {:.0}% (나머지는 '기타' 합산 추정치라 HHI에서 제외){}",
                    selected.hhi.coverage_pct,
                    if selected.hhi.is_reliable() { "" } else { " · 참고용" }
                ))
                .size(10.0_f32)
                .color(if selected.hhi.is_reliable() { TEXT_MUTED } else { ACCENT_AMBER }),
            )
            .on_hover_text(
                "CMC 총 거래량 중 개별 거래소·풀로 확인되지 않은 부분은 하나의 '기타' 묶음으로 표시됩니다. \
                 묶음을 거래소 하나로 세면 집중도가 부풀려지므로 HHI·스프레드·Box Plot에서는 빼고 계산합니다.",
            );
        });

        card_frame().show(&mut cols[1], |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(KPI_CARD_MIN_HEIGHT);
            let sp_col = if selected.spread.spread_bps > 80.0 {
                ACCENT_CRIMSON
            } else if selected.spread.spread_bps > 35.0 {
                ACCENT_AMBER
            } else {
                ACCENT_EMERALD
            };
            accent_bar(ui, sp_col);
            ui.label(
                RichText::new("거래소 간 최대 가격 괴리 (Max - Min)")
                    .size(11.5_f32)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            fitted_label(
                ui,
                &format!(
                    "{:.3}%  ({:.1} bps)",
                    selected.spread.max_min_spread_pct, selected.spread.spread_bps
                ),
                19.5_f32,
                11.0_f32,
                true,
                true,
                sp_col,
            );
            let (rule_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0_f32), Sense::hover());
            ui.painter().line_segment(
                [
                    egui::pos2(rule_rect.left(), rule_rect.center().y),
                    egui::pos2(rule_rect.right(), rule_rect.center().y),
                ],
                Stroke::new(1.0_f32, BORDER_HAIRLINE),
            );
            ui.label(
                RichText::new(format!(
                    "거래량 가중 평균가(VWAP): {}",
                    format_price(selected.spread.vwap)
                ))
                .size(11.5_f32)
                .color(TEXT_PRIMARY),
            );
            ui.label(
                RichText::new(format!(
                    "최저 {} ~ 최고 {}  (IQR 폭 {:.3}%)",
                    format_price(selected.spread.min_price),
                    format_price(selected.spread.max_price),
                    selected.spread.iqr_spread_pct
                ))
                .size(10.5_f32)
                .color(TEXT_MUTED),
            );
            ui.label(
                RichText::new(format!(
                    "이상치 제외 스프레드 {:.1} bps (리스크 점수·스프레드 알림 기준)",
                    selected.spread.robust_spread_bps
                ))
                .size(10.5_f32)
                .color(TEXT_SECONDARY),
            );
        });

        card_frame().show(&mut cols[2], |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(KPI_CARD_MIN_HEIGHT);
            let r_col = risk_color(selected.risk_level);
            accent_bar(ui, r_col);
            let p = &selected.price_percentiles;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("종합 리스크 & 가격 사분위수")
                        .size(11.5_f32)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                status_pill(
                    ui,
                    &format!("이상치 풀 {}곳", p.outliers.len()),
                    if p.outliers.is_empty() {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_CRIMSON
                    },
                );
            });
            fitted_label(
                ui,
                &format!(
                    "리스크 {:.1}/100  ·  중앙값 {}",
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
                    .desired_height(8.5_f32),
            );
            ui.label(
                RichText::new(format!(
                    "Q1 {} ~ Q3 {}  (P5~P95: {}~{})",
                    format_price(p.q1),
                    format_price(p.q3),
                    format_price(p.p5),
                    format_price(p.p95)
                ))
                .size(10.5_f32)
                .color(TEXT_MUTED),
            );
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
    let cur_idx = *selected_idx;
    let selected = &reports[cur_idx];

    let overlay_id = Id::new("liq_boxplot_show_exchange_swarm");
    let mut show_exchange_points: bool = ui.data(|d| d.get_temp(overlay_id)).unwrap_or(true);

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD_METALLIC);

        let usd_label = format!("{} USD 분포", selected.symbol);
        let mut view_changed = false;
        let mut toggle_full_width = false;
        let full_width_now = *full_width_chart;
        let mode_now = *boxplot_mode;
        leading_trailing_row(ui, "liquidity_compare_head", 300.0_f32, |ui| {
            if segmented_control(
                ui,
                boxplot_mode,
                &[
                    (BoxPlotViewMode::AllAssetsDeviationBps, "괴리 Box+거래소"),
                    (BoxPlotViewMode::MultiExchangeGroupedBps, "거래소별 괴리 비교"),
                    (BoxPlotViewMode::MultiAssetShareStack, "점유율 스택 비교"),
                    (BoxPlotViewMode::HhiVsSpreadMatrix, "HHI×스프레드 맵"),
                    (BoxPlotViewMode::SelectedAssetUsdPrice, &usd_label),
                ],
            ) {
                view_changed = true;
            }
        }, |ui| {
            let fw_label = if full_width_now {
                "2단 분할 보기"
            } else {
                "차트 전체폭 확대"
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
                        RichText::new("거래소 점 오버레이")
                            .size(10.8_f32)
                            .color(TEXT_SECONDARY),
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
                    RichText::new("비교 자산:")
                        .size(10.8_f32)
                        .strong()
                        .color(TEXT_MUTED),
                );
                if ui
                    .small_button("전체")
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
                    .small_button("RWA만")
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
                    .small_button("메이저·페그만")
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
                            Color32::from_rgba_unmultiplied(24, 90, 219, 28)
                        } else {
                            BG_CARD
                        })
                        .stroke(if on {
                            Stroke::new(1.2_f32, ACCENT_GOLD)
                        } else {
                            Stroke::new(1.0_f32, BORDER_SUBTLE)
                        })
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&r.symbol)
                                    .size(10.5_f32)
                                    .strong()
                                    .color(if on { TEXT_GOLD_STRONG } else { TEXT_MUTED }),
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

fn render_deviation_boxplot_with_venues(
    ui: &mut Ui,
    reports: &[AssetLiquidityReport],
    filtered_idxs: &[usize],
    selected_idx: &mut usize,
    show_exchange_points: bool,
    plot_height: f32,
) {
    ui.label(
        RichText::new("사분위 박스 + 개별 거래소(Binance·Bybit·OKX·Kraken·DEX) 실시간 괴리율 오버레이 · 범례 클릭으로 거래소별 비교 가능")
            .size(10.8_f32)
            .color(TEXT_MUTED),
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
            ACCENT_GOLD
        } else {
            risk_color(r.risk_level)
        };
        let fill_base = if is_sel {
            ACCENT_GOLD_METALLIC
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
                "{} | HHI {:.0} | 스프레드 {:.1}bps",
                r.symbol, r.hhi.hhi_10000, r.spread.spread_bps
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

    let plot_resp = Plot::new("rwa_deviation_boxplot")
        .height(plot_height)
        .legend(Legend::default())
        .y_axis_label("VWAP 대비 괴리 (bps)")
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
                let tag = if best.is_outlier { " [이상치 풀]" } else { "" };
                return format!(
                    "{} · {} ({}){}\n괴리: {:+.2} bps  |  체결가: {}\n24h 거래량: {} (점유 {:.1}%)",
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
                format!("괴리: {:+.1} bps", pt.y)
            } else {
                format!("{name}\n괴리: {:+.1} bps", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(0.0)
                    .name("VWAP 기준 (0 bps)")
                    .color(BORDER_STRONG)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.box_plot(BoxPlot::new(boxes).name("사분위 분포 (Q1~중앙~Q3)"));

            if show_exchange_points {
                for (pts, label, col, shape) in [
                    (binance_pts, "Binance", ACCENT_GOLD, MarkerShape::Circle),
                    (bybit_pts, "Bybit", ACCENT_AMBER, MarkerShape::Square),
                    (okx_pts, "OKX", ACCENT_CYAN, MarkerShape::Circle),
                    (kraken_pts, "Kraken", ACCENT_EMERALD, MarkerShape::Up),
                    (bitfinex_pts, "Bitfinex", ACCENT_ROSE, MarkerShape::Down),
                    (dex_pts, "온체인 DEX 풀", ACCENT_VIOLET, MarkerShape::Diamond),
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
                        .name("이상치 마켓 (>1.5·IQR)")
                        .radius(6.0_f32)
                        .color(ACCENT_CRIMSON),
                );
            }
        });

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
    ui.label(
        RichText::new("자산별로 주요 거래소(Binance·Bybit·OKX·Kraken·Bitfinex) 및 대표 DEX 풀의 프리미엄/디스카운트(bps)를 나란히 비교합니다")
            .size(10.8_f32)
            .color(TEXT_MUTED),
    );

    let venues: [(&str, Color32, f64); 6] = [
        ("Binance", ACCENT_GOLD, -0.30),
        ("Bybit", ACCENT_AMBER, -0.18),
        ("OKX", ACCENT_CYAN, -0.06),
        ("Kraken", ACCENT_EMERALD, 0.06),
        ("Bitfinex", ACCENT_ROSE, 0.18),
        ("Top DEX", ACCENT_VIOLET, 0.30),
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
    let plot_resp = Plot::new("multi_exchange_grouped_bps_plot")
        .height(plot_height)
        .legend(Legend::default())
        .y_axis_label("VWAP 대비 괴리 (bps)")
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
                    .color(BORDER_STRONG)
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
        });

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
    ui.label(
        RichText::new("전체 비교 자산의 유동성 집중 구조(1위 CEX · 2~3위 CEX · 기타 CEX · 온체인 DEX 비중 %)를 한 차트에서 비교합니다")
            .size(10.8_f32)
            .color(TEXT_MUTED),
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
                .fill(ACCENT_GOLD),
        );
        base += top1_cex;

        top23_bars.push(
            Bar::new(x, top23_cex)
                .base_offset(base)
                .width(0.52)
                .fill(ACCENT_CYAN),
        );
        base += top23_cex;

        rest_cex_bars.push(
            Bar::new(x, rest_cex)
                .base_offset(base)
                .width(0.52)
                .fill(ACCENT_EMERALD),
        );
        base += rest_cex;

        dex_bars.push(
            Bar::new(x, dex_pct)
                .base_offset(base)
                .width(0.52)
                .fill(ACCENT_VIOLET),
        );
    }

    let idxs_click = filtered_idxs.to_vec();
    let plot_resp = Plot::new("multi_asset_share_stack_plot")
        .height(plot_height)
        .legend(Legend::default())
        .y_axis_label("점유율 합계 (100%)")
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
            plot_ui.bar_chart(BarChart::new(top1_bars).name("1위 CEX 점유율 (%)").color(ACCENT_GOLD));
            plot_ui.bar_chart(
                BarChart::new(top23_bars)
                    .name("2~3위 CEX 점유율 (%)")
                    .color(ACCENT_CYAN),
            );
            plot_ui.bar_chart(
                BarChart::new(rest_cex_bars)
                    .name("기타 글로벌 CEX (%)")
                    .color(ACCENT_EMERALD),
            );
            plot_ui.bar_chart(
                BarChart::new(dex_bars)
                    .name("온체인 DEX 점유율 (%)")
                    .color(ACCENT_VIOLET),
            );
        });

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
    ui.label(
        RichText::new("X축: HHI 집중도(1,500 · 2,500 규제 경계) × Y축: 거래소 간 최대 스프레드(bps) · 점 클릭 시 자산 전환")
            .size(10.8_f32)
            .color(TEXT_MUTED),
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
                spread_bps: r.spread.spread_bps,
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
        .x_axis_label("HHI 유동성 집중도 (0 ~ 10,000)")
        .y_axis_label("최대 가격 괴리 스프레드 (bps)")
        .label_formatter(move |_name, pt| {
            if let Some(best) = bubbles_hover.iter().min_by(|a, b| {
                let da = ((a.hhi - pt.x) / 300.0).hypot((a.spread_bps - pt.y) / 8.0);
                let db = ((b.hhi - pt.x) / 300.0).hypot((b.spread_bps - pt.y) / 8.0);
                da.total_cmp(&db)
            }) {
                let dist = ((best.hhi - pt.x) / 300.0).hypot((best.spread_bps - pt.y) / 8.0);
                if dist < 1.2 {
                    return format!(
                        "{} (리스크 {:.1}/100)\nHHI 집중도: {:.0}  |  스프레드: {:.1} bps\n24h 총 거래량: {}",
                        best.symbol,
                        best.risk_score,
                        best.hhi,
                        best.spread_bps,
                        format_usd_compact(best.vol_usd)
                    );
                }
            }
            format!("HHI: {:.0}\n스프레드: {:.1} bps", pt.x, pt.y)
        })
        .show(ui, |plot_ui| {
            plot_ui.vline(
                VLine::new(1500.0)
                    .name("분산 양호 경계 (HHI 1,500)")
                    .color(ACCENT_EMERALD)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.vline(
                VLine::new(2500.0)
                    .name("고집중 위험 경계 (HHI 2,500)")
                    .color(ACCENT_CRIMSON)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(45.0)
                    .name("스프레드 주의선 (45 bps)")
                    .color(ACCENT_AMBER)
                    .style(LineStyle::Dotted { spacing: 4.5_f32 }),
            );

            for b in &bubbles {
                let is_sel = b.rep_idx == *selected_idx;
                let col = if is_sel {
                    ACCENT_GOLD
                } else {
                    risk_color(b.risk_level)
                };
                let radius = ((b.vol_usd.max(1e5).log10() - 4.5) * 1.6).clamp(5.5, 13.0) as f32;
                plot_ui.points(
                    Points::new(vec![[b.hhi, b.spread_bps]])
                        .name(&b.symbol)
                        .radius(if is_sel { radius + 2.0 } else { radius })
                        .color(col),
                );
                plot_ui.text(Text::new(
                    PlotPoint::new(b.hhi, b.spread_bps + 2.4),
                    RichText::new(&b.symbol)
                        .size(10.8_f32)
                        .strong()
                        .color(if is_sel {
                            TEXT_GOLD_STRONG
                        } else {
                            TEXT_PRIMARY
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
    ui.horizontal(|ui| {
        status_pill(
            ui,
            &format!("VWAP {}", format_price(selected.spread.vwap)),
            ACCENT_CYAN,
        );
        ui.label(
            RichText::new("사분위 박스(X=0)와 개별 거래소·DEX 풀의 실시간 USD 체결가를 한 차트에서 비교합니다")
                .size(11.0_f32)
                .color(TEXT_MUTED),
        );
    });

    let pp = &selected.price_percentiles;
    let elem = BoxElem::new(
        0.0,
        BoxSpread::new(pp.whisker_low, pp.q1, pp.median, pp.q3, pp.whisker_high),
    )
    .name(format!("{} 전체 사분위 IQR", selected.symbol))
    .box_width(0.45)
    .whisker_width(0.28)
    .fill(Color32::from_rgba_unmultiplied(56, 128, 246, 88))
    .stroke(Stroke::new(2.2_f32, ACCENT_GOLD));

    let rows: Vec<_> = selected
        .market_rows
        .iter()
        .filter(|r| !r.aggregate)
        .take(10)
        .collect();
    let mut x_labels = vec!["전체 IQR".to_string()];
    for r in &rows {
        x_labels.push(abbreviate_venue_label(&r.exchange, 11));
    }
    let labels_axis = x_labels;

    Plot::new("single_asset_usd_boxplot")
        .height(plot_height)
        .legend(Legend::default())
        .y_axis_label("체결가 (USD)")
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
                    .color(ACCENT_CYAN)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.box_plot(BoxPlot::new(vec![elem]).name("USD 가격 IQR"));

            for (i, r) in rows.iter().enumerate() {
                let x = (i + 1) as f64;
                let col = match r.market_type {
                    MarketType::Cex => ACCENT_GOLD,
                    MarketType::Dex => ACCENT_VIOLET,
                    MarketType::RwaPrimary => ACCENT_EMERALD,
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
    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD_METALLIC);
        ui.horizontal(|ui| {
            section_heading(
                ui,
                &format!("{} 거래소·풀별 점유율 (%)", selected.symbol),
                ACCENT_CYAN,
            );
            status_pill(ui, "CEX", ACCENT_CYAN);
            status_pill(ui, "DEX", ACCENT_VIOLET);
            status_pill(ui, "RWA", ACCENT_EMERALD);
        });
        ui.label(
            RichText::new(format!(
                "식별된 거래소·풀만 표시합니다 (총 거래량의 {:.0}%). 나머지는 개별 거래소를 알 수 없는 합산 추정치입니다.",
                selected.hhi.coverage_pct
            ))
            .size(11.0_f32)
            .color(TEXT_MUTED),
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
                MarketType::Cex => ACCENT_CYAN,
                MarketType::Dex => ACCENT_VIOLET,
                MarketType::RwaPrimary => ACCENT_EMERALD,
            };
            bars.push(
                Bar::new(x, row.share_pct)
                    .width(0.55)
                    .fill(color)
                    .name(format!(
                        "{} ({}) · 점유 {:.1}% · HHI기여 {:.0}",
                        row.exchange, row.chain, row.share_pct, row.hhi_contrib_10000
                    )),
            );
            x_names.push(row.exchange.clone());
        }

        let names_for_axis = x_names;
        Plot::new("venue_share_barchart")
            .height(plot_height)
            .legend(Legend::default())
            .y_axis_label("점유율 (%)")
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
            .show(ui, |plot_ui| {
                plot_ui.bar_chart(BarChart::new(bars).name("거래소별 점유율 (%)"));
            });
    });
}

fn render_venue_breakdown_table(
    ui: &mut Ui,
    selected: &AssetLiquidityReport,
    sort_state: &mut LiquiditySortState,
    table_h: f32,
) {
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

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD_METALLIC);
        ui.horizontal(|ui| {
            section_heading(
                ui,
                &format!(
                    "{} 실시간 거래소·체인별 상세 마켓 페어 ({}곳)",
                    selected.symbol, selected.market_count
                ),
                ACCENT_GOLD,
            );
            ui.label(
                RichText::new("헤더 클릭으로 정렬 · 사분위 이탈(>1.5·IQR) 풀은 이상치 배지 표시")
                    .size(11.0_f32)
                    .color(TEXT_MUTED),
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
                                "거래소 / DEX 풀",
                                sort_state.venue_col == VenueSortCol::Exchange,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::Exchange);
                            }
                        });
                        header.col(|ui| {
                            ui.label(
                                RichText::new("유형 · 체인")
                                    .size(11.5_f32)
                                    .strong()
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        header.col(|ui| {
                            ui.label(
                                RichText::new("마켓 페어")
                                    .size(11.5_f32)
                                    .strong()
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "체결가",
                                sort_state.venue_col == VenueSortCol::Price,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::Price);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "VWAP 괴리",
                                sort_state.venue_col == VenueSortCol::VwapDev,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::VwapDev);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "24h 거래량",
                                sort_state.venue_col == VenueSortCol::Volume,
                                sort_state.venue_desc,
                            ) {
                                sort_state.toggle_venue(VenueSortCol::Volume);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "점유율",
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
                                            RichText::new(format!("{} · 합산 추정", row.exchange))
                                                .italics()
                                                .color(TEXT_MUTED),
                                        )
                                        .on_hover_text(
                                            "개별 거래소로 확인되지 않은 거래량 묶음입니다. 가격은 CMC 기준가이며 HHI·스프레드 계산에서 제외됩니다.",
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new(&row.exchange).strong().color(TEXT_PRIMARY),
                                        );
                                    }
                                });
                                r.col(|ui| {
                                    let t_col = match row.market_type {
                                        MarketType::Cex => ACCENT_CYAN,
                                        MarketType::Dex => ACCENT_VIOLET,
                                        MarketType::RwaPrimary => ACCENT_EMERALD,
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
                                                .color(TEXT_SECONDARY),
                                        );
                                    });
                                });
                                r.col(|ui| {
                                    ui.label(
                                        RichText::new(&row.pair)
                                            .monospace()
                                            .size(11.0_f32)
                                            .color(TEXT_SECONDARY),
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
                                        ACCENT_CRIMSON
                                    } else if row.vwap_dev_bps.abs() > 25.0 {
                                        ACCENT_AMBER
                                    } else {
                                        ACCENT_EMERALD
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{:+.1} bps", row.vwap_dev_bps))
                                                .monospace()
                                                .strong()
                                                .color(dev_col),
                                        );
                                        if is_outlier {
                                            status_pill(ui, "이상치", ACCENT_CRIMSON);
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
                                                .fill(ACCENT_GOLD_METALLIC)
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

fn grade_color(g: ConcentrationGrade) -> Color32 {
    match g {
        ConcentrationGrade::Competitive => ACCENT_EMERALD,
        ConcentrationGrade::Moderate => ACCENT_AMBER,
        ConcentrationGrade::HighlyConcentrated => ACCENT_CRIMSON,
    }
}

fn risk_color(r: RiskLevel) -> Color32 {
    match r {
        RiskLevel::Low => ACCENT_EMERALD,
        RiskLevel::Medium => ACCENT_AMBER,
        RiskLevel::High => Color32::from_rgb(206, 74, 14),
        RiskLevel::Critical => ACCENT_CRIMSON,
    }
}

fn short_risk(r: RiskLevel) -> &'static str {
    match r {
        RiskLevel::Low => "안정",
        RiskLevel::Medium => "주의",
        RiskLevel::High => "경고",
        RiskLevel::Critical => "위험",
    }
}
