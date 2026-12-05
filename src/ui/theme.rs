use egui::epaint::Shadow;
use egui::{
    Align2, Area, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Margin, Order, Pos2, Rect,
    RichText, Sense, Stroke, Style, Ui, Vec2, Visuals,
};
use std::time::{Duration, Instant};

pub const BG_CANVAS: Color32 = Color32::from_rgb(224, 237, 252);
pub const BG_HEADER_BAR: Color32 = Color32::from_rgb(235, 244, 255);
pub const BG_PANEL: Color32 = Color32::from_rgb(205, 224, 247);
pub const BG_CARD: Color32 = Color32::from_rgb(242, 248, 255);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(196, 218, 245);
pub const BG_INSET: Color32 = Color32::from_rgb(216, 232, 250);
pub const BG_SEGMENT_TRACK: Color32 = Color32::from_rgb(202, 222, 246);
pub const BG_GOLD_VELVET: Color32 = Color32::from_rgb(220, 236, 254);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(162, 194, 232);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(56, 114, 204);
pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(194, 216, 242);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(11, 29, 58);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(38, 70, 115);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(84, 116, 158);
pub const TEXT_GOLD_STRONG: Color32 = Color32::from_rgb(14, 62, 150);

pub const ACCENT_GOLD: Color32 = Color32::from_rgb(24, 90, 219);
pub const ACCENT_GOLD_METALLIC: Color32 = Color32::from_rgb(56, 128, 246);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(6, 132, 180);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(10, 135, 100);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(204, 108, 12);
pub const ACCENT_CRIMSON: Color32 = Color32::from_rgb(206, 34, 66);
pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(74, 72, 224);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(180, 44, 108);

pub const ACCENT_TELEGRAM: Color32 = Color32::from_rgb(22, 118, 182);
pub const ACCENT_DISCORD: Color32 = Color32::from_rgb(78, 86, 198);
pub const ACCENT_WHATSAPP: Color32 = Color32::from_rgb(18, 132, 82);

pub const KPI_CARD_MIN_HEIGHT: f32 = 112.0_f32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Info,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub message: String,
    pub kind: ToastKind,
    pub created_at: Instant,
    pub ttl: Duration,
}

impl ToastNotice {
    pub fn new(message: impl Into<String>, kind: ToastKind) -> Self {
        Self {
            message: message.into(),
            kind,
            created_at: Instant::now(),
            ttl: Duration::from_secs(4),
        }
    }

    pub fn is_expired(&self) -> bool {
        self.created_at.elapsed() >= self.ttl
    }

    pub fn remaining_fraction(&self) -> f32 {
        let elapsed = self.created_at.elapsed().as_secs_f32();
        let total = self.ttl.as_secs_f32().max(0.1);
        (1.0 - elapsed / total).clamp(0.0, 1.0)
    }

    pub fn color(&self) -> Color32 {
        match self.kind {
            ToastKind::Success => ACCENT_EMERALD,
            ToastKind::Info => ACCENT_GOLD,
            ToastKind::Error => ACCENT_CRIMSON,
        }
    }

    pub fn badge_label(&self) -> &'static str {
        match self.kind {
            ToastKind::Success => "완료",
            ToastKind::Info => "안내",
            ToastKind::Error => "오류",
        }
    }
}

fn ambient_gold_shadow() -> Shadow {
    Shadow {
        offset: [0, 3],
        blur: 14,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(14, 48, 108, 20),
    }
}

