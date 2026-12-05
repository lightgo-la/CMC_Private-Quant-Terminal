use crate::alerts::{AlertChannelsConfig, AnomalyAlertRule, AnomalyTriggerScope};
use crate::stats::online::{AssetAnomalyTracker, TickMetricPoint};
use crate::ui::theme::{
    accent_bar, alert_drawer_frame, card_frame, channel_toggle_chip, gold_action_button,
    ensure_room_in_row, insight_banner, slider_room, kpi_card, leading_trailing_row, loading_card, plain_columns, text_width, section_heading, segmented_control, sortable_header,
    status_pill, zscore_meter, ToastKind, ToastNotice, ACCENT_AMBER, ACCENT_CRIMSON, ACCENT_CYAN,
    ACCENT_DISCORD, ACCENT_EMERALD, ACCENT_GOLD, ACCENT_GOLD_METALLIC, ACCENT_ROSE,
    ACCENT_TELEGRAM, ACCENT_VIOLET, ACCENT_WHATSAPP, BG_CANVAS, BG_CARD, BORDER_STRONG,
    BORDER_SUBTLE, TEXT_GOLD_STRONG, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::{format_price, format_timestamp_hms, format_usd_compact};
use egui::{
    Color32, CornerRadius, CursorIcon, Frame, Id, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
};
use egui_extras::{Column, TableBuilder};
use egui_plot::{
    HLine, Legend, Line, LineStyle, MarkerShape, Plot, PlotPoint, PlotPoints, Points, Polygon,
    Text, VLine,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const COMPARISON_PALETTE: [Color32; 8] = [
    ACCENT_GOLD,
    ACCENT_CYAN,
    ACCENT_VIOLET,
    ACCENT_EMERALD,
    ACCENT_CRIMSON,
    ACCENT_AMBER,
    ACCENT_ROSE,
    Color32::from_rgb(14, 98, 168),
];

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
    ZScore,
    VolumeBand,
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
    pub new_toast: Option<ToastNotice>,
}

pub fn render_anomaly_tab(ui: &mut Ui, ctx: AnomalyViewContext<'_>) -> AnomalyTabActions {
    let mut actions = AnomalyTabActions::default();

    if ctx.trackers.is_empty() {
        if !ctx.has_api_key {
            card_frame().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                accent_bar(ui, ACCENT_GOLD);
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0_f32);
                    ui.label(
                        RichText::new("실시간 CoinMarketCap API Key 연결이 필요합니다")
                            .strong()
                            .size(16.0_f32)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0_f32);
                    ui.label(
                        RichText::new(
                            "이 터미널은 시뮬레이션 없이 100% 실시간 CMC Spot · 온체인 DEX 스트림으로만 동작합니다.\n'03 알림 · MCP 센터'에서 CMC Pro API Key를 등록하면 즉시 실시간 감시가 시작됩니다.",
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
        } else if ctx.in_flight_ticks {
            loading_card(
                ui,
                "실시간 CMC Spot 및 온체인 DEX 스트림을 연결하는 중입니다...",
                "상위 현물 종목과 Ethereum · Solana DEX 유동성 풀 데이터를 병렬 수신하고 있습니다.",
            );
        } else {
            loading_card(
                ui,
                "수신된 실시간 종목 데이터가 아직 없습니다",
                "아래 버튼을 눌러 실시간 CMC 스트림을 즉시 조회해 주세요.",
            );
            ui.add_space(6.0_f32);
            if gold_action_button(ui, "실시간 CMC 스트림 지금 수신", true) {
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
            cached_mcp_json: ctx.cached_mcp_json,
            alert_enabled: ctx.alert_rule.enabled,
            show_alert_drawer: ctx.show_alert_drawer,
            chart_view: ctx.chart_view,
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

    ui.add_space(9.0_f32);

    let avail_w = ui.available_width();
    let left_w = (avail_w * 0.34_f32).clamp(310.0_f32, 420.0_f32);

    egui::SidePanel::left("anomaly_watchlist_panel")
        .resizable(true)
        .default_width(left_w)
        .min_width(295.0_f32)
        .max_width(510.0_f32)
        .frame(egui::Frame::NONE.fill(BG_CANVAS))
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
                &mut actions,
            );
        });

    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(BG_CANVAS)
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
    cached_mcp_json: &'a str,
    alert_enabled: bool,
    show_alert_drawer: &'a mut bool,
    chart_view: &'a mut AnomalyChartView,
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
        cached_mcp_json,
        alert_enabled,
        show_alert_drawer,
        chart_view,
    } = input;
    let active_anomalies: Vec<(usize, &AssetAnomalyTracker)> = trackers
        .iter()
        .enumerate()
        .filter(|(_, t)| t.latest_max_abs_z >= z_threshold)
        .collect();

    let alert_btn_label = if alert_enabled {
        "알림 감시 ON · 조건"
    } else if *show_alert_drawer {
        "알림 조건 접기"
    } else {
        "메신저 알림 조건 설정"
    };

    if let Some(&(peak_i, peak_tr)) = active_anomalies
        .iter()
        .max_by(|a, b| a.1.latest_max_abs_z.total_cmp(&b.1.latest_max_abs_z))
    {
        let (dom_chan, dom_z) = peak_tr.dominant_channel_and_z();
        let context_metric = if dom_chan.is_price() {
            format!("틱 수익률 {:+.2} bps", peak_tr.latest_log_return_bps)
        } else {
            let ratio = if peak_tr.volume_welford.mean() > 1.0 {
                peak_tr.latest_volume / peak_tr.volume_welford.mean()
            } else {
                1.0
            };
            format!("평소 거래량 대비 {ratio:.2}배")
        };

        let headline = format!(
            "실시간 이상치 {}건 포착 — {} ({} {:+.2}σ, {})",
            active_anomalies.len(),
            peak_tr.symbol,
            dom_chan.label_ko(),
            dom_z,
            context_metric
        );
        let sub = format!(
            "임계치 ±{z_threshold:.1}σ 초과 종목이 감지되었습니다. 누적 MCP 이벤트 {total_anomalies}건 기록됨."
        );
        insight_banner(ui, ACCENT_CRIMSON, "이상치 경보", &headline, &sub, |ui| {
            if gold_action_button(ui, alert_btn_label, alert_enabled || *show_alert_drawer) {
                *show_alert_drawer = !*show_alert_drawer;
            }
            if ui
                .button("다중 종목 비교 차트")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                *chart_view = AnomalyChartView::MultiAssetZScore;
                actions.comparison_changed = true;
            }
            if ui
                .button("MCP JSON 복사")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                ui.ctx().copy_text(cached_mcp_json.to_string());
                actions.new_toast = Some(ToastNotice::new(
                    "이상치 MCP 컨텍스트 JSON을 클립보드에 복사했습니다.",
                    ToastKind::Success,
                ));
            }
            if ui
                .button(format!("{} 상세", peak_tr.symbol))
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                *selected_idx = peak_i;
            }
        });
    } else {
        let warming = trackers.iter().all(|t| t.volume_welford.count() < 5);
        let (accent, badge, headline, sub) = if warming {
            (
                ACCENT_GOLD,
                "실시간 기준선 수집 중",
                format!(
                    "CMC 실시간 {}개 종목의 변동성 기준선을 수집하고 있습니다",
                    trackers.len()
                ),
                "최소 5틱 수집 완료 후 로그수익률·로그거래량 Z-Score 실시간 판정이 활성화됩니다 (SQLite 자동 보존)."
                    .to_string(),
            )
        } else {
            (
                ACCENT_EMERALD,
                "시장 안정",
                format!(
                    "실시간 감시 중인 {}개 종목 모두 정상 변동성 범위(±{:.1}σ 이내)입니다",
                    trackers.len(),
                    z_threshold
                ),
                format!(
                    "CMC Live Spot · DEX 병렬 감시 가동 중 · 차트 상단 탭에서 다중 종목 수익률·Z-Score·4분면 비교가 가능합니다 (누적 {total_anomalies}건)"
                ),
            )
        };
        insight_banner(ui, accent, badge, &headline, &sub, |ui| {
            if gold_action_button(ui, alert_btn_label, alert_enabled || *show_alert_drawer) {
                *show_alert_drawer = !*show_alert_drawer;
            }
            let is_multi = !matches!(*chart_view, AnomalyChartView::Dual | AnomalyChartView::SingleFocus);
            if ui
                .button(if is_multi {
                    "개별 상세 차트로"
                } else {
                    "한 차트 다중 비교"
                })
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                *chart_view = if is_multi {
                    AnomalyChartView::Dual
                } else {
                    AnomalyChartView::MultiAssetZScore
                };
                actions.comparison_changed = true;
            }
        });
    }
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
        leading_trailing_row(ui, "anomaly_alert_drawer_head", 360.0_f32, |ui| {
            if ui
                .checkbox(
                    &mut rule.enabled,
                    RichText::new("실시간 이상치 자동 푸시 알림")
                        .strong()
                        .size(13.0_f32)
                        .color(TEXT_PRIMARY),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .changed()
            {
                actions.alert_rule_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("수신 채널:").size(11.5_f32).color(TEXT_SECONDARY));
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
                &format!("현재 부합 {matching_now}종목"),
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
            if gold_action_button(ui, &format!("{sel_sym} 브리핑 즉시 발송"), false) {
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
                    (AnomalyTriggerScope::AllChannels, "전체(거래량·가격)"),
                    (AnomalyTriggerScope::VolumeOnly, "거래량만"),
                    (AnomalyTriggerScope::PriceOnly, "가격만"),
                    (AnomalyTriggerScope::SimultaneousBoth, "동시 급변"),
                ],
            ) {
                actions.alert_rule_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("최소 |Z|:").size(11.5_f32).color(TEXT_SECONDARY));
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
                    .small_button("차트 감도 동기화")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                rule.min_abs_z = chart_z_threshold;
                actions.alert_rule_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("거래량 배수 ≥").size(11.5_f32).color(TEXT_SECONDARY));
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
            ui.label(RichText::new("쿨다운:").size(11.5_f32).color(TEXT_SECONDARY));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(egui::Slider::new(&mut cd_i32, 10..=600).suffix("초"))
                .changed()
            {
                rule.cooldown_secs = cd_i32 as u64;
                actions.alert_rule_changed = true;
            }

            ui.label(RichText::new("종목 필터:").size(11.5_f32).color(TEXT_SECONDARY));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut rule.symbol_filter)
                        .desired_width(140.0_f32)
                        .hint_text("전체 (예: BTC, ONDO)"),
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
    actions: &mut AnomalyTabActions,
) {
    let visible = compute_visible_watchlist_indices(
        trackers,
        z_threshold,
        *filter_mode,
        *sort_state,
        search_query,
    );

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD_METALLIC);
        leading_trailing_row(
            ui,
            "watchlist_head",
            200.0_f32,
            |ui| {
                section_heading(ui, "실시간 감시 워치리스트", ACCENT_GOLD);
                status_pill(
                    ui,
                    &format!("{}/{}", visible.len(), trackers.len()),
                    ACCENT_GOLD,
                );
            },
            |ui| {
                ui.label(
                    RichText::new("+비교 · 클릭선택")
                        .size(10.0_f32)
                        .color(TEXT_MUTED),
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
                    .hint_text("종목명·심볼·거래소 검색..."),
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
                (WatchlistFilter::All, "전체"),
                (WatchlistFilter::AnomaliesOnly, "이상치만"),
                (WatchlistFilter::SpotOnly, "Spot"),
                (WatchlistFilter::DexOnly, "DEX"),
            ],
        );

        ui.add_space(6.0_f32);

        if visible.is_empty() {
            ui.add_space(24.0_f32);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("조건에 일치하는 종목이 없습니다.")
                        .strong()
                        .size(12.5_f32)
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(6.0_f32);
                if ui
                    .button("필터 및 검색 초기화")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    *filter_mode = WatchlistFilter::All;
                    search_query.clear();
                }
            });
            return;
        }

        let table_h = (ui.available_height() - 6.0_f32).max(200.0_f32);
        ScrollArea::horizontal()
            .id_salt("watchlist_hscroll")
            .show(ui, |ui| {
                TableBuilder::new(ui)
                    .id_salt("watchlist_table")
                    .striped(true)
                    .sense(Sense::click())
                    .max_scroll_height(table_h)
                    .min_scrolled_height(table_h)
                    .column(Column::initial(142.0_f32).at_least(112.0_f32))
                    .column(Column::initial(80.0_f32).at_least(68.0_f32))
                    .column(Column::initial(84.0_f32).at_least(78.0_f32))
                    .column(Column::remainder().at_least(68.0_f32))
                    .header(24.0_f32, |mut header| {
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "종목 (비교+)",
                                sort_state.col == WatchlistSortCol::Symbol,
                                sort_state.desc,
                            ) {
                                sort_state.toggle(WatchlistSortCol::Symbol);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "현재가",
                                sort_state.col == WatchlistSortCol::Price,
                                sort_state.desc,
                            ) {
                                sort_state.toggle(WatchlistSortCol::Price);
                            }
                        });
                        header.col(|ui| {
                            if sortable_header(
                                ui,
                                "변동 강도",
                                sort_state.col == WatchlistSortCol::MaxAbsZ,
                                sort_state.desc,
                            ) {
                                sort_state.toggle(WatchlistSortCol::MaxAbsZ);
                            }
                        });
                        header.col(|ui| {
                            ui.label(
                                RichText::new("상태")
                                    .size(11.5_f32)
                                    .strong()
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    })
                    .body(|mut body| {
                        for &idx in &visible {
                            let tr = &trackers[idx];
                            let is_sel = idx == *selected_idx;
                            let is_anom = tr.latest_max_abs_z >= z_threshold;
                            let (dom_chan, dom_z) = tr.dominant_channel_and_z();
                            let is_dex = !tr.source.contains("Spot");
                            let ckey = tracker_comparison_key(tr);
                            let in_cmp = compared_keys.contains(&ckey);

                            body.row(31.0_f32, |mut row| {
                                row.set_selected(is_sel);

                                row.col(|ui| {
                                    ui.horizontal(|ui| {
                                        let cmp_btn = ui
                                            .small_button(
                                                RichText::new(if in_cmp { "✓" } else { "+" })
                                                    .size(10.0_f32)
                                                    .strong()
                                                    .color(if in_cmp {
                                                        ACCENT_GOLD
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text("다중 비교 차트에 이 종목 추가/제거");
                                        if cmp_btn.clicked() {
                                            toggle_compared_key(compared_keys, &ckey);
                                            actions.comparison_changed = true;
                                        }

                                        let label = if is_sel {
                                            RichText::new(&tr.symbol)
                                                .strong()
                                                .color(TEXT_GOLD_STRONG)
                                        } else {
                                            RichText::new(&tr.symbol).strong().color(TEXT_PRIMARY)
                                        };
                                        if ui.selectable_label(is_sel, label).clicked() {
                                            *selected_idx = idx;
                                        }
                                        if is_dex {
                                            ui.label(
                                                RichText::new("DEX")
                                                    .size(9.5_f32)
                                                    .strong()
                                                    .color(ACCENT_VIOLET),
                                            );
                                        }
                                    });
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(format_price(tr.latest_price))
                                            .monospace()
                                            .size(11.5_f32),
                                    );
                                });
                                row.col(|ui| {
                                    let detail = format!(
                                        "지배 채널: {} ({:+.2}σ / 임계 ±{:.1}σ)\n• Welford 로그거래량 Z: {:+.2}σ\n• Rolling 로그거래량 Z: {:+.2}σ\n• Welford 로그수익률 Z: {:+.2}σ\n• Rolling 로그수익률 Z: {:+.2}σ",
                                        dom_chan.label_ko(),
                                        dom_z,
                                        z_threshold,
                                        tr.latest_welford_vol_z,
                                        tr.latest_rolling_vol_z,
                                        tr.latest_welford_price_z,
                                        tr.latest_rolling_price_z
                                    );
                                    zscore_meter(ui, dom_z, z_threshold, &detail);
                                });
                                row.col(|ui| {
                                    if is_anom {
                                        status_pill(ui, &format!("{dom_z:+.1}σ"), ACCENT_CRIMSON);
                                    } else if tr.volume_welford.count() < 5 {
                                        status_pill(ui, "수집중", TEXT_MUTED);
                                    } else if tr.latest_max_abs_z >= z_threshold * 0.72 {
                                        status_pill(ui, &format!("{dom_z:+.1}σ"), ACCENT_AMBER);
                                    } else {
                                        status_pill(ui, "정상", ACCENT_EMERALD);
                                    }
                                });

                                let row_resp = row
                                    .response()
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "{} ({})\n24h 거래량: {} · 24h 변동: {:+.2}%\n지배 신호: {} ({:+.2}σ)",
                                        tr.name,
                                        tr.source,
                                        format_usd_compact(tr.latest_volume),
                                        tr.latest_change_24h,
                                        dom_chan.label_ko(),
                                        dom_z
                                    ));
                                if row_resp.clicked() {
                                    *selected_idx = idx;
                                }
                            });
                        }
                    });
            });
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
}

