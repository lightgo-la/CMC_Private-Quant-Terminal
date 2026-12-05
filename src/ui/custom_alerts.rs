//! "사용자 조건 알림" card: user-defined threshold alerts such as "1시간 변동률 ≥ +5%",
//! "가격 ≤ $90,000" or "거래량 평소 대비 +100%", delivered to Telegram / Discord / WhatsApp.

use crate::alerts::{
    matches_symbol_filter, AlertChannelsConfig, CustomAlertRule, CustomComparator, CustomMetric,
    CustomTriggerMode,
};
use crate::stats::online::AssetAnomalyTracker;
use crate::ui::format_price;
use crate::ui::theme::{
    accent_bar, card_frame, channel_toggle_chip, combo_room, ensure_room_in_row, slider_room, gold_action_button, section_heading,
    segmented_control, status_pill, ACCENT_CRIMSON, ACCENT_DISCORD, ACCENT_EMERALD, ACCENT_GOLD,
    ACCENT_TELEGRAM, ACCENT_WHATSAPP, BG_INSET, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{CornerRadius, CursorIcon, Frame, Margin, RichText, Stroke, Ui};

/// Upper bound on rules so a runaway preset click cannot flood the messengers.
pub const MAX_CUSTOM_RULES: usize = 40;

#[derive(Default)]
pub struct CustomAlertActions {
    pub changed: bool,
    /// Rules whose condition was edited or that were deleted: their trigger state is reset.
    pub touched_rule_ids: Vec<u64>,
}

struct Preset {
    label: &'static str,
    metric: CustomMetric,
    comparator: CustomComparator,
    threshold: f64,
}

const PRESETS: [Preset; 4] = [
    Preset {
        label: "+ 1시간 ±5%",
        metric: CustomMetric::Change1hPct,
        comparator: CustomComparator::AbsAtLeast,
        threshold: 5.0,
    },
    Preset {
        label: "+ 24시간 ±10%",
        metric: CustomMetric::Change24hPct,
        comparator: CustomComparator::AbsAtLeast,
        threshold: 10.0,
    },
    Preset {
        label: "+ 거래량 평소 2배",
        metric: CustomMetric::VolumeVsAveragePct,
        comparator: CustomComparator::AtLeast,
        threshold: 100.0,
    },
    Preset {
        label: "+ 가격 돌파",
        metric: CustomMetric::PriceUsd,
        comparator: CustomComparator::AtLeast,
        threshold: 0.0,
    },
];

fn next_rule_id(rules: &[CustomAlertRule]) -> u64 {
    rules.iter().map(|r| r.id).max().unwrap_or(0) + 1
}

fn first_matching_tracker<'a>(
    trackers: &'a [AssetAnomalyTracker],
    filter: &str,
) -> Option<&'a AssetAnomalyTracker> {
    if filter.trim().is_empty() {
        return None;
    }
    trackers
        .iter()
        .find(|t| t.source == "CMC Spot" && matches_symbol_filter(filter, &t.symbol))
        .or_else(|| trackers.iter().find(|t| matches_symbol_filter(filter, &t.symbol)))
}

pub fn render_custom_alerts_card(
    ui: &mut Ui,
    rules: &mut Vec<CustomAlertRule>,
    trackers: &[AssetAnomalyTracker],
    channels: &AlertChannelsConfig,
    default_symbol: &str,
) -> CustomAlertActions {
    let mut actions = CustomAlertActions::default();
    let armed = rules.iter().filter(|r| r.enabled).count();

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_EMERALD);
        ui.horizontal_wrapped(|ui| {
            section_heading(ui, "사용자 조건 알림", ACCENT_EMERALD);
            status_pill(
                ui,
                &format!("활성 {armed} / {}개", rules.len()),
                if armed > 0 { ACCENT_EMERALD } else { TEXT_MUTED },
            );
            ui.label(
                RichText::new("원하는 종목·지표·기준값을 직접 정해 메신저로 받습니다.")
                    .size(11.0_f32)
                    .color(TEXT_SECONDARY),
            );
        });
        ui.add_space(4.0_f32);

        ui.horizontal_wrapped(|ui| {
            let can_add = rules.len() < MAX_CUSTOM_RULES;
            for preset in &PRESETS {
                if ui
                    .add_enabled(can_add, egui::Button::new(RichText::new(preset.label).size(11.5_f32)))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    let mut rule = CustomAlertRule::new(next_rule_id(rules));
                    rule.symbol_filter = default_symbol.to_string();
                    rule.metric = preset.metric;
                    rule.comparator = preset.comparator;
                    rule.threshold = preset.threshold;
                    if preset.metric == CustomMetric::PriceUsd {
                        // Start one percent above the current price so the user just adjusts it.
                        if let Some(tr) = first_matching_tracker(trackers, default_symbol) {
                            rule.threshold = round_sig(tr.latest_price * 1.01);
                        }
                    }
                    rules.push(rule);
                    actions.changed = true;
                }
            }
            if !can_add {
                ui.label(
                    RichText::new(format!("최대 {MAX_CUSTOM_RULES}개까지 만들 수 있습니다."))
                        .size(10.5_f32)
                        .color(ACCENT_CRIMSON),
                );
            }
        });

        if rules.is_empty() {
            ui.add_space(4.0_f32);
            ui.label(
                RichText::new(
                    "아직 조건이 없습니다. 위 버튼으로 추가한 뒤 종목·지표·기준값을 바꾸세요. \
                     예) BTC · 1시간 변동률 |값| ≥ 5% → 5% 이상 오르거나 내리면 알림",
                )
                .size(11.0_f32)
                .color(TEXT_MUTED),
            );
            return;
        }

        ui.add_space(6.0_f32);
        let mut delete_idx: Option<usize> = None;
        for (idx, rule) in rules.iter_mut().enumerate() {
            let before = condition_fingerprint(rule);
            let row_changed = render_rule_row(ui, rule, trackers, channels, &mut delete_idx, idx);
            if row_changed {
                actions.changed = true;
                if condition_fingerprint(rule) != before {
                    actions.touched_rule_ids.push(rule.id);
                }
            }
            ui.add_space(5.0_f32);
        }
        if let Some(i) = delete_idx {
            actions.touched_rule_ids.push(rules[i].id);
            rules.remove(i);
            actions.changed = true;
        }
    });

    actions
}