pub fn render_floating_toast(ctx: &egui::Context, toast_slot: &mut Option<ToastNotice>) {
    let Some(toast) = toast_slot.as_ref() else {
        return;
    };
    if toast.is_expired() {
        *toast_slot = None;
        return;
    }

    let accent = toast.color();
    let badge = toast.badge_label();
    let msg = toast.message.clone();
    let rem_frac = toast.remaining_fraction();
    let mut dismiss = false;

    Area::new(Id::new("cmc_floating_toast_overlay"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-20.0_f32, -20.0_f32))
        .show(ctx, |ui| {
            let resp = Frame::NONE
                .fill(Color32::from_rgba_unmultiplied(240, 247, 255, 252))
                .stroke(Stroke::new(1.3_f32, BORDER_STRONG))
                .shadow(Shadow {
                    offset: [0, 6],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(12, 42, 98, 40),
                })
                .corner_radius(CornerRadius::same(11))
                .inner_margin(Margin::symmetric(15, 11))
                .show(ui, |ui| {
                    ui.set_max_width(480.0_f32);
                    ui.horizontal(|ui| {
                        status_pill(ui, badge, accent);
                        ui.label(
                            RichText::new(&msg)
                                .size(12.0_f32)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(8.0_f32);
                        ui.label(RichText::new("✕").size(11.0_f32).color(TEXT_MUTED));
                    });
                    ui.add_space(6.0_f32);
                    let bar_w = ui.available_width().max(140.0_f32);
                    let (bar_rect, _) =
                        ui.allocate_exact_size(Vec2::new(bar_w, 2.5_f32), Sense::hover());
                    ui.painter().rect_filled(
                        bar_rect,
                        CornerRadius::same(2),
                        Color32::from_rgb(200, 220, 246),
                    );
                    let fill_rect = Rect::from_min_max(
                        bar_rect.min,
                        egui::pos2(bar_rect.left() + bar_rect.width() * rem_frac, bar_rect.bottom()),
                    );
                    ui.painter()
                        .rect_filled(fill_rect, CornerRadius::same(2), accent);
                })
                .response;

            if resp
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("클릭하여 알림 닫기")
                .clicked()
            {
                dismiss = true;
            }
        });

    if dismiss {
        *toast_slot = None;
    }
}

pub fn apply_institutional_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::light();
    visuals.dark_mode = false;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_CARD;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.window_shadow = ambient_gold_shadow();
    visuals.popup_shadow = ambient_gold_shadow();

    visuals.extreme_bg_color = Color32::from_rgb(246, 251, 255);
    visuals.faint_bg_color = Color32::from_rgb(228, 240, 253);
    visuals.code_bg_color = BG_INSET;

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(9);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(214, 231, 250);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(178, 208, 246);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(192, 218, 248);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, ACCENT_GOLD);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, TEXT_GOLD_STRONG);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = Color32::from_rgb(154, 192, 242);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(168, 202, 245);
    visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, ACCENT_GOLD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, TEXT_GOLD_STRONG);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = Color32::from_rgb(178, 208, 246);
    visuals.widgets.open.bg_stroke = Stroke::new(1.2_f32, ACCENT_GOLD);
    visuals.widgets.open.fg_stroke = Stroke::new(1.4_f32, TEXT_PRIMARY);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(36, 108, 236, 56);
    visuals.selection.stroke = Stroke::new(1.2_f32, ACCENT_GOLD);

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = Vec2::new(8.5_f32, 7.5_f32);
    style.spacing.button_padding = Vec2::new(12.0_f32, 6.0_f32);
    style.spacing.window_margin = Margin::same(14);
    let style_arc = std::sync::Arc::new(style);
    ctx.set_theme(egui::Theme::Light);
    ctx.set_style_of(egui::Theme::Light, std::sync::Arc::clone(&style_arc));
    ctx.set_style_of(egui::Theme::Dark, style_arc);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Light));
}

pub fn paint_brand_crest(ui: &mut Ui, status_color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0_f32), Sense::hover());
    let p = ui.painter();

    p.rect_filled(rect, CornerRadius::same(10), BG_CARD);
    p.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.4_f32, BORDER_STRONG),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink(3.8_f32);
    p.rect_filled(
        inner,
        CornerRadius::same(7),
        Color32::from_rgba_unmultiplied(56, 128, 246, 38),
    );

    let c = rect.center();
    let r = 7.2_f32;
    let diamond = vec![
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - r, c.y),
    ];
    p.add(egui::Shape::convex_polygon(
        diamond,
        ACCENT_GOLD_METALLIC,
        Stroke::new(1.2_f32, ACCENT_GOLD),
    ));
    p.circle_filled(c, 2.2_f32, BG_CARD);

    let dot_pos = Pos2::new(rect.right() - 4.2_f32, rect.bottom() - 4.2_f32);
    p.circle_filled(dot_pos, 4.4_f32, BG_CARD);
    p.circle_filled(dot_pos, 2.9_f32, status_color);
}

pub fn card_frame() -> Frame {
    Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .shadow(Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(14, 50, 112, 16),
        })
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(16, 13))
}

pub fn alert_drawer_frame(rule_enabled: bool) -> Frame {
    let border = if rule_enabled {
        Stroke::new(1.5_f32, ACCENT_GOLD)
    } else {
        Stroke::new(1.1_f32, BORDER_STRONG)
    };
    Frame::NONE
        .fill(BG_GOLD_VELVET)
        .stroke(border)
        .shadow(Shadow {
            offset: [0, 3],
            blur: 12,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(16, 58, 128, 22),
        })
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(16, 12))
}

/// Frame-based widgets (pills, chips, segmented controls) are child UIs, which egui's
/// wrapping layouts do not move to the next row on their own. Call this with the widget's
/// expected width first: inside a horizontal wrapping layout it ends the row when the widget
/// would not fit the remaining space but fits a fresh row.
pub fn ensure_room_in_row(ui: &mut Ui, width: f32) {
    let layout = ui.layout();
    if layout.main_wrap
        && layout.is_horizontal()
        && width > remaining_row_width(ui) + 0.5_f32
        && width <= ui.max_rect().width() + 0.5_f32
    {
        ui.end_row();
    }
}

/// Room a `Slider` with its value box needs. egui lays a slider and its value out in a
/// non-wrapping horizontal group, so wrapping rows must make room for it explicitly.
pub fn slider_room(ui: &Ui) -> f32 {
    ui.spacing().slider_width + 76.0_f32
}

/// Room a `ComboBox` button needs (its own width setting plus the arrow).
pub fn combo_room(ui: &Ui) -> f32 {
    ui.spacing().combo_width.max(150.0_f32) + 28.0_f32
}

