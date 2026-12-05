use crate::stats::online::SignalRegime;
use egui::epaint::Shadow;
use egui::{
    Align2, Area, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Margin, Order, Pos2, Rect,
    RichText, Sense, Stroke, Style, Ui, Vec2, Visuals,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TerminalTheme {
    #[default]
    IceAzureLight,
    DeepSapphireDark,
}

impl TerminalTheme {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::DeepSapphireDark)
    }

    pub fn toggle(&mut self) {
        *self = match *self {
            Self::IceAzureLight => Self::DeepSapphireDark,
            Self::DeepSapphireDark => Self::IceAzureLight,
        };
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::IceAzureLight => "Ice-Azure Light",
            Self::DeepSapphireDark => "Deep Sapphire Dark",
        }
    }

    pub fn toggle_button_label(self) -> &'static str {
        match self {
            Self::IceAzureLight => "Dark Theme (T)",
            Self::DeepSapphireDark => "Light Theme (T)",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_header_bar: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_elevated: Color32,
    pub bg_inset: Color32,
    pub bg_segment_track: Color32,
    pub bg_gold_velvet: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub border_hairline: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_gold_strong: Color32,
    pub accent_gold: Color32,
    pub accent_gold_metallic: Color32,
    pub accent_cyan: Color32,
    pub accent_emerald: Color32,
    pub accent_amber: Color32,
    pub accent_crimson: Color32,
    pub accent_violet: Color32,
    pub accent_rose: Color32,
    pub accent_slate: Color32,
}

pub fn palette_for(dark: bool) -> ThemePalette {
    if dark {
        ThemePalette {
            dark: true,
            bg_canvas: Color32::from_rgb(9, 17, 32),
            bg_header_bar: Color32::from_rgb(13, 24, 45),
            bg_panel: Color32::from_rgb(12, 22, 41),
            bg_card: Color32::from_rgb(17, 30, 55),
            bg_elevated: Color32::from_rgb(25, 44, 78),
            bg_inset: Color32::from_rgb(11, 21, 39),
            bg_segment_track: Color32::from_rgb(11, 20, 37),
            bg_gold_velvet: Color32::from_rgb(20, 36, 66),
            border_subtle: Color32::from_rgb(40, 70, 118),
            border_strong: Color32::from_rgb(82, 148, 250),
            border_hairline: Color32::from_rgb(29, 51, 88),
            text_primary: Color32::from_rgb(234, 244, 255),
            text_secondary: Color32::from_rgb(168, 194, 230),
            text_muted: Color32::from_rgb(114, 144, 186),
            text_gold_strong: Color32::from_rgb(124, 186, 255),
            accent_gold: Color32::from_rgb(76, 152, 255),
            accent_gold_metallic: Color32::from_rgb(96, 168, 255),
            accent_cyan: Color32::from_rgb(44, 198, 242),
            accent_emerald: Color32::from_rgb(34, 208, 148),
            accent_amber: Color32::from_rgb(248, 170, 48),
            accent_crimson: Color32::from_rgb(248, 80, 108),
            accent_violet: Color32::from_rgb(152, 136, 255),
            accent_rose: Color32::from_rgb(236, 98, 162),
            accent_slate: Color32::from_rgb(118, 150, 194),
        }
    } else {
        ThemePalette {
            dark: false,
            bg_canvas: BG_CANVAS,
            bg_header_bar: BG_HEADER_BAR,
            bg_panel: BG_PANEL,
            bg_card: BG_CARD,
            bg_elevated: BG_ELEVATED,
            bg_inset: BG_INSET,
            bg_segment_track: BG_SEGMENT_TRACK,
            bg_gold_velvet: BG_GOLD_VELVET,
            border_subtle: BORDER_SUBTLE,
            border_strong: BORDER_STRONG,
            border_hairline: BORDER_HAIRLINE,
            text_primary: TEXT_PRIMARY,
            text_secondary: TEXT_SECONDARY,
            text_muted: TEXT_MUTED,
            text_gold_strong: TEXT_GOLD_STRONG,
            accent_gold: ACCENT_GOLD,
            accent_gold_metallic: ACCENT_GOLD_METALLIC,
            accent_cyan: ACCENT_CYAN,
            accent_emerald: ACCENT_EMERALD,
            accent_amber: ACCENT_AMBER,
            accent_crimson: ACCENT_CRIMSON,
            accent_violet: ACCENT_VIOLET,
            accent_rose: ACCENT_ROSE,
            accent_slate: Color32::from_rgb(88, 120, 164),
        }
    }
}

pub fn palette(ui: &Ui) -> ThemePalette {
    palette_for(ui.visuals().dark_mode)
}

pub fn palette_ctx(ctx: &egui::Context) -> ThemePalette {
    palette_for(ctx.style().visuals.dark_mode)
}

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
            ToastKind::Success => "Done",
            ToastKind::Info => "Info",
            ToastKind::Error => "Error",
        }
    }
}