/// Charts never shrink below this; short windows scroll the inspector instead.
const MIN_CHART_HEIGHT: f32 = 170.0;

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
    } = input;

    let tr = &trackers[*selected_idx];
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
            "현재 {}개의 초기 실시간 샘플을 수집 중입니다. 5개 이상 누적되면 4채널 이상치 판정이 시작됩니다.",
            tr.volume_welford.count()
        )
    } else if vol_breach && price_breach {
        format!(
            "거래량·수익률 동시 급변 포착: 거래량 평균({}) 대비 {:.2}배({:+.2}σ), 틱 수익률 {:+.1}bps({:+.2}σ)로 임계치(±{:.1}σ) 돌파.",
            format_usd_compact(tr.volume_welford.mean()),
            vol_ratio,
            dom_vol_z,
            tr.latest_log_return_bps,
            dom_price_z,
            *z_threshold
        )
    } else if price_breach {
        format!(
            "수익률 이상치 포착: 현재가({}) 틱 수익률 {:+.1}bps가 {} {:+.2}σ로 임계치(±{:.1}σ)를 돌파했습니다.",
            format_price(tr.latest_price),
            tr.latest_log_return_bps,
            dom_chan.label_ko(),
            dom_z,
            *z_threshold,
        )
    } else if vol_breach {
        format!(
            "거래량 이상 급변 포착: 현재 거래량({})이 평균({}) 대비 {:.2}배이며, {} {:+.2}σ로 임계치(±{:.1}σ)를 돌파했습니다.",
            format_usd_compact(tr.latest_volume),
            format_usd_compact(tr.volume_welford.mean()),
            vol_ratio,
            dom_chan.label_ko(),
            dom_z,
            *z_threshold
        )
    } else {
        format!(
            "정상 흐름 유지: 거래량({})은 평균의 {:.2}배({:+.2}σ), 틱 수익률 {:+.1}bps({:+.2}σ)로 안정 범위입니다.",
            format_usd_compact(tr.latest_volume),
            vol_ratio,
            dom_vol_z,
            tr.latest_log_return_bps,
            dom_price_z
        )
    };

    card_frame().show(ui, |ui| {
        accent_bar(
            ui,
            if is_anom {
                ACCENT_CRIMSON
            } else {
                ACCENT_GOLD_METALLIC
            },
        );
        leading_trailing_row(ui, "inspector_head", 260.0_f32, |ui| {
            ui.label(
                RichText::new(format!("{} · {}", tr.symbol, tr.name))
                    .strong()
                    .size(17.0_f32)
                    .color(TEXT_PRIMARY),
            );
            status_pill(
                ui,
                &tr.source,
                if tr.source.contains("DEX") {
                    ACCENT_VIOLET
                } else {
                    ACCENT_GOLD
                },
            );
            status_pill(
                ui,
                if is_anom {
                    "이상치 구간"
                } else if tr.volume_welford.count() < 5 {
                    "수집 중"
                } else if tr.latest_max_abs_z >= *z_threshold * 0.72 {
                    "주의 관찰"
                } else {
                    "정상 구간"
                },
                if is_anom {
                    ACCENT_CRIMSON
                } else if tr.volume_welford.count() < 5 {
                    TEXT_MUTED
                } else if tr.latest_max_abs_z >= *z_threshold * 0.72 {
                    ACCENT_AMBER
                } else {
                    ACCENT_EMERALD
                },
            );
            if let Some(last_pt) = tr.plot_history.back() {
                ui.label(
                    RichText::new(format!(
                        "갱신 {} UTC",
                        format_timestamp_hms(&last_pt.timestamp_utc)
                    ))
                    .monospace()
                    .size(11.0_f32)
                    .color(TEXT_MUTED),
                );
            }
        }, |ui| {
            if tr.latest_change_24h.abs() > 1e-6 {
                status_pill(
                    ui,
                    &format!("24h {:+.2}%", tr.latest_change_24h),
                    if tr.latest_change_24h >= 0.0 {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_CRIMSON
                    },
                );
            }
            ui.label(
                RichText::new(format_price(tr.latest_price))
                    .monospace()
                    .strong()
                    .size(18.0_f32)
                    .color(TEXT_GOLD_STRONG),
            );
        });
        ui.add_space(3.0_f32);
        ui.label(
            RichText::new(diagnosis).size(11.8_f32).color(if is_anom {
                ACCENT_CRIMSON
            } else if tr.latest_max_abs_z >= *z_threshold * 0.72 {
                ACCENT_AMBER
            } else {
                TEXT_SECONDARY
            }),
        );
    });

    ui.add_space(8.0_f32);

    plain_columns(ui, 3, |cols| {
        kpi_card(
            &mut cols[0],
            "로그거래량 Z-Score (누적 / 이동)",
            &format!("{dom_vol_z:+.2}σ  ({vol_ratio:.2}x)"),
            &format!(
                "Welford {:+.2}σ · 최근({}틱) {:+.2}σ · MAD {:+.2}σ",
                tr.latest_welford_vol_z,
                *rolling_window,
                tr.latest_rolling_vol_z,
                tr.latest_robust_vol_z
            ),
            &format!(
                "현재 {} · 누적평균 {} (Winsorized)",
                format_usd_compact(tr.latest_volume),
                format_usd_compact(tr.volume_welford.mean())
            ),
            z_color(dom_vol_z, *z_threshold),
        );
        kpi_card(
            &mut cols[1],
            "로그수익률 Z-Score (추세 중립)",
            &format!(
                "{dom_price_z:+.2}σ  ({:+.1} bps)",
                tr.latest_log_return_bps
            ),
            &format!(
                "Welford {:+.2}σ · 최근({}틱) {:+.2}σ · MAD {:+.2}σ",
                tr.latest_welford_price_z,
                *rolling_window,
                tr.latest_rolling_price_z,
                tr.latest_robust_price_z
            ),
            &format!(
                "평균가 {} ± σ {} ({price_pct_vs_mean:+.2}%)",
                format_price(price_mean),
                format_price(tr.price_welford.std_dev())
            ),
            z_color(dom_price_z, *z_threshold),
        );
        kpi_card(
            &mut cols[2],
            "지배 신호 & 관측 이력 (웜스타트)",
            &format!("{dom_z:+.2}σ"),
            &format!("지배 채널: {}", dom_chan.label_ko()),
            &format!(
                "관측 {}틱 (O(1)) · 누적 이상치 {}회",
                tr.volume_welford.count(),
                tr.anomaly_count
            ),
            z_color(dom_z, *z_threshold),
        );
    });

    ui.add_space(8.0_f32);

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD_METALLIC);
        ui.horizontal_wrapped(|ui| {
            if segmented_control(
                ui,
                chart_view,
                &[
                    (AnomalyChartView::Dual, "개별 듀얼"),
                    (AnomalyChartView::MultiAssetZScore, "다중 Z-Score 비교"),
                    (AnomalyChartView::MultiRelativePricePct, "상대 수익률(%) 비교"),
                    (AnomalyChartView::MultiVolumeRatio, "거래량 배수(x) 비교"),
                    (AnomalyChartView::CrossSectionalQuadrant, "전 종목 4분면 맵"),
                    (AnomalyChartView::SingleFocus, "단일 확대"),
                ],
            ) {
                actions.comparison_changed = true;
            }

            ui.separator();
            ui.label(RichText::new("임계").size(11.0_f32).color(TEXT_SECONDARY));
            ensure_room_in_row(ui, slider_room(ui));
            ui.add(
                egui::Slider::new(z_threshold, 1.5..=5.0)
                    .step_by(0.1)
                    .fixed_decimals(1)
                    .suffix("σ"),
            );

            let mut win_i32 = *rolling_window as i32;
            ui.label(RichText::new("윈도우").size(11.0_f32).color(TEXT_SECONDARY));
            ensure_room_in_row(ui, slider_room(ui));
            if ui
                .add(egui::Slider::new(&mut win_i32, 5..=60).suffix("틱"))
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
                    .button(RichText::new("초기화 확인").strong().color(ACCENT_CRIMSON))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.data_mut(|d| d.remove::<Instant>(confirm_id));
                    actions.reset_stats = true;
                }
            } else if ui
                .button("통계 초기화")
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("누적 통계를 초기화합니다 (2회 클릭 시 실행)")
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
                let tr_sel = &trackers[*selected_idx];
                let h = ((avail_h - 36.0_f32) * 0.5_f32).max(MIN_CHART_HEIGHT);
                render_zscore_plot(ui, tr_sel, *z_threshold, h, axis_link_id);
                ui.add_space(6.0_f32);
                render_volume_band_plot(ui, tr_sel, *z_threshold, h, axis_link_id);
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
                    .unwrap_or(SingleFocusKind::ZScore);
                ui.horizontal(|ui| {
                    if segmented_control(
                        ui,
                        &mut kind,
                        &[
                            (SingleFocusKind::ZScore, "4채널 Z-Score 확대"),
                            (SingleFocusKind::VolumeBand, "24h 거래량 밴드 확대"),
                        ],
                    ) {
                        ui.data_mut(|d| d.insert_temp(focus_id, kind));
                    }
                });
                let tr_sel = &trackers[*selected_idx];
                let plot_h = (avail_h - 46.0_f32).max(150.0_f32);
                match kind {
                    SingleFocusKind::ZScore => {
                        render_zscore_plot(ui, tr_sel, *z_threshold, plot_h, axis_link_id);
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
    ui.horizontal_wrapped(|ui| {
        if chart_view == AnomalyChartView::MultiAssetZScore
            && segmented_control(
                ui,
                multi_z_metric,
                &[
                    (MultiZMetric::DominantSignedZ, "지배 Z"),
                    (MultiZMetric::LogReturnPriceZ, "수익률 Z"),
                    (MultiZMetric::LogVolumeZ, "거래량 Z"),
                    (MultiZMetric::RobustMadZ, "실시간 MAD Z"),
                ],
            )
        {
            actions.comparison_changed = true;
        }

        if ui
            .small_button("이상치 Top 4")
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("현재 |Z| 변동 강도가 가장 큰 상위 4개 종목을 한 차트에 올립니다")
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
            .small_button("메이저 Top 4")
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
            .on_hover_text("주요 현물(Spot) 종목과 온체인 DEX 풀을 한 차트에서 직접 비교합니다")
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
            .small_button("상위 8개")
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
                RichText::new("선택 종목 자동 포함")
                    .size(11.0_f32)
                    .color(TEXT_SECONDARY),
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
            RichText::new("비교 종목:")
                .size(11.0_f32)
                .strong()
                .color(TEXT_MUTED),
        );
        for (idx, tr) in trackers.iter().enumerate() {
            let key = tracker_comparison_key(tr);
            let pos_in_active = active_indices.iter().position(|&i| i == idx);
            let is_active = pos_in_active.is_some();
            let series_col = pos_in_active
                .map(|p| COMPARISON_PALETTE[p % COMPARISON_PALETTE.len()])
                .unwrap_or(TEXT_MUTED);

            let fill = if is_active {
                Color32::from_rgba_unmultiplied(
                    series_col.r(),
                    series_col.g(),
                    series_col.b(),
                    30,
                )
            } else {
                BG_CARD
            };
            let stroke = if is_active {
                Stroke::new(1.3_f32, series_col)
            } else {
                Stroke::new(1.0_f32, BORDER_SUBTLE)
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
                            .color(if is_active { series_col } else { TEXT_SECONDARY }),
                    );
                })
                .response;

            if resp
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "{} ({}) 비교 선 표시/숨김 전환",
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
        MultiZMetric::RobustMadZ => pt.rolling_price_z * 0.5 + pt.rolling_vol_z * 0.5,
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
    let metric_title = match metric {
        MultiZMetric::DominantSignedZ => "다중 종목 지배 Z-Score 동시 비교",
        MultiZMetric::LogReturnPriceZ => "다중 종목 로그수익률 Z-Score 비교",
        MultiZMetric::LogVolumeZ => "다중 종목 로그거래량 Z-Score 비교",
        MultiZMetric::RobustMadZ => "다중 종목 복합 변동성 Z 비교",
    };
    let active = resolve_compared_tracker_indices(trackers, selected_idx, compared_keys, pin_selected);

    ui.horizontal(|ui| {
        section_heading(ui, metric_title, ACCENT_GOLD);
        ui.label(
            RichText::new(format!(
                "{}개 종목 단일 차트 오버레이 · 기준 임계선 ±{z_threshold:.1}σ (범례 클릭으로 개별 선 토글)",
                active.len()
            ))
            .size(11.0_f32)
            .color(TEXT_MUTED),
        );
    });

    let time_map_axis = build_global_tick_time_lookup(trackers);
    let time_map_hover = time_map_axis.clone();

    Plot::new("multi_asset_zscore_comparison_plot")
        .height(height.max(150.0_f32))
        .legend(Legend::default())
        .y_axis_label("Z-Score (σ)")
        .x_axis_label("시간 흐름 (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 {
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
                    .name(format!("상한 경보 (+{z_threshold:.1}σ)"))
                    .color(ACCENT_CRIMSON)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(-z_threshold)
                    .name(format!("하한 경보 (-{z_threshold:.1}σ)"))
                    .color(ACCENT_CRIMSON)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(0.0)
                    .color(BORDER_STRONG)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );

            for (rank, &idx) in active.iter().enumerate() {
                let tr = &trackers[idx];
                let col = COMPARISON_PALETTE[rank % COMPARISON_PALETTE.len()];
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
    let active = resolve_compared_tracker_indices(trackers, selected_idx, compared_keys, pin_selected);
    ui.horizontal(|ui| {
        section_heading(
            ui,
            "다중 종목 상대 수익률 (%) 동시 비교 (시작 시점 = 0.00%)",
            ACCENT_CYAN,
        );
        ui.label(
            RichText::new("가격대가 다른 종목(BTC · ETH · 알트 · DEX 풀)의 상대 강도와 디커플링을 한 차트에서 비교합니다")
                .size(11.0_f32)
                .color(TEXT_MUTED),
        );
    });

    let time_map_axis = build_global_tick_time_lookup(trackers);
    let time_map_hover = time_map_axis.clone();

    Plot::new("multi_asset_relative_return_plot")
        .height(height.max(150.0_f32))
        .legend(Legend::default())
        .y_axis_label("누적 상대 수익률 (%)")
        .x_axis_label("시간 흐름 (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 {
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
                format!("{time_str}\n상대 변화율: {:+.3}%", pt.y)
            } else {
                format!("{name}\n{time_str}\n상대 변화율: {:+.3}%", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(0.0)
                    .name("기준선 (0.00%)")
                    .color(BORDER_STRONG)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );

            for (rank, &idx) in active.iter().enumerate() {
                let tr = &trackers[idx];
                let Some(base_price) = tr.plot_history.front().map(|p| p.price_usd).filter(|&p| p > 1e-12) else {
                    continue;
                };
                let col = COMPARISON_PALETTE[rank % COMPARISON_PALETTE.len()];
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
    let active = resolve_compared_tracker_indices(trackers, selected_idx, compared_keys, pin_selected);
    ui.horizontal(|ui| {
        section_heading(
            ui,
            "다중 종목 거래량 급증 배수 (x배) 동시 비교",
            ACCENT_EMERALD,
        );
        ui.label(
            RichText::new("각 종목의 누적 평균 거래량 대비 현재 거래량 배수(1.00x = 평소 수준)를 단일 축에서 비교합니다")
                .size(11.0_f32)
                .color(TEXT_MUTED),
        );
    });

    let time_map_axis = build_global_tick_time_lookup(trackers);
    let time_map_hover = time_map_axis.clone();

    Plot::new("multi_asset_volume_ratio_plot")
        .height(height.max(150.0_f32))
        .legend(Legend::default())
        .y_axis_label("평균 대비 거래량 배수 (x)")
        .x_axis_label("시간 흐름 (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 {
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
                format!("{time_str}\n평균 대비: {:.2}x", pt.y)
            } else {
                format!("{name}\n{time_str}\n평균 대비: {:.2}x", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.hline(
                HLine::new(1.0)
                    .name("평소 평균 (1.00x)")
                    .color(BORDER_STRONG)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );

            for (rank, &idx) in active.iter().enumerate() {
                let tr = &trackers[idx];
                let col = COMPARISON_PALETTE[rank % COMPARISON_PALETTE.len()];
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
    ui.horizontal(|ui| {
        section_heading(
            ui,
            "전 종목 실시간 4분면 이상치 맵 (X: 거래량 Z × Y: 수익률 Z)",
            ACCENT_VIOLET,
        );
        ui.label(
            RichText::new("우상단=거래량 동반 급등 · 우하단=거래량 동반 급락 · 점 클릭 시 해당 종목 선택")
                .size(11.0_f32)
                .color(TEXT_MUTED),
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
    }

    let mut metas = Vec::with_capacity(trackers.len());
    for (idx, tr) in trackers.iter().enumerate() {
        metas.push(QuadMeta {
            idx,
            x: tr.dominant_volume_z(),
            y: tr.dominant_price_z(),
            symbol: tr.symbol.clone(),
            source: tr.source.clone(),
            price_usd: tr.latest_price,
            vol_usd: tr.latest_volume,
        });
    }
    let metas_hover = metas.clone();

    let plot_resp = Plot::new("cross_sectional_quadrant_map")
        .height(height.max(155.0_f32))
        .legend(Legend::default())
        .x_axis_label("로그거래량 Z-Score (σ)")
        .y_axis_label("로그수익률 Z-Score (σ)")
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
                    "{} ({})\n현재가: {}  |  24h 거래량: {}\n거래량 Z: {:+.2}σ  |  수익률 Z: {:+.2}σ",
                    best.symbol,
                    best.source,
                    format_price(best.price_usd),
                    format_usd_compact(best.vol_usd),
                    best.x,
                    best.y
                );
            }
            if name.is_empty() {
                format!("거래량 Z: {:+.2}σ\n수익률 Z: {:+.2}σ", pt.x, pt.y)
            } else {
                format!("{name}\n거래량 Z: {:+.2}σ · 수익률 Z: {:+.2}σ", pt.x, pt.y)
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
                    .name(format!("정상 변동 범위 (±{z_threshold:.1}σ)"))
                    .fill_color(Color32::from_rgba_unmultiplied(13, 124, 82, 18))
                    .stroke(Stroke::new(1.2_f32, ACCENT_EMERALD)),
            );
            plot_ui.hline(
                HLine::new(0.0)
                    .color(BORDER_STRONG)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );
            plot_ui.vline(
                VLine::new(0.0)
                    .color(BORDER_STRONG)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );

            let mut normal_spot = Vec::new();
            let mut normal_dex = Vec::new();
            let mut anomaly_pts = Vec::new();
            let mut selected_pt = Vec::new();

            for m in &metas {
                let is_anom = m.x.abs() >= z_threshold || m.y.abs() >= z_threshold;
                if m.idx == *selected_idx {
                    selected_pt.push([m.x, m.y]);
                } else if is_anom {
                    anomaly_pts.push([m.x, m.y]);
                } else if m.source.contains("Spot") {
                    normal_spot.push([m.x, m.y]);
                } else {
                    normal_dex.push([m.x, m.y]);
                }

                let lbl_col = if m.idx == *selected_idx {
                    TEXT_GOLD_STRONG
                } else if is_anom {
                    ACCENT_CRIMSON
                } else {
                    TEXT_PRIMARY
                };
                plot_ui.text(
                    Text::new(
                        PlotPoint::new(m.x, m.y + 0.16),
                        RichText::new(&m.symbol).size(10.5_f32).strong().color(lbl_col),
                    )
                    .highlight(m.idx == *selected_idx),
                );
            }

            if !normal_spot.is_empty() {
                plot_ui.points(
                    Points::new(normal_spot)
                        .name("CMC Spot (정상)")
                        .radius(5.5_f32)
                        .color(ACCENT_CYAN),
                );
            }
            if !normal_dex.is_empty() {
                plot_ui.points(
                    Points::new(normal_dex)
                        .name("온체인 DEX (정상)")
                        .shape(MarkerShape::Diamond)
                        .radius(6.0_f32)
                        .color(ACCENT_VIOLET),
                );
            }
            if !anomaly_pts.is_empty() {
                plot_ui.points(
                    Points::new(anomaly_pts)
                        .name("임계치 돌파 이상치")
                        .radius(7.2_f32)
                        .color(ACCENT_CRIMSON),
                );
            }
            if !selected_pt.is_empty() {
                plot_ui.points(
                    Points::new(selected_pt)
                        .name("현재 선택 종목")
                        .shape(MarkerShape::Circle)
                        .radius(8.0_f32)
                        .color(ACCENT_GOLD),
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
                if (best.x - pt.x).hypot(best.y - pt.y) < 0.75 {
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

fn render_zscore_plot(
    ui: &mut Ui,
    tr: &AssetAnomalyTracker,
    z_threshold: f64,
    height: f32,
    link_id: Id,
) {
    ui.horizontal(|ui| {
        section_heading(ui, "실시간 4채널 Z-Score 추이", ACCENT_GOLD);
        ui.label(
            RichText::new(format!("기준 임계선 ±{z_threshold:.1}σ"))
                .size(11.0_f32)
                .color(TEXT_MUTED),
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

    let time_map_axis = build_tick_time_lookup(tr);
    let time_map_hover = time_map_axis.clone();

    Plot::new("zscore_series_plot")
        .height(height)
        .legend(Legend::default())
        .link_axis(link_id, [true, false])
        .link_cursor(link_id, [true, false])
        .y_axis_label("Z-Score (σ)")
        .x_axis_label("시간 흐름 (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 {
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
                    .name(format!("상한 경보 (+{z_threshold:.1}σ)"))
                    .color(ACCENT_CRIMSON)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(-z_threshold)
                    .name(format!("하한 경보 (-{z_threshold:.1}σ)"))
                    .color(ACCENT_CRIMSON)
                    .style(LineStyle::Dashed { length: 6.0_f32 }),
            );
            plot_ui.hline(
                HLine::new(0.0)
                    .color(BORDER_STRONG)
                    .style(LineStyle::Dotted { spacing: 4.0_f32 }),
            );
            plot_ui.line(
                Line::new(welford_vol_z)
                    .name("Welford 로그거래량 Z")
                    .color(ACCENT_GOLD)
                    .width(2.3_f32),
            );
            plot_ui.line(
                Line::new(rolling_vol_z)
                    .name("Rolling 로그거래량 Z")
                    .color(ACCENT_CYAN)
                    .width(2.0_f32),
            );
            plot_ui.line(
                Line::new(welford_price_z)
                    .name("Welford 로그수익률 Z")
                    .color(ACCENT_ROSE)
                    .style(LineStyle::Dashed { length: 7.0_f32 })
                    .width(1.7_f32),
            );
            plot_ui.line(
                Line::new(rolling_price_z)
                    .name("Rolling 로그수익률 Z")
                    .color(ACCENT_VIOLET)
                    .width(1.7_f32),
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
    ui.horizontal(|ui| {
        section_heading(ui, "24h 거래량 vs 이동 평균 밴드 ($M)", ACCENT_EMERALD);
        ui.label(
            RichText::new("사파이어 중심선 기준 ±Zσ 이동 밴드 이탈 시 거래량 급변")
                .size(11.0_f32)
                .color(TEXT_MUTED),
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

    Plot::new("volume_band_series_plot")
        .height(height)
        .legend(Legend::default())
        .link_axis(link_id, [true, false])
        .link_cursor(link_id, [true, false])
        .y_axis_label("거래량 ($M)")
        .x_axis_label("시간 흐름 (UTC · Tick)")
        .x_axis_formatter(move |mark, _range| {
            let tick = mark.value.round() as i64;
            if (mark.value - tick as f64).abs() < 0.01 {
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
                format!("{time_str}\n거래량: ${:.2}M", pt.y)
            } else {
                format!("{name}\n{time_str}\n${:.2}M", pt.y)
            }
        })
        .show(ui, |plot_ui| {
            plot_ui.line(
                Line::new(vol_pts)
                    .name("실시간 24h 거래량")
                    .color(ACCENT_EMERALD)
                    .width(2.4_f32),
            );
            plot_ui.line(
                Line::new(rolling_mean_pts)
                    .name("최근 이동 평균 (밴드 중심)")
                    .color(ACCENT_GOLD)
                    .width(1.9_f32),
            );
            plot_ui.line(
                Line::new(welford_mean_pts)
                    .name("장기 누적 평균 (Welford)")
                    .color(TEXT_MUTED)
                    .style(LineStyle::Dotted { spacing: 4.5_f32 })
                    .width(1.4_f32),
            );
            plot_ui.line(
                Line::new(upper_pts)
                    .name(format!("정상 상한 (+{z_threshold:.1}σ)"))
                    .color(ACCENT_CRIMSON)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
            plot_ui.line(
                Line::new(lower_pts)
                    .name(format!("정상 하한 (-{z_threshold:.1}σ)"))
                    .color(ACCENT_CRIMSON)
                    .style(LineStyle::Dashed { length: 5.0_f32 }),
            );
        });
}

fn z_color(z: f64, threshold: f64) -> Color32 {
    let abs = z.abs();
    if abs >= threshold {
        ACCENT_CRIMSON
    } else if abs >= threshold * 0.72 {
        ACCENT_AMBER
    } else {
        ACCENT_EMERALD
    }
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
}