/// Width that buttons with `labels` (plus spacing before each) take on a row, measured with
/// the button text style, so a text field can take exactly the rest instead of a guessed
/// constant (a guess 6 px too small pushed the whole card past the window).
pub fn buttons_room(ui: &Ui, labels: &[&str]) -> f32 {
    let pad = ui.spacing().button_padding.x * 2.0_f32;
    let gap = ui.spacing().item_spacing.x;
    let font = egui::TextStyle::Button.resolve(ui.style());
    labels
        .iter()
        .map(|l| {
            ui.fonts(|f| f.layout_no_wrap((*l).to_owned(), font.clone(), Color32::WHITE).size().x)
                + pad
                + gap
                + 4.0_f32
        })
        .sum::<f32>()
        + gap
}

/// Space left on the current row. In egui's wrapping layouts `available_width()` reports the
/// whole row width even after widgets were placed, so it cannot tell whether the next one fits.
pub fn remaining_row_width(ui: &Ui) -> f32 {
    let layout = ui.layout();
    if layout.is_horizontal() && layout.main_wrap {
        (ui.max_rect().right() - ui.cursor().min.x).max(0.0_f32)
    } else {
        ui.available_width()
    }
}

/// Width of `text` in the proportional font at `size`.
pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.fonts(|f| {
        f.layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE)
            .size()
            .x
    })
}

/// Columns like [`Ui::columns`] but with a plain (non-justified) top-down layout. egui's
/// columns are `top_down_justified`, which makes wrapped labels *justified*: Korean lines with
/// few spaces were stretched letter by letter ("이 상 치 제 외").
pub fn plain_columns<R>(ui: &mut Ui, num_columns: usize, add_contents: impl FnOnce(&mut [Ui]) -> R) -> R {
    let spacing = ui.spacing().item_spacing.x;
    let total_spacing = spacing * (num_columns as f32 - 1.0_f32);
    let column_width = ((ui.available_width() - total_spacing) / num_columns as f32).max(1.0_f32);
    let top_left = ui.cursor().min;
    let mut columns: Vec<Ui> = (0..num_columns)
        .map(|i| {
            let pos = top_left + Vec2::new(i as f32 * (column_width + spacing), 0.0_f32);
            let rect = Rect::from_min_max(pos, egui::pos2(pos.x + column_width, ui.max_rect().bottom()));
            let mut col = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::LEFT)),
            );
            col.set_width(column_width);
            col
        })
        .collect();
    let result = add_contents(&mut columns[..]);
    let max_height = columns.iter().map(|c| c.min_size().y).fold(0.0_f32, f32::max);
    let size = Vec2::new(ui.available_width(), max_height);
    ui.advance_cursor_after_rect(Rect::from_min_size(top_left, size));
    result
}

/// Width a one-line segmented control with `labels` needs (text + button padding + frame).
fn segmented_control_width(ui: &Ui, labels: &[&str]) -> f32 {
    let font = FontId::proportional(11.5_f32);
    let pad = ui.spacing().button_padding.x * 2.0_f32 + 3.0_f32;
    let text: f32 = labels
        .iter()
        .map(|l| {
            ui.fonts(|f| f.layout_no_wrap((*l).to_owned(), font.clone(), Color32::WHITE).size().x)
                + pad
        })
        .sum();
    text + 2.0_f32 * 3.0_f32 + 4.0_f32
}

/// Recessed pill switcher. Responsive: when it does not fit the space left on the current row
/// it starts a new row (inside wrapping layouts), and when it would not fit even a full row it
/// collapses into a drop-down, so it never pushes its card wider than the window.
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let labels: Vec<&str> = options.iter().map(|(_, l)| *l).collect();
    let needed = segmented_control_width(ui, &labels);
    if needed > remaining_row_width(ui) + 0.5_f32 {
        let wraps = ui.layout().main_wrap && ui.layout().is_horizontal();
        if wraps && needed <= ui.max_rect().width() + 0.5_f32 {
            ui.end_row();
        } else {
            return compact_choice(ui, current, options);
        }
    }
    let mut changed = false;
    Frame::NONE
        .fill(BG_SEGMENT_TRACK)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(3, 3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0_f32;
            ui.horizontal(|ui| {
                for &(val, label) in options {
                    let is_active = *current == val;
                    let fill = if is_active {
                        BG_CARD
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if is_active {
                        Stroke::new(1.1_f32, ACCENT_GOLD)
                    } else {
                        Stroke::NONE
                    };
                    let text_col = if is_active {
                        TEXT_GOLD_STRONG
                    } else {
                        TEXT_SECONDARY
                    };

                    let btn = egui::Button::new(
                        RichText::new(label)
                            .size(11.5_f32)
                            .strong()
                            .color(text_col),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(7));

                    if ui
                        .add(btn)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                        && !is_active
                    {
                        *current = val;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Drop-down fallback for [`segmented_control`] in narrow space.
fn compact_choice<T: Copy + PartialEq>(ui: &mut Ui, current: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    let selected_label = options
        .iter()
        .find(|(v, _)| *v == *current)
        .map(|(_, l)| *l)
        .unwrap_or("");
    let salt = options.iter().map(|(_, l)| *l).collect::<Vec<_>>().join("|");
    let width = ui.available_width().clamp(110.0_f32, 260.0_f32);
    egui::ComboBox::from_id_salt(("segmented_compact", salt))
        .selected_text(
            RichText::new(selected_label)
                .size(11.5_f32)
                .strong()
                .color(TEXT_GOLD_STRONG),
        )
        .width(width)
        .show_ui(ui, |ui| {
            for &(val, label) in options {
                if ui.selectable_label(*current == val, label).clicked() && *current != val {
                    *current = val;
                    changed = true;
                }
            }
        });
    changed
}

/// Lays out `leading` content and right-aligned `trailing` controls on one line when both fit,
/// otherwise puts `trailing` on its own line below. The trailing width is measured every frame
/// and remembered, so the decision uses the previous frame's size (immediate mode).
pub fn leading_trailing_row(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    min_leading_width: f32,
    leading: impl FnOnce(&mut Ui),
    trailing: impl FnOnce(&mut Ui),
) {
    let id = ui.id().with(("leading_trailing_row", id_salt));
    let remembered: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0_f32);
    let avail = ui.available_width();
    let gap = ui.spacing().item_spacing.x * 2.0_f32;
    let inline = remembered > 0.0_f32 && avail - remembered - gap >= min_leading_width;

    // The trailing block gets an explicit one-row box: a bare right-to-left layout would take
    // (and vertically centre in) all remaining height and push everything below off-screen.
    let row_h = ui.spacing().interact_size.y;
    let measured = if inline {
        ui.horizontal(|ui| {
            let left_w = (avail - remembered - gap).max(0.0_f32);
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, row_h),
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                leading,
            );
            let right_w = ui.available_width().max(0.0_f32);
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, row_h),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| ui.scope(trailing).response.rect.width(),
            )
            .inner
        })
        .inner
    } else {
        ui.horizontal_wrapped(leading);
        let full_w = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(full_w, row_h),
            egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
            |ui| ui.scope(trailing).response.rect.width(),
        )
        .inner
    };
    if (measured - remembered).abs() > 0.5_f32 {
        ui.data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_repaint();
    }
}