/// Fields whose change should re-arm an edge-triggered rule.
fn condition_fingerprint(r: &CustomAlertRule) -> String {
    format!(
        "{}|{}|{:?}|{:?}|{}|{}|{:?}",
        r.enabled, r.symbol_filter, r.metric, r.comparator, r.threshold, r.reference_price, r.trigger
    )
}

fn round_sig(v: f64) -> f64 {
    if !(v.is_finite() && v > 0.0) {
        return 0.0;
    }
    let mag = 10f64.powi(v.log10().floor() as i32 - 3);
    (v / mag).round() * mag
}

fn render_rule_row(
    ui: &mut Ui,
    rule: &mut CustomAlertRule,
    trackers: &[AssetAnomalyTracker],
    channels: &AlertChannelsConfig,
    delete_idx: &mut Option<usize>,
    idx: usize,
) -> bool {
    let mut changed = false;
    let matched: Vec<(&AssetAnomalyTracker, f64)> = trackers
        .iter()
        .filter_map(|t| {
            let mut probe = rule.clone();
            probe.enabled = true;
            probe.matched_value(t).map(|v| (t, v))
        })
        .collect();

    Frame::NONE
        .fill(BG_INSET)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut rule.enabled, "사용").changed();
                ui.label(RichText::new("종목").size(11.5_f32).color(TEXT_SECONDARY));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut rule.symbol_filter)
                            .desired_width(110.0_f32)
                            .hint_text("BTC, ETH (비우면 전체)"),
                    )
                    .changed();

                ui.label(RichText::new("지표").size(11.5_f32).color(TEXT_SECONDARY));
                ensure_room_in_row(ui, combo_room(ui));
                egui::ComboBox::from_id_salt(("custom_metric", rule.id))
                    .selected_text(rule.metric.label_ko())
                    .width(150.0_f32)
                    .show_ui(ui, |ui| {
                        for m in CustomMetric::ALL {
                            changed |= ui.selectable_value(&mut rule.metric, m, m.label_ko()).changed();
                        }
                    });

                ensure_room_in_row(ui, combo_room(ui));
                egui::ComboBox::from_id_salt(("custom_cmp", rule.id))
                    .selected_text(rule.comparator.label_ko())
                    .width(118.0_f32)
                    .show_ui(ui, |ui| {
                        for c in [
                            CustomComparator::AtLeast,
                            CustomComparator::AtMost,
                            CustomComparator::AbsAtLeast,
                        ] {
                            changed |= ui.selectable_value(&mut rule.comparator, c, c.label_ko()).changed();
                        }
                    });

                let speed = match rule.metric {
                    CustomMetric::PriceUsd | CustomMetric::Volume24hUsd => {
                        (rule.threshold.abs() * 0.001).max(0.0001)
                    }
                    CustomMetric::ZScore => 0.05,
                    _ => 0.1,
                };
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut rule.threshold)
                            .speed(speed)
                            .max_decimals(6)
                            .suffix(format!(" {}", rule.metric.unit())),
                    )
                    .on_hover_text("드래그하거나 더블클릭해 직접 입력")
                    .changed();

                ui.separator();
                if ui
                    .small_button(RichText::new("삭제").color(ACCENT_CRIMSON))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    *delete_idx = Some(idx);
                }
            });

            if rule.metric == CustomMetric::ChangeFromReferencePct {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("기준가").size(11.5_f32).color(TEXT_SECONDARY));
                    let ref_speed = (rule.reference_price.abs() * 0.001).max(0.0001);
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut rule.reference_price)
                                .speed(ref_speed)
                                .max_decimals(6)
                                .prefix("$"),
                        )
                        .changed();
                    if let Some(tr) = first_matching_tracker(trackers, &rule.symbol_filter) {
                        if gold_action_button(
                            ui,
                            &format!("{} 현재가로 ({})", tr.symbol, format_price(tr.latest_price)),
                            false,
                        ) {
                            rule.reference_price = tr.latest_price;
                            changed = true;
                        }
                    }
                    if rule.reference_price <= 0.0 {
                        ui.label(
                            RichText::new("기준가를 정해야 동작합니다 (예: 매수가)")
                                .size(10.5_f32)
                                .color(ACCENT_CRIMSON),
                        );
                    }
                });
            }

            ui.horizontal_wrapped(|ui| {
                changed |= segmented_control(
                    ui,
                    &mut rule.trigger,
                    &[
                        (CustomTriggerMode::OnCross, "돌파 시 1회"),
                        (CustomTriggerMode::WhileTrue, "유지 중 반복"),
                    ],
                );
                let mut cd = rule.cooldown_secs as i32;
                ui.label(RichText::new("쿨다운").size(11.5_f32).color(TEXT_SECONDARY));
                ensure_room_in_row(ui, slider_room(ui));
                if ui
                    .add(egui::Slider::new(&mut cd, 30..=86_400).logarithmic(true).suffix("초"))
                    .changed()
                {
                    rule.cooldown_secs = cd.max(30) as u64;
                    changed = true;
                }
                changed |= channel_toggle_chip(
                    ui,
                    &mut rule.use_telegram,
                    "TG",
                    channels.telegram.is_ready(),
                    ACCENT_TELEGRAM,
                );
                changed |= channel_toggle_chip(
                    ui,
                    &mut rule.use_discord,
                    "DC",
                    channels.discord.is_ready(),
                    ACCENT_DISCORD,
                );
                changed |= channel_toggle_chip(
                    ui,
                    &mut rule.use_whatsapp,
                    "WA",
                    channels.whatsapp.is_ready(),
                    ACCENT_WHATSAPP,
                );
                ui.label(RichText::new("이름").size(11.5_f32).color(TEXT_SECONDARY));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut rule.name)
                            .desired_width(110.0_f32)
                            .hint_text("선택 (예: 손절선)"),
                    )
                    .changed();
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(rule.describe()).size(11.0_f32).strong().color(TEXT_PRIMARY));
                if matched.is_empty() {
                    let preview = first_matching_tracker(trackers, &rule.symbol_filter)
                        .and_then(|t| {
                            rule.metric
                                .value_of(t, rule.reference_price)
                                .map(|v| format!("{} 현재 {}", t.symbol, rule.metric.format_value(v)))
                        })
                        .unwrap_or_else(|| "현재 값 없음 (수신 대기 또는 기준 미설정)".into());
                    status_pill(ui, &format!("미충족 · {preview}"), ACCENT_GOLD);
                } else {
                    let shown: Vec<String> = matched
                        .iter()
                        .take(3)
                        .map(|(t, v)| format!("{} {}", t.symbol, rule.metric.format_value(*v)))
                        .collect();
                    let more = if matched.len() > 3 {
                        format!(" 외 {}", matched.len() - 3)
                    } else {
                        String::new()
                    };
                    status_pill(
                        ui,
                        &format!("지금 충족 · {}{more}", shown.join(", ")),
                        ACCENT_CRIMSON,
                    );
                }
                if rule.symbol_filter.trim().is_empty() && rule.metric == CustomMetric::PriceUsd {
                    ui.label(
                        RichText::new("가격 조건은 종목을 지정하세요 (전체 종목에 같은 가격은 의미가 없음)")
                            .size(10.5_f32)
                            .color(ACCENT_CRIMSON),
                    );
                }
            });
        });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_sig_keeps_four_significant_digits() {
        assert_eq!(round_sig(96_960.0), 96_960.0);
        assert_eq!(round_sig(96_963.7), 96_960.0);
        assert!((round_sig(1.23456) - 1.235).abs() < 1e-12);
        assert_eq!(round_sig(0.0), 0.0);
    }

    #[test]
    fn next_id_is_unique() {
        let rules = vec![CustomAlertRule::new(3), CustomAlertRule::new(7)];
        assert_eq!(next_rule_id(&rules), 8);
        assert_eq!(next_rule_id(&[]), 1);
    }
}