fn ambient_shadow(dark: bool) -> Shadow {
    Shadow {
        offset: [0, 3],
        blur: 14,
        spread: 0,
        color: if dark {
            Color32::from_rgba_unmultiplied(0, 4, 14, 110)
        } else {
            Color32::from_rgba_unmultiplied(14, 48, 108, 20)
        },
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

    let pal = palette_ctx(ctx);
    let accent = match toast.kind {
        ToastKind::Success => pal.accent_emerald,
        ToastKind::Info => pal.accent_gold,
        ToastKind::Error => pal.accent_crimson,
    };
    let badge = toast.badge_label();
    let msg = toast.message.clone();
    let rem_frac = toast.remaining_fraction();
    let mut dismiss = false;

    Area::new(Id::new("cmc_floating_toast_overlay"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-20.0_f32, -20.0_f32))
        .show(ctx, |ui| {
            let fill = if pal.dark {
                Color32::from_rgba_unmultiplied(19, 34, 62, 250)
            } else {
                Color32::from_rgba_unmultiplied(240, 247, 255, 252)
            };
            let resp = Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(1.3_f32, pal.border_strong))
                .shadow(Shadow {
                    offset: [0, 6],
                    blur: 20,
                    spread: 0,
                    color: if pal.dark {
                        Color32::from_rgba_unmultiplied(0, 4, 14, 140)
                    } else {
                        Color32::from_rgba_unmultiplied(12, 42, 98, 40)
                    },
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
                                .color(pal.text_primary),
                        );
                        ui.add_space(8.0_f32);
                        ui.label(RichText::new("✕").size(11.0_f32).color(pal.text_muted));
                    });
                    ui.add_space(6.0_f32);
                    let bar_w = ui.available_width().max(140.0_f32);
                    let (bar_rect, _) =
                        ui.allocate_exact_size(Vec2::new(bar_w, 2.5_f32), Sense::hover());
                    ui.painter().rect_filled(
                        bar_rect,
                        CornerRadius::same(2),
                        pal.bg_inset,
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
                .on_hover_text("Click to dismiss notification")
                .clicked()
            {
                dismiss = true;
            }
        });

    if dismiss {
        *toast_slot = None;
    }
}

pub fn apply_default_theme(ctx: &egui::Context) {
    apply_terminal_theme(ctx, TerminalTheme::IceAzureLight);
}

pub fn apply_terminal_theme(ctx: &egui::Context, theme: TerminalTheme) {
    let dark = theme.is_dark();
    let pal = palette_for(dark);
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = dark;
    visuals.override_text_color = Some(pal.text_primary);
    visuals.panel_fill = pal.bg_canvas;
    visuals.window_fill = pal.bg_card;
    visuals.window_stroke = Stroke::new(1.0_f32, pal.border_subtle);
    visuals.window_shadow = ambient_shadow(dark);
    visuals.popup_shadow = ambient_shadow(dark);

    visuals.extreme_bg_color = if dark {
        Color32::from_rgb(8, 15, 29)
    } else {
        Color32::from_rgb(246, 251, 255)
    };
    visuals.faint_bg_color = if dark {
        Color32::from_rgb(14, 25, 47)
    } else {
        Color32::from_rgb(228, 240, 253)
    };
    visuals.code_bg_color = pal.bg_inset;

    visuals.widgets.noninteractive.bg_fill = pal.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = pal.bg_panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(9);

    visuals.widgets.inactive.bg_fill = pal.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = if dark {
        Color32::from_rgb(21, 37, 67)
    } else {
        Color32::from_rgb(214, 231, 250)
    };
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = if dark {
        Color32::from_rgb(33, 59, 104)
    } else {
        Color32::from_rgb(178, 208, 246)
    };
    visuals.widgets.hovered.weak_bg_fill = if dark {
        Color32::from_rgb(28, 50, 88)
    } else {
        Color32::from_rgb(192, 218, 248)
    };
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, pal.accent_gold);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, pal.text_gold_strong);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = if dark {
        Color32::from_rgb(42, 74, 130)
    } else {
        Color32::from_rgb(154, 192, 242)
    };
    visuals.widgets.active.weak_bg_fill = if dark {
        Color32::from_rgb(36, 64, 112)
    } else {
        Color32::from_rgb(168, 202, 245)
    };
    visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, pal.accent_gold);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, pal.text_gold_strong);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.open.bg_stroke = Stroke::new(1.2_f32, pal.accent_gold);
    visuals.widgets.open.fg_stroke = Stroke::new(1.4_f32, pal.text_primary);

    visuals.selection.bg_fill = if dark {
        Color32::from_rgba_unmultiplied(64, 138, 255, 76)
    } else {
        Color32::from_rgba_unmultiplied(36, 108, 236, 56)
    };
    visuals.selection.stroke = Stroke::new(1.2_f32, pal.accent_gold);

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = Vec2::new(8.5_f32, 7.5_f32);
    style.spacing.button_padding = Vec2::new(12.0_f32, 6.0_f32);
    style.spacing.window_margin = Margin::same(14);
    let style_arc = std::sync::Arc::new(style);
    let egui_theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    ctx.set_style_of(egui::Theme::Light, std::sync::Arc::clone(&style_arc));
    ctx.set_style_of(egui::Theme::Dark, style_arc);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
    }));
}

/// Sidebar logo. Geometry and light-theme colours come from `crate::icon`, which also renders
/// the window and `.exe` icons, so all three show the same crest.
pub fn paint_brand_crest(ui: &mut Ui, status_color: Color32) {
    use crate::icon::*;
    let pal = palette(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(CREST_SIZE), Sense::hover());
    let p = ui.painter();
    let corner = |r: f32| CornerRadius::same(r.round() as u8);

    p.rect_filled(rect, corner(CREST_CORNER), pal.bg_card);
    p.rect_stroke(
        rect,
        corner(CREST_CORNER),
        Stroke::new(CREST_BORDER, pal.border_strong),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink(CREST_INSET);
    let [ir, ig, ib] = CREST_INSET_RGB;
    p.rect_filled(
        inner,
        corner(CREST_INSET_CORNER),
        Color32::from_rgba_unmultiplied(
            ir,
            ig,
            ib,
            if pal.dark {
                CREST_INSET_ALPHA_DARK
            } else {
                CREST_INSET_ALPHA_LIGHT
            },
        ),
    );

    let c = rect.center();
    let r = CREST_DIAMOND_R;
    let diamond = vec![
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - r, c.y),
    ];
    p.add(egui::Shape::convex_polygon(
        diamond,
        pal.accent_gold_metallic,
        Stroke::new(CREST_DIAMOND_RIM, pal.accent_gold),
    ));
    p.circle_filled(c, CREST_PIN_R, pal.bg_card);

    let dot_pos = Pos2::new(rect.right() - CREST_DOT_OFFSET, rect.bottom() - CREST_DOT_OFFSET);
    p.circle_filled(dot_pos, CREST_DOT_HALO_R, pal.bg_card);
    p.circle_filled(dot_pos, CREST_DOT_R, status_color);
}