/// One-line label that shrinks its font (down to `min_size`) to fit the available width instead
/// of wrapping character by character in narrow cards; if still too long it is elided (the full
/// text shows on hover).
#[allow(clippy::too_many_arguments)]
pub fn fitted_label(
    ui: &mut Ui,
    text: &str,
    base_size: f32,
    min_size: f32,
    monospace: bool,
    strong: bool,
    color: Color32,
) -> egui::Response {
    let avail = ui.available_width().max(1.0_f32);
    let font = if monospace {
        FontId::monospace(base_size)
    } else {
        FontId::proportional(base_size)
    };
    let natural = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font, color).size().x);
    let size = fitted_font_size(base_size, min_size, natural, avail);
    let mut rt = RichText::new(text).size(size);
    if monospace {
        rt = rt.monospace();
    }
    if strong {
        rt = rt.strong();
    }
    ui.add(egui::Label::new(rt.color(color)).wrap_mode(egui::TextWrapMode::Truncate))
}

/// Font size that makes text of width `natural_width` (at `base_size`) fit `available_width`.
pub fn fitted_font_size(base_size: f32, min_size: f32, natural_width: f32, available_width: f32) -> f32 {
    if natural_width <= available_width || natural_width <= 0.0_f32 {
        base_size
    } else {
        (base_size * available_width / natural_width).clamp(min_size.min(base_size), base_size)
    }
}

/// Clean architectural card title with a vertical 3px gold/semantic marker.
pub fn section_heading(ui: &mut Ui, title: &str, accent: Color32) {
    let (mark_rect, _) = ui.allocate_exact_size(Vec2::new(3.5_f32, 15.0_f32), Sense::hover());
    ui.painter()
        .rect_filled(mark_rect, CornerRadius::same(2), accent);
    ui.label(
        RichText::new(title)
            .strong()
            .size(13.8_f32)
            .color(TEXT_PRIMARY),
    );
}

pub fn gold_action_button(ui: &mut Ui, label: &str, active: bool) -> bool {
    let fill = if active {
        Color32::from_rgb(174, 206, 248)
    } else {
        Color32::from_rgb(212, 231, 253)
    };
    let stroke = Stroke::new(if active { 1.5_f32 } else { 1.2_f32 }, ACCENT_GOLD);
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(11.5_f32)
                .strong()
                .color(TEXT_GOLD_STRONG),
        )
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(8)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}

pub fn channel_toggle_chip(
    ui: &mut Ui,
    selected: &mut bool,
    label: &str,
    configured: bool,
    brand_color: Color32,
) -> bool {
    let extra = if *selected && !configured { 62.0_f32 } else { 0.0_f32 };
    ensure_room_in_row(ui, text_width(ui, label, 11.5_f32) + 44.0_f32 + extra);
    let fill = if *selected {
        Color32::from_rgba_unmultiplied(brand_color.r(), brand_color.g(), brand_color.b(), 26)
    } else {
        BG_CARD
    };
    let stroke = if *selected {
        Stroke::new(1.3_f32, brand_color)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };

    let resp = Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let dot_col = if !*selected {
                    TEXT_MUTED
                } else if configured {
                    brand_color
                } else {
                    ACCENT_AMBER
                };
                live_dot(ui, dot_col);
                ui.label(
                    RichText::new(label)
                        .size(11.5_f32)
                        .strong()
                        .color(if *selected { brand_color } else { TEXT_SECONDARY }),
                );
                if *selected && !configured {
                    ui.label(RichText::new("(설정 필요)").size(10.0_f32).color(ACCENT_AMBER));
                }
            });
        })
        .response;

    let click_resp = resp
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(if configured {
            "클릭하여 수신 채널 활성/비활성 전환 (연동 완료)"
        } else {
            "클릭하여 선택 전환 — 발송을 위해 '03 알림 · MCP 센터'에서 토큰/웹훅을 입력해 주세요."
        });

    if click_resp.clicked() {
        *selected = !*selected;
        true
    } else {
        false
    }
}

