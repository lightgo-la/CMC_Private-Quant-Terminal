//! Custom condition alerts card: user-defined threshold alerts such as "1h Change >= +5%",
//! "Last Price <= $90,000", or "Volume vs Avg +100%", delivered to Telegram / Discord / WhatsApp.

use crate::alerts::{
    matches_symbol_filter, AlertChannelsConfig, CustomAlertRule, CustomComparator, CustomMetric,
    CustomTriggerMode,
};
use crate::stats::online::AssetAnomalyTracker;
use crate::ui::format_price;
use crate::ui::theme::{
    accent_bar, card_frame_in, channel_toggle_chip, combo_room, ensure_room_in_row,
    gold_action_button, palette, section_heading, segmented_control, slider_room, status_pill,
    ACCENT_DISCORD, ACCENT_TELEGRAM, ACCENT_WHATSAPP,
};
use egui::{CornerRadius, CursorIcon, Frame, Margin, ProgressBar, RichText, Stroke, Ui};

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
        label: "+ 1h ±5%",
        metric: CustomMetric::Change1hPct,
        comparator: CustomComparator::AbsAtLeast,
        threshold: 5.0,
    },
    Preset {
        label: "+ 24h ±10%",
        metric: CustomMetric::Change24hPct,
        comparator: CustomComparator::AbsAtLeast,
        threshold: 10.0,
    },
    Preset {
        label: "+ Vol 2x Avg",
        metric: CustomMetric::VolumeVsAveragePct,
        comparator: CustomComparator::AtLeast,
        threshold: 100.0,
    },
    Preset {
        label: "+ Price Cross",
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
    let pal = palette(ui);
    let mut actions = CustomAlertActions::default();
    let armed = rules.iter().filter(|r| r.enabled).count();

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_emerald);
        ui.horizontal_wrapped(|ui| {
            section_heading(ui, "Custom Condition Alerts (Synced to Chart Guide Lines)", pal.accent_emerald);
            status_pill(
                ui,
                &format!("Active {armed} / {}", rules.len()),
                if armed > 0 {
                    pal.accent_emerald
                } else {
                    pal.text_muted
                },
            );
            ui.label(
                RichText::new("Define asset, metric, and threshold rules to push alerts and overlay target lines on Tab 01 charts.")
                    .size(11.0_f32)
                    .color(pal.text_secondary),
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
                    RichText::new(format!("Maximum of {MAX_CUSTOM_RULES} rules reached."))
                        .size(10.5_f32)
                        .color(pal.accent_crimson),
                );
            }
        });

        if rules.is_empty() {
            ui.add_space(4.0_f32);
            ui.label(
                RichText::new(
                    "No custom rules yet. Use a preset button above, then customize the asset, metric, and threshold — \
                     e.g. BTC · 1h Change |val| ≥ 5% alerts on any ±5% move.",
                )
                .size(11.0_f32)
                .color(pal.text_muted),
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

/// Computes `[0.0..=1.0]` proximity toward `rule.threshold` plus a short remaining-gap note.
pub fn compute_rule_proximity(rule: &CustomAlertRule, value: f64) -> Option<(f32, String)> {
    let thr = rule.threshold;
    if !value.is_finite() || !thr.is_finite() {
        return None;
    }
    if rule.comparator.holds(value, thr) {
        return Some((1.0, "Target Met".into()));
    }
    match rule.comparator {
        CustomComparator::AbsAtLeast => {
            let denom = thr.abs();
            if denom <= 1e-12 {
                return None;
            }
            let frac = (value.abs() / denom).clamp(0.0, 0.99) as f32;
            let rem = denom - value.abs();
            Some((frac, format!("Gap {:.2}{}", rem, rule.metric.unit())))
        }
        CustomComparator::AtLeast => {
            if matches!(rule.metric, CustomMetric::PriceUsd | CustomMetric::Volume24hUsd) {
                if thr <= 0.0 || value <= 0.0 {
                    return None;
                }
                let rel_gap = ((thr - value) / thr).max(0.0);
                // 10% away -> 0%, at target -> 100%
                let frac = (1.0 - rel_gap / 0.10).clamp(0.05, 0.99) as f32;
                let pct_needed = ((thr / value) - 1.0) * 100.0;
                Some((frac, format!("+{pct_needed:.2}% to cross")))
            } else if thr > 1e-12 {
                let frac = (value.max(0.0) / thr).clamp(0.0, 0.99) as f32;
                Some((frac, format!("Gap {:+.2}{}", thr - value, rule.metric.unit())))
            } else {
                None
            }
        }
        CustomComparator::AtMost => {
            if matches!(rule.metric, CustomMetric::PriceUsd | CustomMetric::Volume24hUsd) {
                if thr <= 0.0 || value <= 0.0 {
                    return None;
                }
                let rel_gap = ((value - thr) / value).max(0.0);
                let frac = (1.0 - rel_gap / 0.10).clamp(0.05, 0.99) as f32;
                let pct_needed = ((thr / value) - 1.0) * 100.0;
                Some((frac, format!("{pct_needed:.2}% to cross")))
            } else if thr < -1e-12 {
                let frac = (value.min(0.0).abs() / thr.abs()).clamp(0.0, 0.99) as f32;
                Some((frac, format!("Gap {:.2}{}", thr - value, rule.metric.unit())))
            } else {
                None
            }
        }
    }
}

fn render_rule_row(
    ui: &mut Ui,
    rule: &mut CustomAlertRule,
    trackers: &[AssetAnomalyTracker],
    channels: &AlertChannelsConfig,
    delete_idx: &mut Option<usize>,
    idx: usize,
) -> bool {
    let pal = palette(ui);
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
        .fill(pal.bg_inset)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut rule.enabled, "On").changed();
                ui.label(RichText::new("Symbol").size(11.5_f32).color(pal.text_secondary));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut rule.symbol_filter)
                            .desired_width(110.0_f32)
                            .hint_text("BTC, ETH (blank = all)"),
                    )
                    .changed();

                ui.label(RichText::new("Metric").size(11.5_f32).color(pal.text_secondary));
                ensure_room_in_row(ui, combo_room(ui));
                egui::ComboBox::from_id_salt(("custom_metric", rule.id))
                    .selected_text(rule.metric.label())
                    .width(150.0_f32)
                    .show_ui(ui, |ui| {
                        for m in CustomMetric::ALL {
                            changed |= ui.selectable_value(&mut rule.metric, m, m.label()).changed();
                        }
                    });

                ensure_room_in_row(ui, combo_room(ui));
                egui::ComboBox::from_id_salt(("custom_cmp", rule.id))
                    .selected_text(rule.comparator.label())
                    .width(122.0_f32)
                    .show_ui(ui, |ui| {
                        for c in [
                            CustomComparator::AtLeast,
                            CustomComparator::AtMost,
                            CustomComparator::AbsAtLeast,
                        ] {
                            changed |= ui.selectable_value(&mut rule.comparator, c, c.label()).changed();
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
                    .on_hover_text("Drag or double-click to enter an exact value")
                    .changed();

                ui.separator();
                if ui
                    .small_button(RichText::new("Delete").color(pal.accent_crimson))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    *delete_idx = Some(idx);
                }
            });

            if rule.metric == CustomMetric::ChangeFromReferencePct {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Ref Price").size(11.5_f32).color(pal.text_secondary));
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
                            &format!("Use {} Spot ({})", tr.symbol, format_price(tr.latest_price)),
                            false,
                        ) {
                            rule.reference_price = tr.latest_price;
                            changed = true;
                        }
                    }
                    if rule.reference_price <= 0.0 {
                        ui.label(
                            RichText::new("Set a reference price to arm this rule (e.g. entry price)")
                                .size(10.5_f32)
                                .color(pal.accent_crimson),
                        );
                    }
                });
            }

            ui.horizontal_wrapped(|ui| {
                changed |= segmented_control(
                    ui,
                    &mut rule.trigger,
                    &[
                        (CustomTriggerMode::OnCross, "Once on Cross"),
                        (CustomTriggerMode::WhileTrue, "Repeat While Active"),
                    ],
                );
                let mut cd = rule.cooldown_secs as i32;
                ui.label(RichText::new("Cooldown").size(11.5_f32).color(pal.text_secondary));
                ensure_room_in_row(ui, slider_room(ui));
                if ui
                    .add(egui::Slider::new(&mut cd, 30..=86_400).logarithmic(true).suffix("s"))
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
                ui.label(RichText::new("Label").size(11.5_f32).color(pal.text_secondary));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut rule.name)
                            .desired_width(110.0_f32)
                            .hint_text("Optional (e.g. Stop)"),
                    )
                    .changed();
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(rule.describe()).size(11.0_f32).strong().color(pal.text_primary));
                let probe_tr = first_matching_tracker(trackers, &rule.symbol_filter)
                    .or_else(|| trackers.first());
                let cur_val_opt =
                    probe_tr.and_then(|t| rule.metric.value_of(t, rule.reference_price).map(|v| (t, v)));

                if matched.is_empty() {
                    let preview = cur_val_opt
                        .map(|(t, v)| format!("{} now {}", t.symbol, rule.metric.format_value(v)))
                        .unwrap_or_else(|| "No live value yet (awaiting feed or ref price)".into());
                    status_pill(ui, &format!("Pending · {preview}"), pal.accent_gold);
                    if let Some((_, v)) = cur_val_opt {
                        if let Some((prox, gap_note)) = compute_rule_proximity(rule, v) {
                            ensure_room_in_row(ui, 165.0_f32);
                            let bar_col = if prox >= 0.80 {
                                pal.accent_amber
                            } else {
                                pal.accent_cyan
                            };
                            ui.add(
                                ProgressBar::new(prox)
                                    .fill(bar_col)
                                    .desired_width(68.0_f32)
                                    .desired_height(7.5_f32),
                            )
                            .on_hover_text(format!("{:.0}% toward alert threshold ({gap_note})", prox * 100.0));
                            ui.label(
                                RichText::new(format!("{:.0}% ({gap_note})", prox * 100.0))
                                    .monospace()
                                    .size(10.2_f32)
                                    .color(pal.text_muted),
                            );
                        }
                    }
                } else {
                    let shown: Vec<String> = matched
                        .iter()
                        .take(3)
                        .map(|(t, v)| format!("{} {}", t.symbol, rule.metric.format_value(*v)))
                        .collect();
                    let more = if matched.len() > 3 {
                        format!(" +{} more", matched.len() - 3)
                    } else {
                        String::new()
                    };
                    status_pill(
                        ui,
                        &format!("Matched · {}{more}", shown.join(", ")),
                        pal.accent_crimson,
                    );
                }
                if rule.symbol_filter.trim().is_empty() && rule.metric == CustomMetric::PriceUsd {
                    ui.label(
                        RichText::new("Specify a symbol for price rules (a single USD level across all assets is not meaningful)")
                            .size(10.5_f32)
                            .color(pal.accent_crimson),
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

    #[test]
    fn proximity_computes_ratio_and_remaining_gap() {
        let mut r_pct = CustomAlertRule::new(1);
        r_pct.metric = CustomMetric::Change1hPct;
        r_pct.comparator = CustomComparator::AbsAtLeast;
        r_pct.threshold = 5.0;
        let (p1, note1) = compute_rule_proximity(&r_pct, -3.5).expect("proximity for abs pct");
        assert!((p1 - 0.70).abs() < 1e-4);
        assert!(note1.contains("Gap 1.50"));

        let mut r_price_up = CustomAlertRule::new(2);
        r_price_up.metric = CustomMetric::PriceUsd;
        r_price_up.comparator = CustomComparator::AtLeast;
        r_price_up.threshold = 100_000.0;
        let (p2, note2) =
            compute_rule_proximity(&r_price_up, 95_000.0).expect("proximity for price up");
        assert!((p2 - 0.50).abs() < 1e-4);
        assert!(note2.contains("+5.26%"));

        let mut r_price_dn = CustomAlertRule::new(3);
        r_price_dn.metric = CustomMetric::PriceUsd;
        r_price_dn.comparator = CustomComparator::AtMost;
        r_price_dn.threshold = 2_500.0;
        let (p3, note3) =
            compute_rule_proximity(&r_price_dn, 2_600.0).expect("proximity for price down");
        assert!(p3 > 0.61 && p3 < 0.62);
        assert!(note3.contains("-3.85%"));
    }
}