pub fn card_frame() -> Frame {
    card_frame_for(false)
}

pub fn card_frame_in(ui: &Ui) -> Frame {
    card_frame_for(ui.visuals().dark_mode)
}

pub fn card_frame_for(dark: bool) -> Frame {
    let pal = palette_for(dark);
    Frame::NONE
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .shadow(Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: if dark {
                Color32::from_rgba_unmultiplied(0, 4, 14, 90)
            } else {
                Color32::from_rgba_unmultiplied(14, 50, 112, 16)
            },
        })
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(16, 13))
}

pub fn alert_drawer_frame(rule_enabled: bool) -> Frame {
    alert_drawer_frame_for(false, rule_enabled)
}

pub fn alert_drawer_frame_in(ui: &Ui, rule_enabled: bool) -> Frame {
    alert_drawer_frame_for(ui.visuals().dark_mode, rule_enabled)
}

pub fn alert_drawer_frame_for(dark: bool, rule_enabled: bool) -> Frame {
    let pal = palette_for(dark);
    let border = if rule_enabled {
        Stroke::new(1.5_f32, pal.accent_gold)
    } else {
        Stroke::new(1.1_f32, pal.border_strong)
    };
    Frame::NONE
        .fill(pal.bg_gold_velvet)
        .stroke(border)
        .shadow(Shadow {
            offset: [0, 3],
            blur: 12,
            spread: 0,
            color: if dark {
                Color32::from_rgba_unmultiplied(0, 4, 14, 105)
            } else {
                Color32::from_rgba_unmultiplied(16, 58, 128, 22)
            },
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
/// X grid for category charts whose categories sit at x = 1..=n: one mark per category and
/// none in the legend strip, so every category label is drawn whatever the zoom (the default
/// log spacer picked 2.5- or 5-wide steps once the range included the legend headroom).
pub fn category_grid_marks(n: usize) -> impl Fn(egui_plot::GridInput) -> Vec<egui_plot::GridMark> {
    move |_input| {
        (1..=n)
            .map(|i| egui_plot::GridMark {
                value: i as f64,
                step_size: 1.0,
            })
            .collect()
    }
}

/// Screen width reserved for an `egui_plot` legend in the top-right corner.
pub const PLOT_LEGEND_RESERVE_PX: f32 = 210.0;

/// Right-hand x bound that leaves an empty strip of about `legend_px` on the right of a plot
/// whose data spans `min_x..=max_x` and that is `plot_width_px` wide, so the legend no longer
/// covers the newest samples or the last categories. Pass it to `Plot::include_x`.
pub fn legend_headroom_x(min_x: f64, max_x: f64, plot_width_px: f32, legend_px: f32) -> f64 {
    let span = (max_x - min_x).abs().max(1.0);
    let frac = if plot_width_px.is_finite() && plot_width_px > 0.0 {
        (legend_px / plot_width_px).clamp(0.0, 0.45) as f64
    } else {
        0.0
    };
    max_x + span * frac / (1.0 - frac)
}

pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.fonts(|f| {
        f.layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE)
            .size()
            .x
    })
}

/// Columns like [`Ui::columns`] but with a plain (non-justified) top-down layout. egui's
/// columns are `top_down_justified`, which stretches wrapped lines that have few spaces.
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
    let pal = palette(ui);
    let mut changed = false;
    Frame::NONE
        .fill(pal.bg_segment_track)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(3, 3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0_f32;
            ui.horizontal(|ui| {
                for &(val, label) in options {
                    let is_active = *current == val;
                    let fill = if is_active {
                        if pal.dark {
                            pal.bg_elevated
                        } else {
                            pal.bg_card
                        }
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if is_active {
                        Stroke::new(1.1_f32, pal.accent_gold)
                    } else {
                        Stroke::NONE
                    };
                    let text_col = if is_active {
                        pal.text_gold_strong
                    } else {
                        pal.text_secondary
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
    let pal = palette(ui);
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
                .color(pal.text_gold_strong),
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
    let pal = palette(ui);
    let (mark_rect, _) = ui.allocate_exact_size(Vec2::new(3.5_f32, 15.0_f32), Sense::hover());
    ui.painter()
        .rect_filled(mark_rect, CornerRadius::same(2), accent);
    ui.label(
        RichText::new(title)
            .strong()
            .size(13.8_f32)
            .color(pal.text_primary),
    );
}

pub fn gold_action_button(ui: &mut Ui, label: &str, active: bool) -> bool {
    let pal = palette(ui);
    let fill = if pal.dark {
        if active {
            Color32::from_rgb(38, 76, 138)
        } else {
            Color32::from_rgb(24, 48, 88)
        }
    } else if active {
        Color32::from_rgb(174, 206, 248)
    } else {
        Color32::from_rgb(212, 231, 253)
    };
    let stroke = Stroke::new(if active { 1.5_f32 } else { 1.2_f32 }, pal.accent_gold);
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(11.5_f32)
                .strong()
                .color(pal.text_gold_strong),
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
    let pal = palette(ui);
    let extra = if *selected && !configured { 62.0_f32 } else { 0.0_f32 };
    ensure_room_in_row(ui, text_width(ui, label, 11.5_f32) + 44.0_f32 + extra);
    let fill = if *selected {
        Color32::from_rgba_unmultiplied(
            brand_color.r(),
            brand_color.g(),
            brand_color.b(),
            if pal.dark { 46 } else { 26 },
        )
    } else {
        pal.bg_card
    };
    let stroke = if *selected {
        Stroke::new(1.3_f32, brand_color)
    } else {
        Stroke::new(1.0_f32, pal.border_subtle)
    };

    let resp = Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let dot_col = if !*selected {
                    pal.text_muted
                } else if configured {
                    brand_color
                } else {
                    pal.accent_amber
                };
                live_dot(ui, dot_col);
                ui.label(
                    RichText::new(label)
                        .size(11.5_f32)
                        .strong()
                        .color(if *selected { brand_color } else { pal.text_secondary }),
                );
                if *selected && !configured {
                    ui.label(RichText::new("(Setup)").size(10.0_f32).color(pal.accent_amber));
                }
            });
        })
        .response;

    let click_resp = resp
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(if configured {
            "Click to toggle delivery channel on/off (configured)"
        } else {
            "Click to toggle selection — configure token/webhook in '03 Alerts · MCP Hub' to enable delivery."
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
    let pal = palette(ui);
    let tint = Color32::from_rgba_unmultiplied(
        accent.r(),
        accent.g(),
        accent.b(),
        if pal.dark { 24 } else { 13 },
    );
    let border = Color32::from_rgba_unmultiplied(
        accent.r(),
        accent.g(),
        accent.b(),
        if pal.dark { 135 } else { 95 },
    );

    let resp = Frame::NONE
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.1_f32, border))
        .shadow(Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: if pal.dark {
                Color32::from_rgba_unmultiplied(0, 4, 14, 90)
            } else {
                Color32::from_rgba_unmultiplied(14, 50, 112, 17)
            },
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
                                .color(pal.text_primary),
                        );
                        if !subtext.is_empty() {
                            ui.label(RichText::new(subtext).size(11.5_f32).color(pal.text_secondary));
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
    let pal = palette(ui);
    let fill = if active {
        if pal.dark {
            pal.bg_elevated
        } else {
            pal.bg_card
        }
    } else if pal.dark {
        Color32::from_rgba_unmultiplied(17, 30, 55, 165)
    } else {
        Color32::from_rgba_unmultiplied(234, 244, 255, 155)
    };
    let stroke = if active {
        Stroke::new(1.4_f32, pal.accent_gold)
    } else {
        Stroke::new(1.0_f32, pal.border_subtle)
    };

    let resp = Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .shadow(if active {
            Shadow {
                offset: [0, 2],
                blur: 8,
                spread: 0,
                color: if pal.dark {
                    Color32::from_rgba_unmultiplied(0, 4, 14, 100)
                } else {
                    Color32::from_rgba_unmultiplied(16, 58, 128, 22)
                },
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
                        .color(if active { pal.accent_gold } else { pal.text_muted }),
                );
                ui.label(
                    RichText::new(title)
                        .strong()
                        .size(13.0_f32)
                        .color(if active {
                            pal.text_gold_strong
                        } else {
                            pal.text_primary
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
                    .color(if active { pal.text_secondary } else { pal.text_muted }),
            );
        })
        .response;

    if active {
        let spine = Rect::from_min_max(
            egui::pos2(resp.rect.left() + 1.5_f32, resp.rect.top() + 6.0_f32),
            egui::pos2(resp.rect.left() + 5.0_f32, resp.rect.bottom() - 6.0_f32),
        );
        ui.painter()
            .rect_filled(spine, CornerRadius::same(2), pal.accent_gold);
    }

    let click_resp = resp
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if click_resp.hovered() && !active {
        ui.painter().rect_stroke(
            click_resp.rect,
            CornerRadius::same(10),
            Stroke::new(1.2_f32, pal.accent_gold),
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

/// Plain-language explanations shown when hovering a KPI card title.
pub const HELP_VOLUME_Z: &str = "How unusual the latest change in 24h trading volume is, compared with this coin's own recent changes.\n0 sigma = typical, +/-2.5 sigma (default threshold) = rare.\nWelford = long-run baseline (about a day), Roll(N t) = last N samples, MAD = median-based, ignores spikes.\n(1.02x) = current 24h volume versus its average.";
pub const HELP_RETURN_Z: &str = "How unusual the latest price move is, compared with this coin's own recent moves (in bps, 1 bp = 0.01 %).\nMoves are scaled to a 60 s interval so a longer poll does not look like a bigger move.\nWelford / Roll / MAD: the same three baselines as the volume card.";
pub const HELP_REGIME: &str = "A one-word summary of the two scores: Calm, Surge / Drop (price), Vol Burst (volume), Breakout / Selloff (both).\n'ticks' counts the samples behind the baselines; a restarted app restores them from its local database.";
pub const HELP_HHI: &str = "Herfindahl-Hirschman Index: how concentrated 24h volume is across the venues the app can identify.\n0 = spread across many venues, 10,000 = a single venue. 1,500 and 2,500 are the usual 'moderate' and 'high' marks.\n'Low coverage' means identified venues explain under half of CMC's total volume, so treat it as a lower bound.";
pub const HELP_SPREAD: &str = "How far apart the same asset trades (1 bp = 0.01 %).\nCEX = between the centralized exchange books (Binance, Bybit, OKX, Kraken, Bitfinex; USDT books converted to USD) - what you would face when executing.\nAll venues = also the DEX pools, after dropping outliers; DEX pools often hold wrapped tokens (WBTC, WETH) and can sit well off the CEX price, shown separately as DEX Prem/Disc.\nThe bar shows cheapest venue, VWAP and most expensive venue.";
pub const HELP_RISK: &str = "A 0-100 indicator combining spread, concentration and outlier venues. Low / Watch / High are thresholds on this number.\nIt describes market structure right now; it is not a forecast or investment advice.";

/// Help text for a KPI card title, if one is defined.
pub fn kpi_help(title: &str) -> Option<&'static str> {
    if title.starts_with("Log-Volume Z-Score") {
        Some(HELP_VOLUME_Z)
    } else if title.starts_with("Log-Return Z-Score") {
        Some(HELP_RETURN_Z)
    } else if title.starts_with("Signal Regime") {
        Some(HELP_REGIME)
    } else {
        None
    }
}

pub fn kpi_card(
    ui: &mut Ui,
    title: &str,
    value: &str,
    subtitle: &str,
    footer: &str,
    accent: Color32,
) {
    let pal = palette(ui);
    card_frame_in(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(KPI_CARD_MIN_HEIGHT);
        accent_bar(ui, accent);

        let title_resp = ui.label(
            RichText::new(title)
                .size(11.5_f32)
                .strong()
                .color(pal.text_secondary),
        );
        if let Some(help) = kpi_help(title) {
            title_resp.on_hover_text(help);
        }
        ui.add_space(2.0_f32);
        fitted_label(ui, value, 20.0_f32, 12.0_f32, true, true, accent);

        let (rule_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0_f32), Sense::hover());
        ui.painter().line_segment(
            [
                egui::pos2(rule_rect.left(), rule_rect.center().y),
                egui::pos2(rule_rect.right(), rule_rect.center().y),
            ],
            Stroke::new(1.0_f32, pal.border_hairline),
        );

        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).size(11.5_f32).color(pal.text_primary));
        }
        if !footer.is_empty() {
            ui.label(RichText::new(footer).size(10.5_f32).color(pal.text_muted));
        }
    });
}

pub fn status_pill(ui: &mut Ui, text: &str, accent: Color32) {
    let dark = ui.visuals().dark_mode;
    let width = text_width(ui, text, 11.0_f32) + 18.0_f32;
    ensure_room_in_row(ui, width);
    // A pill wider than a whole row is elided (full text on hover) instead of overflowing.
    let max_text_w = (ui.max_rect().width() - 18.0_f32).max(24.0_f32);
    let fill = Color32::from_rgba_unmultiplied(
        accent.r(),
        accent.g(),
        accent.b(),
        if dark { 38 } else { 22 },
    );
    let border = Color32::from_rgba_unmultiplied(
        accent.r(),
        accent.g(),
        accent.b(),
        if dark { 155 } else { 115 },
    );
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

/// Semantic color for a `SignalRegime`: separates bullish (+) vs bearish (-) vs volume-only
/// while letting calm/warmup states recede into a muted slate tone.
pub fn regime_color_pal(pal: ThemePalette, regime: SignalRegime) -> Color32 {
    match regime {
        SignalRegime::BreakoutSurge | SignalRegime::PriceJumpUp => pal.accent_emerald,
        SignalRegime::CapitulationDump | SignalRegime::PriceDropDown => pal.accent_crimson,
        SignalRegime::VolumeBurst | SignalRegime::VolumeDryUp => pal.accent_amber,
        SignalRegime::WatchUp => pal.accent_cyan,
        SignalRegime::WatchDown => pal.accent_rose,
        SignalRegime::WatchVolume => pal.accent_amber,
        SignalRegime::Calm | SignalRegime::Warmup => pal.accent_slate,
    }
}

pub fn regime_color(ui: &Ui, regime: SignalRegime) -> Color32 {
    regime_color_pal(palette(ui), regime)
}

/// Directional signed Z-score color: positive moves are Emerald/Cyan, negative moves are
/// Crimson/Rose, and quiet moves inside normal range stay calm Slate.
pub fn signed_z_color(ui: &Ui, z: f64, threshold: f64, is_volume_only: bool) -> Color32 {
    let pal = palette(ui);
    let abs = z.abs();
    if abs >= threshold {
        if is_volume_only {
            pal.accent_amber
        } else if z >= 0.0 {
            pal.accent_emerald
        } else {
            pal.accent_crimson
        }
    } else if abs >= threshold * 0.72 {
        if is_volume_only {
            pal.accent_amber
        } else if z >= 0.0 {
            pal.accent_cyan
        } else {
            pal.accent_rose
        }
    } else {
        pal.accent_slate
    }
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
    let pal = palette(ui);
    card_frame_in(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.add_space(36.0_f32);
            ui.spinner();
            ui.add_space(10.0_f32);
            ui.label(
                RichText::new(title)
                    .strong()
                    .size(14.5_f32)
                    .color(pal.text_primary),
            );
            ui.label(RichText::new(subtitle).size(12.0_f32).color(pal.text_secondary));
            ui.add_space(36.0_f32);
        });
    });
}