pub fn insight_banner(
    ui: &mut Ui,
    accent: Color32,
    badge: &str,
    headline: &str,
    subtext: &str,
    add_right_actions: impl FnOnce(&mut Ui),
) {
    let tint = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 13);
    let border = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 95);

    let resp = Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.1_f32, border))
        .shadow(Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(14, 50, 112, 17),
        })
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin {
            left: 18,
            right: 15,
            top: 11,
            bottom: 11,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            leading_trailing_row(
                ui,
                ("insight_banner", headline),
                360.0_f32,
                |ui| {
                    status_pill(ui, badge, accent);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(headline)
                                .strong()
                                .size(14.0_f32)
                                .color(TEXT_PRIMARY),
                        );
                        if !subtext.is_empty() {
                            ui.label(RichText::new(subtext).size(11.5_f32).color(TEXT_SECONDARY));
                        }
                    });
                },
                add_right_actions,
            );
        })
        .response;

    let p = ui.painter();
    p.rect_filled(resp.rect, CornerRadius::same(11), tint);
    let spine = Rect::from_min_max(
        egui::pos2(resp.rect.left() + 1.0_f32, resp.rect.top() + 5.0_f32),
        egui::pos2(resp.rect.left() + 5.2_f32, resp.rect.bottom() - 5.0_f32),
    );
    p.rect_filled(spine, CornerRadius::same(2), accent);
}

pub fn nav_item(
    ui: &mut Ui,
    active: bool,
    step_tag: &str,
    title: &str,
    subtitle: &str,
    badge_text: Option<&str>,
    badge_color: Color32,
) -> bool {
    let fill = if active {
        BG_CARD
    } else {
        Color32::from_rgba_unmultiplied(234, 244, 255, 155)
    };
    let stroke = if active {
        Stroke::new(1.4_f32, ACCENT_GOLD)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };

    let resp = Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .shadow(if active {
            Shadow {
                offset: [0, 2],
                blur: 8,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(16, 58, 128, 22),
            }
        } else {
            Shadow::NONE
        })
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin {
            left: 14,
            right: 10,
            top: 9,
            bottom: 9,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(step_tag)
                        .monospace()
                        .strong()
                        .size(11.5_f32)
                        .color(if active { ACCENT_GOLD } else { TEXT_MUTED }),
                );
                ui.label(
                    RichText::new(title)
                        .strong()
                        .size(13.0_f32)
                        .color(if active {
                            TEXT_GOLD_STRONG
                        } else {
                            TEXT_PRIMARY
                        }),
                );
                if let Some(bt) = badge_text {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_pill(ui, bt, badge_color);
                    });
                }
            });
            ui.label(
                RichText::new(subtitle)
                    .size(10.5_f32)
                    .color(if active { TEXT_SECONDARY } else { TEXT_MUTED }),
            );
        })
        .response;

    if active {
        let spine = Rect::from_min_max(
            egui::pos2(resp.rect.left() + 1.5_f32, resp.rect.top() + 6.0_f32),
            egui::pos2(resp.rect.left() + 5.0_f32, resp.rect.bottom() - 6.0_f32),
        );
        ui.painter()
            .rect_filled(spine, CornerRadius::same(2), ACCENT_GOLD);
    }

    let click_resp = resp
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if click_resp.hovered() && !active {
        ui.painter().rect_stroke(
            click_resp.rect,
            CornerRadius::same(10),
            Stroke::new(1.2_f32, ACCENT_GOLD),
            egui::StrokeKind::Inside,
        );
    }
    click_resp.clicked()
}

pub fn accent_bar(ui: &mut Ui, accent: Color32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 3.0_f32), Sense::hover());
    let p = ui.painter();

    let x1 = rect.left() + rect.width() * 0.32_f32;
    let x2 = rect.left() + rect.width() * 0.72_f32;
    let sheen = Color32::from_rgb(
        accent.r().saturating_add(32),
        accent.g().saturating_add(28),
        accent.b().saturating_add(24),
    );
    let tail = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 110);

    p.rect_filled(
        Rect::from_min_max(rect.min, egui::pos2(x1, rect.bottom())),
        CornerRadius::same(2),
        accent,
    );
    p.rect_filled(
        Rect::from_min_max(egui::pos2(x1, rect.top()), egui::pos2(x2, rect.bottom())),
        CornerRadius::ZERO,
        sheen,
    );
    p.rect_filled(
        Rect::from_min_max(egui::pos2(x2, rect.top()), rect.max),
        CornerRadius::same(2),
        tail,
    );
    ui.add_space(5.0_f32);
}