/// Dual-channel meter in a compact `82x15` pill:
/// - Upper lane: signed Price Return Z (right = Emerald up, left = Crimson down)
/// - Lower lane: Volume Z surge intensity bar (Amber/Gold)
pub fn dual_signal_meter(
    ui: &mut Ui,
    price_z: f64,
    vol_z: f64,
    threshold: f64,
    hover_detail: &str,
) {
    let pal = palette(ui);
    let desired = Vec2::new(82.0_f32, 15.5_f32);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(5), pal.bg_inset);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, pal.border_subtle),
        egui::StrokeKind::Inside,
    );

    let center_x = rect.center().x;
    let max_scale = (threshold * 1.6).max(4.0);
    let half_w = rect.width() * 0.5_f32 - 2.5_f32;

    // Upper lane: directional price return Z
    let p_norm = (price_z / max_scale).clamp(-1.0, 1.0) as f32;
    let p_col = signed_z_color(ui, price_z, threshold, false);
    let top_y0 = rect.top() + 2.0_f32;
    let top_y1 = rect.top() + 9.6_f32;
    let p_rect = if p_norm >= 0.0 {
        Rect::from_min_max(
            egui::pos2(center_x, top_y0),
            egui::pos2(center_x + (p_norm * half_w).max(1.2_f32), top_y1),
        )
    } else {
        Rect::from_min_max(
            egui::pos2(center_x + (p_norm * half_w).min(-1.2_f32), top_y0),
            egui::pos2(center_x, top_y1),
        )
    };
    painter.rect_filled(p_rect, CornerRadius::same(2), p_col);

    // Lower lane: volume burst intensity (centered symmetric or directional)
    let v_norm = (vol_z.abs() / max_scale).clamp(0.0, 1.0) as f32;
    let v_col = if vol_z.abs() >= threshold {
        pal.accent_amber
    } else if vol_z.abs() >= threshold * 0.72 {
        pal.accent_gold_metallic
    } else {
        Color32::from_rgba_unmultiplied(
            pal.accent_slate.r(),
            pal.accent_slate.g(),
            pal.accent_slate.b(),
            135,
        )
    };
    let bot_y0 = rect.bottom() - 4.4_f32;
    let bot_y1 = rect.bottom() - 1.6_f32;
    let v_w = (v_norm * (rect.width() - 5.0_f32)).max(2.0_f32);
    let v_rect = Rect::from_min_max(
        egui::pos2(rect.left() + 2.5_f32, bot_y0),
        egui::pos2(rect.left() + 2.5_f32 + v_w, bot_y1),
    );
    painter.rect_filled(v_rect, CornerRadius::same(1), v_col);

    // Threshold markers on price lane
    let t_frac = (threshold / max_scale).clamp(0.0, 1.0) as f32;
    let t_dx = t_frac * half_w;
    for sign in [-1.0_f32, 1.0_f32] {
        let tx = center_x + sign * t_dx;
        painter.line_segment(
            [egui::pos2(tx, top_y0), egui::pos2(tx, top_y1)],
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(
                    pal.accent_amber.r(),
                    pal.accent_amber.g(),
                    pal.accent_amber.b(),
                    165,
                ),
            ),
        );
    }
    painter.line_segment(
        [
            egui::pos2(center_x, rect.top() + 1.0_f32),
            egui::pos2(center_x, top_y1 + 0.5_f32),
        ],
        Stroke::new(1.0_f32, pal.border_strong),
    );

    if !hover_detail.is_empty() {
        resp.on_hover_text(hover_detail);
    }
}

pub fn zscore_meter(ui: &mut Ui, z: f64, threshold: f64, hover_detail: &str) {
    let pal = palette(ui);
    let desired = Vec2::new(82.0_f32, 13.5_f32);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(5), pal.bg_inset);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, pal.border_subtle),
        egui::StrokeKind::Inside,
    );

    let center_x = rect.center().x;
    let max_scale = (threshold * 1.6).max(4.0);
    let norm = (z / max_scale).clamp(-1.0, 1.0) as f32;
    let half_w = rect.width() * 0.5_f32;

    let fill_color = signed_z_color(ui, z, threshold, false);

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
            Stroke::new(
                1.1_f32,
                Color32::from_rgba_unmultiplied(
                    pal.accent_amber.r(),
                    pal.accent_amber.g(),
                    pal.accent_amber.b(),
                    165,
                ),
            ),
        );
    }

    painter.line_segment(
        [
            egui::pos2(center_x, rect.top() + 0.5_f32),
            egui::pos2(center_x, rect.bottom() - 0.5_f32),
        ],
        Stroke::new(1.1_f32, pal.border_strong),
    );

    if !hover_detail.is_empty() {
        resp.on_hover_text(hover_detail);
    }
}

/// Inline lightweight sparkline with endpoint pulse and optional anomaly-tick dots.
pub fn mini_sparkline(
    ui: &mut Ui,
    values: &[f64],
    anomaly_flags: Option<&[bool]>,
    size: Vec2,
    hover_text: &str,
) {
    let pal = palette(ui);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();

    if values.len() < 2 {
        let mid_y = rect.center().y;
        p.line_segment(
            [
                egui::pos2(rect.left() + 2.0, mid_y),
                egui::pos2(rect.right() - 2.0, mid_y),
            ],
            Stroke::new(1.0_f32, pal.border_hairline),
        );
        if let Some(&only) = values.first() {
            if only.is_finite() {
                p.circle_filled(rect.center(), 2.2, pal.accent_slate);
            }
        }
        if !hover_text.is_empty() {
            resp.on_hover_text(hover_text);
        }
        return;
    }

    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &v in values {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return;
    }

    let first = values[0];
    let last = *values.last().unwrap_or(&first);
    let rel_move = if first.abs() > 1e-12 {
        (last - first) / first.abs()
    } else {
        0.0
    };
    let line_col = if rel_move > 0.0004 {
        pal.accent_emerald
    } else if rel_move < -0.0004 {
        pal.accent_crimson
    } else {
        pal.accent_slate
    };

    let pad_x = 3.0_f32;
    let pad_y = 3.0_f32;
    let inner_w = (rect.width() - pad_x * 2.0).max(4.0);
    let inner_h = (rect.height() - pad_y * 2.0).max(4.0);
    let span = (hi - lo).max(first.abs() * 1e-5).max(1e-12);
    let n = values.len();

    let mut pts = Vec::with_capacity(n);
    for (i, &v) in values.iter().enumerate() {
        let tx = i as f32 / (n - 1) as f32;
        let ty = ((v - lo) / span).clamp(0.0, 1.0) as f32;
        let x = rect.left() + pad_x + tx * inner_w;
        let y = rect.bottom() - pad_y - ty * inner_h;
        pts.push(egui::pos2(x, y));
    }

    // Subtle baseline at starting price
    let base_ty = ((first - lo) / span).clamp(0.0, 1.0) as f32;
    let base_y = rect.bottom() - pad_y - base_ty * inner_h;
    p.line_segment(
        [
            egui::pos2(rect.left() + pad_x, base_y),
            egui::pos2(rect.right() - pad_x, base_y),
        ],
        Stroke::new(0.8_f32, pal.border_hairline),
    );

    p.add(egui::Shape::line(pts.clone(), Stroke::new(1.55_f32, line_col)));

    if let Some(flags) = anomaly_flags {
        for (i, &flagged) in flags.iter().enumerate().take(pts.len()) {
            if flagged {
                p.circle_filled(pts[i], 2.1, pal.accent_amber);
            }
        }
    }

    if let Some(&end_pt) = pts.last() {
        p.circle_filled(
            end_pt,
            3.6,
            Color32::from_rgba_unmultiplied(line_col.r(), line_col.g(), line_col.b(), 56),
        );
        p.circle_filled(end_pt, 2.0, line_col);
    }

    if !hover_text.is_empty() {
        resp.on_hover_text(hover_text);
    }
}