pub fn kpi_card(
    ui: &mut Ui,
    title: &str,
    value: &str,
    subtitle: &str,
    footer: &str,
    accent: Color32,
) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(KPI_CARD_MIN_HEIGHT);
        accent_bar(ui, accent);

        ui.label(
            RichText::new(title)
                .size(11.5_f32)
                .strong()
                .color(TEXT_SECONDARY),
        );
        ui.add_space(2.0_f32);
        fitted_label(ui, value, 20.0_f32, 12.0_f32, true, true, accent);

        let (rule_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0_f32), Sense::hover());
        ui.painter().line_segment(
            [
                egui::pos2(rule_rect.left(), rule_rect.center().y),
                egui::pos2(rule_rect.right(), rule_rect.center().y),
            ],
            Stroke::new(1.0_f32, BORDER_HAIRLINE),
        );

        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).size(11.5_f32).color(TEXT_PRIMARY));
        }
        if !footer.is_empty() {
            ui.label(RichText::new(footer).size(10.5_f32).color(TEXT_MUTED));
        }
    });
}

pub fn status_pill(ui: &mut Ui, text: &str, accent: Color32) {
    let width = text_width(ui, text, 11.0_f32) + 18.0_f32;
    ensure_room_in_row(ui, width);
    // A pill wider than a whole row is elided (full text on hover) instead of overflowing.
    let max_text_w = (ui.max_rect().width() - 18.0_f32).max(24.0_f32);
    let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 22);
    let border = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 115);
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.set_max_width(max_text_w);
            ui.add(
                egui::Label::new(RichText::new(text).size(11.0_f32).strong().color(accent))
                    .wrap_mode(egui::TextWrapMode::Truncate),
            );
        });
}

pub fn live_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0_f32), Sense::hover());
    let center = rect.center();
    let p = ui.painter();
    p.circle_filled(
        center,
        4.8_f32,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 48),
    );
    p.circle_filled(center, 2.8_f32, color);
}

pub fn loading_card(ui: &mut Ui, title: &str, subtitle: &str) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.add_space(36.0_f32);
            ui.spinner();
            ui.add_space(10.0_f32);
            ui.label(
                RichText::new(title)
                    .strong()
                    .size(14.5_f32)
                    .color(TEXT_PRIMARY),
            );
            ui.label(RichText::new(subtitle).size(12.0_f32).color(TEXT_SECONDARY));
            ui.add_space(36.0_f32);
        });
    });
}

pub fn zscore_meter(ui: &mut Ui, z: f64, threshold: f64, hover_detail: &str) {
    let desired = Vec2::new(82.0_f32, 13.5_f32);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(5), BG_INSET);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let center_x = rect.center().x;
    let max_scale = (threshold * 1.6).max(4.0);
    let norm = (z / max_scale).clamp(-1.0, 1.0) as f32;
    let half_w = rect.width() * 0.5_f32;

    let fill_color = if z.abs() >= threshold {
        ACCENT_CRIMSON
    } else if z.abs() >= threshold * 0.72 {
        ACCENT_AMBER
    } else {
        ACCENT_EMERALD
    };

    let bar_rect = if norm >= 0.0 {
        Rect::from_min_max(
            egui::pos2(center_x, rect.top() + 2.2_f32),
            egui::pos2(center_x + norm * (half_w - 2.5_f32), rect.bottom() - 2.2_f32),
        )
    } else {
        Rect::from_min_max(
            egui::pos2(center_x + norm * (half_w - 2.5_f32), rect.top() + 2.2_f32),
            egui::pos2(center_x, rect.bottom() - 2.2_f32),
        )
    };
    painter.rect_filled(bar_rect, CornerRadius::same(3), fill_color);

    let t_frac = (threshold / max_scale).clamp(0.0, 1.0) as f32;
    let t_dx = t_frac * (half_w - 2.5_f32);
    for sign in [-1.0_f32, 1.0_f32] {
        let tx = center_x + sign * t_dx;
        painter.line_segment(
            [
                egui::pos2(tx, rect.top() + 1.5_f32),
                egui::pos2(tx, rect.bottom() - 1.5_f32),
            ],
            Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(192, 32, 54, 155)),
        );
    }

    painter.line_segment(
        [
            egui::pos2(center_x, rect.top() + 0.5_f32),
            egui::pos2(center_x, rect.bottom() - 0.5_f32),
        ],
        Stroke::new(1.1_f32, BORDER_STRONG),
    );

    if !hover_detail.is_empty() {
        resp.on_hover_text(hover_detail);
    }
}

/// Piecewise regulatory zone mapping for HHI `[0..10,000]` onto `[0.0..1.0]`:
/// - `[0, 1,500]` -> `0.00..0.35`
/// - `[1,500, 2,500]` -> `0.35..0.65`
/// - `[2,500, 10,000]` -> `0.65..1.00`
pub fn hhi_gauge_fraction(hhi_10000: f64) -> f32 {
    if !hhi_10000.is_finite() || hhi_10000 <= 0.0 {
        return 0.0;
    }
    let clamped = hhi_10000.clamp(0.0, 10_000.0);
    let frac = if clamped <= 1_500.0 {
        (clamped / 1_500.0) * 0.35
    } else if clamped <= 2_500.0 {
        0.35 + ((clamped - 1_500.0) / 1_000.0) * 0.30
    } else {
        0.65 + ((clamped - 2_500.0) / 7_500.0) * 0.35
    };
    frac.clamp(0.0, 1.0) as f32
}