/// Compact market-breadth bar (Advancing | Flat | Declining) for instant sentiment intuition.
pub fn breadth_bar(
    ui: &mut Ui,
    advancing: usize,
    flat: usize,
    declining: usize,
    width: f32,
    hover_text: &str,
) {
    ensure_room_in_row(ui, width + 6.0);
    let pal = palette(ui);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 9.5_f32), Sense::hover());
    let total = (advancing + flat + declining).max(1) as f32;
    let w_up = rect.width() * (advancing as f32 / total);
    let w_flat = rect.width() * (flat as f32 / total);
    let p = ui.painter();

    p.rect_filled(rect, CornerRadius::same(4), pal.bg_inset);
    if w_up > 0.5 {
        p.rect_filled(
            Rect::from_min_max(rect.min, egui::pos2(rect.left() + w_up, rect.bottom())),
            CornerRadius::same(3),
            pal.accent_emerald,
        );
    }
    if w_flat > 0.5 {
        p.rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.left() + w_up, rect.top()),
                egui::pos2(rect.left() + w_up + w_flat, rect.bottom()),
            ),
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(
                pal.accent_slate.r(),
                pal.accent_slate.g(),
                pal.accent_slate.b(),
                130,
            ),
        );
    }
    if declining > 0 {
        p.rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.left() + w_up + w_flat, rect.top()),
                rect.max,
            ),
            CornerRadius::same(3),
            pal.accent_crimson,
        );
    }
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(0.9_f32, pal.border_subtle),
        egui::StrokeKind::Inside,
    );
    if !hover_text.is_empty() {
        resp.on_hover_text(hover_text);
    }
}

/// Directional delta badge (e.g. `+12.4 bps ▲` or `-85 ▼`) where `higher_is_worse` controls
/// whether increases are colored cautionary (Crimson/Amber) or positive (Emerald).
pub fn delta_pill(
    ui: &mut Ui,
    delta: f64,
    unit: &str,
    decimals: usize,
    higher_is_worse: bool,
    epsilon: f64,
) {
    let pal = palette(ui);
    if !delta.is_finite() || delta.abs() < epsilon {
        status_pill(ui, &format!("Δ Flat{unit}"), pal.accent_slate);
        return;
    }
    let arrow = if delta > 0.0 { "▲" } else { "▼" };
    let worse = (delta > 0.0) == higher_is_worse;
    let col = if worse {
        pal.accent_crimson
    } else {
        pal.accent_emerald
    };
    let txt = format!("Δ {delta:+.prec$}{unit} {arrow}", prec = decimals);
    status_pill(ui, &txt, col);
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
    let pal = palette(ui);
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
        Color32::from_rgba_unmultiplied(13, 154, 102, if pal.dark { 72 } else { 54 }),
    );
    p.rect_filled(
        Rect::from_min_max(egui::pos2(x15, bar_rect.top()), egui::pos2(x25, bar_rect.bottom())),
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(212, 124, 18, if pal.dark { 76 } else { 58 }),
    );
    p.rect_filled(
        Rect::from_min_max(egui::pos2(x25, bar_rect.top()), bar_rect.max),
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(216, 48, 74, if pal.dark { 68 } else { 48 }),
    );

    for div_x in [x15, x25] {
        p.line_segment(
            [
                egui::pos2(div_x, bar_rect.top()),
                egui::pos2(div_x, bar_rect.bottom()),
            ],
            Stroke::new(1.0_f32, pal.border_strong),
        );
    }

    p.rect_stroke(
        bar_rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, pal.border_subtle),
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
        Stroke::new(4.0_f32, pal.bg_card),
    );
    p.line_segment(
        [
            egui::pos2(needle_x, bar_rect.top() - 2.0_f32),
            egui::pos2(needle_x, bar_rect.bottom() + 2.0_f32),
        ],
        Stroke::new(2.2_f32, pal.text_primary),
    );

    // Precision triangular pointer cap
    let pointer = vec![
        Pos2::new(needle_x - 3.6_f32, full_rect.top()),
        Pos2::new(needle_x + 3.6_f32, full_rect.top()),
        Pos2::new(needle_x, bar_rect.top() + 1.5_f32),
    ];
    p.add(egui::Shape::convex_polygon(pointer, pal.accent_gold, Stroke::NONE));

    let font = FontId::monospace(9.0_f32);
    let label_y = bar_rect.bottom() + 2.0_f32;
    p.text(
        egui::pos2(bar_rect.left(), label_y),
        Align2::LEFT_TOP,
        "0",
        font.clone(),
        pal.text_muted,
    );
    p.text(
        egui::pos2(x15, label_y),
        Align2::CENTER_TOP,
        "1,500",
        font.clone(),
        pal.accent_emerald,
    );
    p.text(
        egui::pos2(x25, label_y),
        Align2::CENTER_TOP,
        "2,500",
        font.clone(),
        pal.accent_amber,
    );
    p.text(
        egui::pos2(bar_rect.right(), label_y),
        Align2::RIGHT_TOP,
        "10,000",
        font,
        pal.text_muted,
    );

    resp.on_hover_text(format!(
        "Liquidity Concentration Scale (DOJ/FTC HHI Thresholds)\n• Green (< 1,500): Competitive\n• Amber (1,500 ~ 2,500): Moderate Concentration\n• Red (> 2,500): Highly Concentrated\nCurrent: {hhi_10000:.0} / 10,000"
    ));
}