pub fn hhi_gauge(ui: &mut Ui, hhi_10000: f64) {
    let width = ui.available_width().max(120.0_f32);
    let (full_rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0_f32), Sense::hover());
    let bar_rect = Rect::from_min_max(
        egui::pos2(full_rect.left(), full_rect.top() + 3.0_f32),
        egui::pos2(full_rect.right(), full_rect.top() + 15.0_f32),
    );
    let p = ui.painter();

    let x15 = bar_rect.left() + bar_rect.width() * 0.35_f32;
    let x25 = bar_rect.left() + bar_rect.width() * 0.65_f32;

    p.rect_filled(
        Rect::from_min_max(bar_rect.min, egui::pos2(x15, bar_rect.bottom())),
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(13, 124, 82, 54),
    );
    p.rect_filled(
        Rect::from_min_max(egui::pos2(x15, bar_rect.top()), egui::pos2(x25, bar_rect.bottom())),
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(186, 96, 10, 58),
    );
    p.rect_filled(
        Rect::from_min_max(egui::pos2(x25, bar_rect.top()), bar_rect.max),
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(192, 32, 54, 48),
    );

    for div_x in [x15, x25] {
        p.line_segment(
            [
                egui::pos2(div_x, bar_rect.top()),
                egui::pos2(div_x, bar_rect.bottom()),
            ],
            Stroke::new(1.0_f32, BORDER_STRONG),
        );
    }

    p.rect_stroke(
        bar_rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let frac = hhi_gauge_fraction(hhi_10000);
    let needle_x = (bar_rect.left() + frac * bar_rect.width())
        .clamp(bar_rect.left() + 2.0_f32, bar_rect.right() - 2.0_f32);

    p.line_segment(
        [
            egui::pos2(needle_x, bar_rect.top() - 1.5_f32),
            egui::pos2(needle_x, bar_rect.bottom() + 1.5_f32),
        ],
        Stroke::new(4.0_f32, BG_CARD),
    );
    p.line_segment(
        [
            egui::pos2(needle_x, bar_rect.top() - 2.0_f32),
            egui::pos2(needle_x, bar_rect.bottom() + 2.0_f32),
        ],
        Stroke::new(2.2_f32, TEXT_PRIMARY),
    );

    // Precision triangular pointer cap
    let pointer = vec![
        Pos2::new(needle_x - 3.6_f32, full_rect.top()),
        Pos2::new(needle_x + 3.6_f32, full_rect.top()),
        Pos2::new(needle_x, bar_rect.top() + 1.5_f32),
    ];
    p.add(egui::Shape::convex_polygon(pointer, ACCENT_GOLD, Stroke::NONE));

    let font = FontId::monospace(9.0_f32);
    let label_y = bar_rect.bottom() + 2.0_f32;
    p.text(
        egui::pos2(bar_rect.left(), label_y),
        Align2::LEFT_TOP,
        "0",
        font.clone(),
        TEXT_MUTED,
    );
    p.text(
        egui::pos2(x15, label_y),
        Align2::CENTER_TOP,
        "1,500",
        font.clone(),
        ACCENT_EMERALD,
    );
    p.text(
        egui::pos2(x25, label_y),
        Align2::CENTER_TOP,
        "2,500",
        font.clone(),
        ACCENT_AMBER,
    );
    p.text(
        egui::pos2(bar_rect.right(), label_y),
        Align2::RIGHT_TOP,
        "10,000",
        font,
        TEXT_MUTED,
    );

    resp.on_hover_text(format!(
        "유동성 집중도 기준 (DOJ/FTC HHI 구간 스케일)\n• 초록 (< 1,500): 분산 양호\n• 주황 (1,500 ~ 2,500): 중간 집중\n• 빨강 (> 2,500): 고집중 위험\n현재 수치: {hhi_10000:.0} / 10,000"
    ));
}