pub fn sortable_header(ui: &mut Ui, label: &str, active: bool, desc: bool) -> bool {
    let pal = palette(ui);
    let text = if active {
        format!("{label} {}", if desc { "▼" } else { "▲" })
    } else {
        format!("{label} ↕")
    };
    let color = if active { pal.accent_gold } else { pal.text_secondary };
    ui.add(
        egui::Button::new(RichText::new(text).size(11.5_f32).strong().color(color)).frame(false),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .on_hover_text("Click to toggle sort order")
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
        (Mode::A, "Dual Individual Comparison Chart Mode"),
        (Mode::B, "Multi-Asset Z-Score Comparison Chart Mode"),
        (Mode::C, "Relative Return (%) Comparison Chart Mode"),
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
                                let _ = ui.button(format!("Asset Chip {i}"));
                            }
                        },
                        |ui| {
                            let _ = ui.button("Refresh Live");
                            let _ = ui.button("Export JSON");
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
                            let _ = ui.label("Live Surveillance Watchlist");
                        },
                        |ui| {
                            let _ = ui.label("+Compare · Click to Select");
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
                    for t in ["Insufficient Coverage", "2 Outlier Pools", "RWA · Tokenized Gold"] {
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
    fn test_tab01_kpi_titles_have_help() {
        for t in [
            "Log-Volume Z-Score (Cumul. / Rolling)",
            "Log-Return Z-Score (Trend-Neutral)",
            "Signal Regime & Warm-Start History",
        ] {
            assert!(kpi_help(t).is_some(), "{t}");
        }
        assert!(kpi_help("Something else").is_none());
    }

    #[test]
    fn test_category_grid_marks_one_per_category() {
        let marks = category_grid_marks(3)(egui_plot::GridInput {
            bounds: (0.0, 12.0),
            base_step_size: 0.1,
        });
        let values: Vec<f64> = marks.iter().map(|m| m.value).collect();
        assert_eq!(values, vec![1.0, 2.0, 3.0]);
        assert!(marks.iter().all(|m| m.step_size == 1.0));
    }

    #[test]
    fn test_legend_headroom_reserves_the_legend_share_of_the_width() {
        // 1000 px plot, 210 px legend: data must end at 79 % of the visible span.
        let right = legend_headroom_x(0.0, 100.0, 1000.0, PLOT_LEGEND_RESERVE_PX);
        let data_share = 100.0 / right;
        assert!((data_share - 0.79).abs() < 1e-6, "{data_share}");
        // Very narrow plots keep at least 55 % for data.
        let narrow = legend_headroom_x(0.0, 10.0, 200.0, PLOT_LEGEND_RESERVE_PX);
        assert!((10.0 / narrow - 0.55).abs() < 1e-6);
        // Degenerate width or a single point never produce NaN or shrink the range.
        assert_eq!(legend_headroom_x(5.0, 5.0, 0.0, PLOT_LEGEND_RESERVE_PX), 5.0);
        assert!(legend_headroom_x(5.0, 5.0, 800.0, PLOT_LEGEND_RESERVE_PX) > 5.0);
    }

    #[test]
    fn test_app_icon_colours_match_light_palette_sidebar_crest() {
        use crate::icon::*;
        let rgb = |c: Color32| [c.r(), c.g(), c.b()];
        let pal = palette_for(false);
        assert_eq!(CREST_CARD_RGB, rgb(pal.bg_card));
        assert_eq!(CREST_BORDER_RGB, rgb(pal.border_strong));
        assert_eq!(CREST_DIAMOND_RGB, rgb(pal.accent_gold_metallic));
        assert_eq!(CREST_DIAMOND_RIM_RGB, rgb(pal.accent_gold));
        assert_eq!(CREST_STATUS_RGB, rgb(pal.accent_emerald));
    }

    #[test]
    fn test_institutional_theme_locks_light_canvas_across_system_themes() {
        let ctx = egui::Context::default();
        apply_default_theme(&ctx);

        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!ctx.style().visuals.dark_mode);
        assert_eq!(ctx.style().visuals.panel_fill, BG_CANVAS);

        ctx.set_theme(egui::Theme::Dark);
        assert_eq!(ctx.style().visuals.panel_fill, BG_CANVAS);
        assert!(!ctx.style().visuals.dark_mode);
    }

    #[test]
    fn test_deep_sapphire_dark_theme_toggle_locks_dark_visuals() {
        let ctx = egui::Context::default();
        let mut t = TerminalTheme::IceAzureLight;
        t.toggle();
        assert_eq!(t, TerminalTheme::DeepSapphireDark);
        apply_terminal_theme(&ctx, t);
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(ctx.style().visuals.panel_fill, palette_for(true).bg_canvas);
    }
}