pub fn sortable_header(ui: &mut Ui, label: &str, active: bool, desc: bool) -> bool {
    let text = if active {
        format!("{label} {}", if desc { "▼" } else { "▲" })
    } else {
        format!("{label} ↕")
    };
    let color = if active { ACCENT_GOLD } else { TEXT_SECONDARY };
    ui.add(
        egui::Button::new(RichText::new(text).size(11.5_f32).strong().color(color)).frame(false),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .on_hover_text("클릭하여 정렬 순서 변경")
    .clicked()
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn fitted_font_size_shrinks_only_when_needed() {
        assert_eq!(fitted_font_size(20.0, 12.0, 150.0, 200.0), 20.0);
        assert!((fitted_font_size(20.0, 12.0, 300.0, 240.0) - 16.0).abs() < 1e-4);
        assert_eq!(fitted_font_size(20.0, 12.0, 1000.0, 100.0), 12.0, "floor at min size");
        assert_eq!(fitted_font_size(20.0, 12.0, 0.0, 10.0), 20.0);
    }

    fn run_frame(width: f32, f: impl FnMut(&mut Ui)) -> egui::Context {
        let ctx = egui::Context::default();
        let mut f = f;
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| f(ui));
            });
        }
        ctx
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Mode {
        A,
        B,
        C,
    }

    const OPTS: [(Mode, &str); 3] = [
        (Mode::A, "개별 듀얼 비교 차트 모드"),
        (Mode::B, "다중 Z-Score 비교 차트 모드"),
        (Mode::C, "상대 수익률(%) 비교 차트 모드"),
    ];

    #[test]
    fn segmented_control_never_exceeds_available_width() {
        for width in [260.0_f32, 420.0, 900.0] {
            let mut widest = 0.0_f32;
            let mut avail = 0.0_f32;
            let mut mode = Mode::A;
            run_frame(width, |ui| {
                avail = ui.available_width();
                let r = ui.scope(|ui| {
                    segmented_control(ui, &mut mode, &OPTS);
                });
                widest = r.response.rect.width();
            });
            assert!(
                widest <= avail + 1.0,
                "width {width}: control {widest} > available {avail}"
            );
        }
    }

    #[test]
    fn leading_trailing_row_stays_within_width_and_inlines_when_room() {
        for width in [300.0_f32, 1400.0] {
            let mut used = 0.0_f32;
            let mut avail = 0.0_f32;
            run_frame(width, |ui| {
                avail = ui.available_width();
                let r = ui.scope(|ui| {
                    leading_trailing_row(
                        ui,
                        "t",
                        120.0,
                        |ui| {
                            for i in 0..8 {
                                let _ = ui.button(format!("자산 칩 {i}"));
                            }
                        },
                        |ui| {
                            let _ = ui.button("실시간 새로고침");
                            let _ = ui.button("JSON 내보내기");
                        },
                    );
                });
                used = r.response.rect.width();
            });
            assert!(used <= avail + 1.0, "width {width}: row {used} > available {avail}");
        }
    }

    #[test]
    fn leading_trailing_row_does_not_swallow_the_remaining_height() {
        for width in [220.0_f32, 1400.0] {
            let mut h = 0.0_f32;
            run_frame(width, |ui| {
                let r = ui.scope(|ui| {
                    leading_trailing_row(
                        ui,
                        "h",
                        200.0,
                        |ui| {
                            let _ = ui.label("실시간 감시 워치리스트");
                        },
                        |ui| {
                            let _ = ui.label("+비교 · 클릭선택");
                        },
                    );
                });
                h = r.response.rect.height();
            });
            assert!(h < 80.0, "width {width}: row took {h} px of a 600 px panel");
        }
    }

    #[test]
    fn pills_wrap_inside_wrapping_rows() {
        let mut used = 0.0_f32;
        let mut avail = 0.0_f32;
        run_frame(240.0, |ui| {
            avail = ui.available_width();
            let r = ui.scope(|ui| {
                ui.horizontal_wrapped(|ui| {
                    for t in ["판단 불가 (커버리지 부족)", "이상치 풀 2곳", "RWA · Tokenized Gold"] {
                        status_pill(ui, t, Color32::RED);
                    }
                });
            });
            used = r.response.rect.width();
        });
        assert!(used <= avail + 1.0, "{used} > {avail}");
    }

    #[test]
    fn plain_columns_do_not_justify_labels() {
        let mut justified = true;
        run_frame(600.0, |ui| {
            plain_columns(ui, 3, |cols| {
                justified = cols[0].layout().horizontal_justify();
            });
        });
        assert!(!justified);
    }

    #[test]
    fn fitted_label_does_not_overflow_narrow_cards() {
        let mut w = 0.0_f32;
        let mut avail = 0.0_f32;
        run_frame(220.0, |ui| {
            avail = ui.available_width();
            w = fitted_label(ui, "+0.00σ  (+0.0 bps) 1234567890", 20.0, 6.0, true, true, Color32::RED)
                .rect
                .width();
        });
        assert!(w <= avail + 1.0, "{w} > {avail}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hhi_gauge_fraction_piecewise_boundaries() {
        assert!((hhi_gauge_fraction(0.0) - 0.0).abs() < 1e-6);
        assert!((hhi_gauge_fraction(750.0) - 0.175).abs() < 1e-6);
        assert!((hhi_gauge_fraction(1_500.0) - 0.35).abs() < 1e-6);
        assert!((hhi_gauge_fraction(2_000.0) - 0.50).abs() < 1e-6);
        assert!((hhi_gauge_fraction(2_500.0) - 0.65).abs() < 1e-6);
        assert!((hhi_gauge_fraction(10_000.0) - 1.0).abs() < 1e-6);
        assert_eq!(hhi_gauge_fraction(f64::NAN), 0.0);
    }

    #[test]
    fn test_institutional_theme_locks_light_canvas_across_system_themes() {
        let ctx = egui::Context::default();
        apply_institutional_theme(&ctx);

        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!ctx.style().visuals.dark_mode);
        assert_eq!(ctx.style().visuals.panel_fill, BG_CANVAS);

        ctx.set_theme(egui::Theme::Dark);
        assert_eq!(ctx.style().visuals.panel_fill, BG_CANVAS);
        assert!(!ctx.style().visuals.dark_mode);
    }
}
