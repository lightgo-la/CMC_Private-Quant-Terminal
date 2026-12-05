use crate::data::cmc_client::normalize_watch_symbols;
use crate::alerts::{
    AlertChannelsConfig, AlertDeliveryRecord, ChannelKind, CustomAlertRule, WhatsAppProvider,
};
use crate::data::credit_budget::{self, BudgetPlan};
use crate::data::models::{AnomalyEvent, CmcKeyInfo};
use crate::mcp::BridgeBindState;
use crate::stats::online::AssetAnomalyTracker;
use crate::ui::custom_alerts::render_custom_alerts_card;
use crate::ui::theme::{
    accent_bar, buttons_room, card_frame_in, gold_action_button, insight_banner,
    leading_trailing_row, live_dot, palette, plain_columns, section_heading, segmented_control,
    status_pill, ToastKind, ToastNotice, ACCENT_DISCORD, ACCENT_TELEGRAM, ACCENT_WHATSAPP,
};
use crate::ui::{format_price, format_timestamp_hms, format_usd_compact};
use egui::{CornerRadius, CursorIcon, Id, Key, Margin, ProgressBar, RichText, ScrollArea, Stroke, Ui};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightInspectorTab {
    AlertLogs,
    AnomalyTimeline,
    McpJsonPayload,
}

/// Below this content width the two-column layout stacks vertically.
const STACK_BELOW_WIDTH: f32 = 1_000.0;

pub struct HubViewContext<'a> {
    pub has_api_key: bool,
    pub api_key: &'a mut String,
    pub focus_api_key: bool,
    pub key_info: Option<&'a CmcKeyInfo>,
    pub last_latency_ms: Option<u128>,
    pub poll_interval_secs: &'a mut f32,
    pub liquidity_interval_secs: &'a mut f32,
    /// Liquidity auto-refresh runs only while the liquidity alert rule is enabled.
    pub liquidity_auto_refresh: bool,
    /// Extra Tab 01 watchlist symbols, as typed.
    pub extra_watch_symbols: &'a mut String,
    pub budget: BudgetPlan,
    pub custom_rules: &'a mut Vec<CustomAlertRule>,
    pub trackers: &'a [AssetAnomalyTracker],
    pub default_symbol: &'a str,
    pub z_threshold: f64,
    pub anomalies: &'a VecDeque<AnomalyEvent>,
    pub cached_mcp_json: &'a str,
    pub mcp_port: u16,
    pub mcp_bind_state: &'a BridgeBindState,
    pub channels: &'a mut AlertChannelsConfig,
    pub delivery_logs: &'a VecDeque<AlertDeliveryRecord>,
    pub sqlite_db_label: &'a str,
}

#[derive(Default)]
pub struct McpSettingsActions {
    pub reconnect_api: bool,
    pub clear_anomalies: bool,
    pub clear_delivery_logs: bool,
    pub save_mcp_json: bool,
    pub reset_stats: bool,
    pub poll_interval_changed: bool,
    pub channels_changed: bool,
    pub test_single_channel: Option<ChannelKind>,
    pub jump_to_symbol: Option<(String, String)>,
    pub new_toast: Option<ToastNotice>,
    pub custom_rules_changed: bool,
    pub touched_custom_rule_ids: Vec<u64>,
    pub watchlist_changed: bool,
}

pub fn render_mcp_settings_tab(ui: &mut Ui, ctx: HubViewContext<'_>) -> McpSettingsActions {
    let mut actions = McpSettingsActions::default();

    let min_interval = credit_budget::MIN_INTERVAL_SECS as f32;
    for v in [&mut *ctx.poll_interval_secs, &mut *ctx.liquidity_interval_secs] {
        if !v.is_finite() || *v < min_interval {
            *v = min_interval;
            actions.poll_interval_changed = true;
        }
    }

    let pal = palette(ui);
    let ready_ch = ctx.channels.ready_count();
    let (banner_accent, badge_text, subtext) = match ctx.mcp_bind_state {
        BridgeBindState::Listening => (
            if ready_ch > 0 {
                pal.accent_emerald
            } else {
                pal.accent_gold
            },
            format!("{ready_ch} Channel(s) Ready · MCP :{}", ctx.mcp_port),
            format!(
                "Anomaly (|Z| ≥ {:.1}σ) and liquidity box-plot triggers push instantly to configured messengers; local MCP bridge (127.0.0.1:{}) is listening.",
                ctx.z_threshold, ctx.mcp_port
            ),
        ),
        BridgeBindState::Starting => (
            pal.accent_gold,
            format!("{ready_ch} Channel(s) · MCP Starting"),
            "Initializing local MCP bridge socket.".to_string(),
        ),
        BridgeBindState::Failed(err) => (
            pal.accent_amber,
            format!("{ready_ch} Channel(s) · MCP Port Conflict"),
            format!("Messenger alerts remain active. Local MCP port notice: {err}"),
        ),
    };

    insight_banner(
        ui,
        banner_accent,
        &badge_text,
        "Multichannel Messenger Alert Hub & Local LLM Bridge",
        &subtext,
        |ui| {
            if ui
                .button("Copy MCP JSON")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                ui.ctx().copy_text(ctx.cached_mcp_json.to_string());
                actions.new_toast = Some(ToastNotice::new(
                    "Copied MCP context JSON to clipboard.",
                    ToastKind::Success,
                ));
            }
            if ui
                .button("Save JSON File")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.save_mcp_json = true;
            }
        },
    );

    ui.add_space(9.0_f32);

    let custom = render_custom_alerts_card(
        ui,
        ctx.custom_rules,
        ctx.trackers,
        ctx.channels,
        ctx.default_symbol,
    );
    actions.custom_rules_changed = custom.changed;
    actions.touched_custom_rule_ids = custom.touched_rule_ids;

    ui.add_space(9.0_f32);

    // Two columns need ~1,000 px; below that the cards stack so neither is squeezed under
    // its content width (which made the left card run underneath the right one).
    let stacked = ui.available_width() < STACK_BELOW_WIDTH;
    let mut render_left = |ui: &mut Ui, actions: &mut McpSettingsActions| {
        render_messenger_channels_card(ui, ctx.channels, actions);
        ui.add_space(9.0_f32);
        render_cmc_api_and_mcp_card(
            ui,
            CmcCardInput {
                has_api_key: ctx.has_api_key,
                api_key: ctx.api_key,
                focus_api_key: ctx.focus_api_key,
                key_info: ctx.key_info,
                last_latency_ms: ctx.last_latency_ms,
                poll_interval_secs: ctx.poll_interval_secs,
                liquidity_interval_secs: ctx.liquidity_interval_secs,
                liquidity_auto_refresh: ctx.liquidity_auto_refresh,
                extra_watch_symbols: ctx.extra_watch_symbols,
                budget: ctx.budget,
                mcp_port: ctx.mcp_port,
                sqlite_db_label: ctx.sqlite_db_label,
            },
            actions,
        );
    };
    let render_right = |ui: &mut Ui, actions: &mut McpSettingsActions| {
        render_right_inspector_card(
            ui,
            ctx.delivery_logs,
            ctx.anomalies,
            ctx.cached_mcp_json,
            actions,
        );
    };
    if stacked {
        render_left(ui, &mut actions);
        ui.add_space(9.0_f32);
        render_right(ui, &mut actions);
    } else {
        plain_columns(ui, 2, |cols| {
            render_left(&mut cols[0], &mut actions);
            render_right(&mut cols[1], &mut actions);
        });
    }

    actions
}

fn render_messenger_channels_card(
    ui: &mut Ui,
    channels: &mut AlertChannelsConfig,
    actions: &mut McpSettingsActions,
) {
    let tab_id = Id::new("messenger_config_subtab");
    let mut active_ch: ChannelKind = ui
        .data(|d| d.get_temp(tab_id))
        .unwrap_or(ChannelKind::Telegram);

    let reveal_id = Id::new("messenger_reveal_secrets");
    let mut reveal_secrets: bool = ui.data(|d| d.get_temp(reveal_id)).unwrap_or(false);

    let pal = palette(ui);
    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold);
        leading_trailing_row(
            ui,
            "messenger_card_head",
            220.0_f32,
            |ui| {
                section_heading(
                    ui,
                    "Messenger Alert Channels (Telegram · Discord · WhatsApp)",
                    pal.accent_gold,
                );
                status_pill(ui, "OS Credential Vault", pal.accent_emerald);
            },
            |ui| {
                if ui
                    .small_button(if reveal_secrets {
                        "Hide Tokens"
                    } else {
                        "Show Tokens"
                    })
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    reveal_secrets = !reveal_secrets;
                    ui.data_mut(|d| d.insert_temp(reveal_id, reveal_secrets));
                }
            },
        );

        ui.add_space(5.0_f32);

        let tg_lbl = if channels.telegram.is_ready() {
            "Telegram (Ready)"
        } else {
            "Telegram"
        };
        let dc_lbl = if channels.discord.is_ready() {
            "Discord (Ready)"
        } else {
            "Discord"
        };
        let wa_lbl = if channels.whatsapp.is_ready() {
            "WhatsApp (Ready)"
        } else {
            "WhatsApp"
        };
        if segmented_control(
            ui,
            &mut active_ch,
            &[
                (ChannelKind::Telegram, tg_lbl),
                (ChannelKind::Discord, dc_lbl),
                (ChannelKind::WhatsApp, wa_lbl),
            ],
        ) {
            ui.data_mut(|d| d.insert_temp(tab_id, active_ch));
        }

        ui.add_space(4.0_f32);

        match active_ch {
            ChannelKind::Telegram => {
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(
                            &mut channels.telegram.enabled,
                            RichText::new("Enable Telegram Bot Alerts").strong(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    status_pill(
                        ui,
                        if channels.telegram.is_ready() {
                            "Ready"
                        } else if channels.telegram.is_configured() {
                            "Standby"
                        } else {
                            "Credentials Needed"
                        },
                        if channels.telegram.is_ready() {
                            ACCENT_TELEGRAM
                        } else {
                            pal.text_muted
                        },
                    );
                });
                ui.label(
                    RichText::new("Enter your BotFather token and the destination personal or group Chat ID.")
                        .size(11.0_f32)
                        .color(pal.text_muted),
                );
                ui.add_space(4.0_f32);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Bot Token:").size(11.5_f32).color(pal.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.telegram.bot_token)
                                .password(!reveal_secrets)
                                .desired_width(ui.available_width())
                                .hint_text("e.g. 123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Chat ID:    ").size(11.5_f32).color(pal.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.telegram.chat_id)
                                .desired_width((ui.available_width() - buttons_room(ui, &["Test Telegram"])).max(120.0_f32))
                                .hint_text("e.g. -100192837465 or personal Chat ID"),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if gold_action_button(ui, "Test Telegram", false) {
                        actions.test_single_channel = Some(ChannelKind::Telegram);
                    }
                });
            }
            ChannelKind::Discord => {
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(
                            &mut channels.discord.enabled,
                            RichText::new("Enable Discord Rich Embed Webhook").strong(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    status_pill(
                        ui,
                        if channels.discord.is_ready() {
                            "Ready"
                        } else if channels.discord.is_configured() {
                            "Standby"
                        } else {
                            "URL Needed"
                        },
                        if channels.discord.is_ready() {
                            ACCENT_DISCORD
                        } else {
                            pal.text_muted
                        },
                    );
                });
                ui.label(
                    RichText::new("Register a webhook URL from Discord Channel Settings → Integrations → Webhooks.")
                        .size(11.0_f32)
                        .color(pal.text_muted),
                );
                ui.add_space(4.0_f32);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Webhook:").size(11.5_f32).color(pal.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.discord.webhook_url)
                                .password(!reveal_secrets)
                                .desired_width((ui.available_width() - buttons_room(ui, &["Test Discord"])).max(120.0_f32))
                                .hint_text("https://discord.com/api/webhooks/..."),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if gold_action_button(ui, "Test Discord", false) {
                        actions.test_single_channel = Some(ChannelKind::Discord);
                    }
                });
            }
            ChannelKind::WhatsApp => {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(
                            &mut channels.whatsapp.enabled,
                            RichText::new("Enable WhatsApp Live Alerts").strong(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if segmented_control(
                        ui,
                        &mut channels.whatsapp.provider,
                        &[
                            (WhatsAppProvider::CallMeBotOrWebhook, "CallMeBot / Webhook"),
                            (WhatsAppProvider::MetaCloudApi, "Meta Cloud API"),
                        ],
                    ) {
                        actions.channels_changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Recipient:").size(11.5_f32).color(pal.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.whatsapp.recipient_phone)
                                .desired_width(155.0_f32)
                                .hint_text("With country code (e.g. 14155552671)"),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if channels.whatsapp.provider == WhatsAppProvider::MetaCloudApi {
                        ui.label(RichText::new("Phone ID:").size(11.5_f32).color(pal.text_secondary));
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut channels.whatsapp.phone_number_id)
                                    .desired_width(ui.available_width())
                                    .hint_text("Meta Phone Number ID"),
                            )
                            .changed()
                        {
                            actions.channels_changed = true;
                        }
                    }
                });

                if channels.whatsapp.provider == WhatsAppProvider::MetaCloudApi {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Template:").size(11.5_f32).color(pal.text_secondary));
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut channels.whatsapp.meta_template_name)
                                    .desired_width(150.0_f32)
                                    .hint_text("Approved template name"),
                            )
                            .on_hover_text(
                                "Meta only delivers business-initiated messages outside the 24h window via approved templates.\n\
                                 Create a template with one {{1}} body variable and enter its name here. Leave blank for plain text.",
                            )
                            .changed()
                        {
                            actions.channels_changed = true;
                        }
                        ui.label(RichText::new("Lang:").size(11.5_f32).color(pal.text_secondary));
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut channels.whatsapp.meta_template_lang)
                                    .desired_width(48.0_f32)
                                    .hint_text("en"),
                            )
                            .changed()
                        {
                            actions.channels_changed = true;
                        }
                    });
                    if channels.whatsapp.meta_template_name.trim().is_empty() {
                        ui.label(
                            RichText::new("Without a template, messages only deliver if the recipient messaged within the last 24 hours.")
                                .size(10.5_f32)
                                .color(pal.accent_amber),
                        );
                    }
                }

                ui.horizontal(|ui| {
                    let (key_label, key_hint) = match channels.whatsapp.provider {
                        WhatsAppProvider::MetaCloudApi => {
                            ("Bearer Token:", "Meta Graph API Access Token")
                        }
                        WhatsAppProvider::CallMeBotOrWebhook => (
                            "Key/Webhook:",
                            "CallMeBot API Key or custom https:// webhook URL",
                        ),
                    };
                    ui.label(RichText::new(key_label).size(11.5_f32).color(pal.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.whatsapp.api_key_or_token)
                                .password(!reveal_secrets)
                                .desired_width((ui.available_width() - buttons_room(ui, &["Test WhatsApp"])).max(115.0_f32))
                                .hint_text(key_hint),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if gold_action_button(ui, "Test WhatsApp", false) {
                        actions.test_single_channel = Some(ChannelKind::WhatsApp);
                    }
                });
            }
        }
    });
}

struct CmcCardInput<'a> {
    has_api_key: bool,
    api_key: &'a mut String,
    focus_api_key: bool,
    key_info: Option<&'a CmcKeyInfo>,
    last_latency_ms: Option<u128>,
    poll_interval_secs: &'a mut f32,
    liquidity_interval_secs: &'a mut f32,
    liquidity_auto_refresh: bool,
    extra_watch_symbols: &'a mut String,
    budget: BudgetPlan,
    mcp_port: u16,
    sqlite_db_label: &'a str,
}

fn render_cmc_api_and_mcp_card(
    ui: &mut Ui,
    input: CmcCardInput<'_>,
    actions: &mut McpSettingsActions,
) {
    let pal = palette(ui);
    let rest_anom_url = format!("http://127.0.0.1:{}/mcp/anomalies", input.mcp_port);
    let rest_liq_url = format!("http://127.0.0.1:{}/mcp/liquidity", input.mcp_port);
    let rpc_url = format!("http://127.0.0.1:{}/mcp", input.mcp_port);

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold_metallic);
        ui.horizontal_wrapped(|ui| {
            section_heading(
                ui,
                "CoinMarketCap API · Credit Budget & MCP Endpoints",
                pal.accent_gold_metallic,
            );
            status_pill(
                ui,
                if input.has_api_key {
                    "CMC LIVE ONLY"
                } else {
                    "API Key Required"
                },
                if input.has_api_key {
                    pal.accent_emerald
                } else {
                    pal.accent_amber
                },
            );
        });
        ui.add_space(4.0_f32);

        let show_key_id = Id::new("mcp_settings_reveal_api_key");
        let mut reveal_key: bool = ui.data(|d| d.get_temp(show_key_id)).unwrap_or(false);

        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(input.api_key)
                    .password(!reveal_key)
                    .desired_width((ui.available_width() - buttons_room(ui, &["Show", "Apply"])).max(120.0_f32))
                    .hint_text("Enter X-CMC_PRO_API_KEY"),
            );
            if input.focus_api_key {
                resp.request_focus();
            }
            if ui
                .button(if reveal_key { "Hide" } else { "Show" })
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                reveal_key = !reveal_key;
                ui.data_mut(|d| d.insert_temp(show_key_id, reveal_key));
            }
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter
                || ui
                    .button("Apply")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                actions.reconnect_api = true;
            }
        });

        ui.add_space(4.0_f32);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Extra watchlist symbols:")
                    .size(11.5_f32)
                    .color(pal.text_secondary),
            )
            .on_hover_text(
                "Coins to watch in Tab 01 besides the top 14 by market cap, e.g. PAXG, XAUT, ONDO. \
                 Fetched in one /v1/cryptocurrency/quotes/latest call per poll (1 credit per 100 \
                 symbols); unknown symbols are skipped and listed in the status line.",
            );
            let resp = ui.add(
                egui::TextEdit::singleline(input.extra_watch_symbols)
                    .desired_width((ui.available_width() - buttons_room(ui, &["Apply"])).max(120.0_f32))
                    .hint_text("e.g. PAXG, XAUT, ONDO"),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter
                || ui
                    .button("Apply")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                actions.watchlist_changed = true;
            }
        });
        let parsed = normalize_watch_symbols(input.extra_watch_symbols);
        if !parsed.is_empty() {
            ui.label(
                RichText::new(format!("Watching extra: {}", parsed.join(" · ")))
                    .size(10.5_f32)
                    .color(pal.text_muted),
            );
        }

        if let Some(info) = input.key_info {
            let used_frac = if info.credit_limit_monthly > 0 {
                (info.credits_used_month as f32 / info.credit_limit_monthly as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Monthly Credits Left: {} / {}",
                        info.credits_left_month, info.credit_limit_monthly
                    ))
                    .strong()
                    .size(12.0_f32)
                    .color(pal.text_gold_strong),
                );
                if let Some(ms) = input.last_latency_ms {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_pill(ui, &format!("RTT {ms} ms"), pal.accent_violet);
                    });
                }
            });
            ui.add(
                ProgressBar::new(1.0_f32 - used_frac)
                    .fill(pal.accent_gold_metallic)
                    .desired_height(8.5_f32),
            );
        }

        ui.add_space(4.0_f32);
        let interval_range =
            credit_budget::MIN_INTERVAL_SECS as f32..=credit_budget::MAX_USER_INTERVAL_SECS as f32;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Anomaly Poll Interval:").size(11.5_f32).color(pal.text_secondary));
            if ui
                .add(
                    egui::Slider::new(input.poll_interval_secs, interval_range.clone())
                        .logarithmic(true)
                        .suffix("s")
                        .fixed_decimals(0),
                )
                .on_hover_text("CMC listings update every 60s; polling faster only re-reads the same snapshot and burns credits.")
                .changed()
            {
                actions.poll_interval_changed = true;
            }

            let confirm_id = Id::new("mcp_reset_confirm_ts");
            let now = Instant::now();
            let armed_at: Option<Instant> = ui.data(|d| d.get_temp(confirm_id));
            let is_armed = armed_at.is_some_and(|t| now.duration_since(t) < Duration::from_secs(4));

            if is_armed {
                if ui
                    .button(RichText::new("Confirm").strong().color(pal.accent_crimson))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.data_mut(|d| d.remove::<Instant>(confirm_id));
                    actions.reset_stats = true;
                }
            } else if ui
                .button("Reset Stats")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                ui.data_mut(|d| d.insert_temp(confirm_id, now));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Liquidity Refresh Interval:").size(11.5_f32).color(pal.text_secondary));
            if ui
                .add(
                    egui::Slider::new(input.liquidity_interval_secs, interval_range)
                        .logarithmic(true)
                        .suffix("s")
                        .fixed_decimals(0),
                )
                .on_hover_text("Auto-refreshes only while Liquidity Alerts are enabled (~6 credits per refresh).")
                .changed()
            {
                actions.poll_interval_changed = true;
            }
            if !input.liquidity_auto_refresh {
                ui.label(RichText::new("(Liquidity alerts off → manual refresh only)").size(10.5_f32).color(pal.text_muted));
            }
        });

        let plan = input.budget;
        let (budget_text, budget_col) = if plan.exhausted {
            (
                format!(
                    "Credits reached reserve floor ({}) — auto-polling paused. Manual refresh (R) remains available.",
                    plan.reserve_credits
                ),
                pal.accent_crimson,
            )
        } else if plan.stretch > 1.001 {
            (
                format!(
                    "Credit guard: stretched intervals ×{:.1} until monthly reset → Anomaly {:.0}s{} · Est. {:.0} cr/h",
                    plan.stretch,
                    plan.tick_interval_secs,
                    plan.liquidity_interval_secs
                        .map(|l| format!(" · Liquidity {l:.0}s"))
                        .unwrap_or_default(),
                    plan.projected_credits_per_hour
                ),
                pal.accent_amber,
            )
        } else {
            (
                format!(
                    "Effective interval: Anomaly {:.0}s{} · Est. {:.0} cr/h (within monthly quota)",
                    plan.tick_interval_secs,
                    plan.liquidity_interval_secs
                        .map(|l| format!(" · Liquidity {l:.0}s"))
                        .unwrap_or_default(),
                    plan.projected_credits_per_hour
                ),
                pal.text_muted,
            )
        };
        ui.label(RichText::new(budget_text).size(10.5_f32).color(budget_col));

        ui.horizontal_wrapped(|ui| {
            status_pill(ui, "SQLite WAL Warm-Start", pal.accent_cyan);
            ui.label(
                RichText::new(input.sqlite_db_label)
                    .monospace()
                    .size(10.0_f32)
                    .color(pal.text_muted),
            );
        });

        ui.separator();

        for (tag, tag_col, url, desc) in [
            ("REST (Anomalies)", pal.accent_emerald, &rest_anom_url, "Anomaly REST URL"),
            ("REST (Liquidity)", pal.accent_cyan, &rest_liq_url, "Liquidity REST URL"),
            ("JSON-RPC 2.0", pal.accent_gold, &rpc_url, "MCP JSON-RPC URL"),
        ] {
            ui.horizontal(|ui| {
                live_dot(ui, tag_col);
                ui.label(RichText::new(tag).size(10.5_f32).strong().color(tag_col));
                ui.label(
                    RichText::new(url)
                        .monospace()
                        .size(10.5_f32)
                        .color(pal.text_primary),
                );
                if ui
                    .small_button("Copy")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.ctx().copy_text(url.clone());
                    actions.new_toast = Some(ToastNotice::new(
                        format!("Copied {desc} to clipboard."),
                        ToastKind::Success,
                    ));
                }
            });
        }
    });
}

fn render_right_inspector_card(
    ui: &mut Ui,
    delivery_logs: &VecDeque<AlertDeliveryRecord>,
    anomalies: &VecDeque<AnomalyEvent>,
    cached_mcp_json: &str,
    actions: &mut McpSettingsActions,
) {
    let pal = palette(ui);
    let tab_id = Id::new("mcp_right_inspector_tab");
    let mut tab: RightInspectorTab = ui
        .data(|d| d.get_temp(tab_id))
        .unwrap_or(RightInspectorTab::AlertLogs);

    card_frame_in(ui).show(ui, |ui| {
        accent_bar(ui, pal.accent_gold_metallic);
        let log_label = format!("Delivery Log ({})", delivery_logs.len());
        let tl_label = format!("Anomaly Timeline ({})", anomalies.len());

        let mut clear_logs = false;
        let mut clear_timeline = false;
        let tab_now = tab;
        leading_trailing_row(ui, "mcp_inspector_head", 220.0_f32, |ui| {
            if segmented_control(
                ui,
                &mut tab,
                &[
                    (RightInspectorTab::AlertLogs, &log_label),
                    (RightInspectorTab::AnomalyTimeline, &tl_label),
                    (RightInspectorTab::McpJsonPayload, "MCP JSON"),
                ],
            ) {
                ui.data_mut(|d| d.insert_temp(tab_id, tab));
            }

        }, |ui| {
            if tab_now == RightInspectorTab::AlertLogs
                && !delivery_logs.is_empty()
                && ui
                    .small_button("Clear Log")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                clear_logs = true;
            } else if tab_now == RightInspectorTab::AnomalyTimeline
                && !anomalies.is_empty()
                && ui
                    .small_button("Clear Timeline")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                clear_timeline = true;
            }
        });
        if clear_logs {
            actions.clear_delivery_logs = true;
        }
        if clear_timeline {
            actions.clear_anomalies = true;
        }

        ui.add_space(6.0_f32);

        let body_h = (ui.available_height() - 10.0_f32).max(280.0_f32);

        match tab {
            RightInspectorTab::AlertLogs => {
                ScrollArea::vertical()
                    .id_salt("alert_delivery_logs_scroll")
                    .max_height(body_h)
                    .show(ui, |ui| {
                        if delivery_logs.is_empty() {
                            ui.add_space(28.0_f32);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("No Telegram, Discord, or WhatsApp alert deliveries yet.")
                                        .strong()
                                        .size(12.5_f32)
                                        .color(pal.text_secondary),
                                );
                                ui.add_space(4.0_f32);
                                ui.label(
                                    RichText::new("Configure a channel token/webhook on the left and run a test send,\nor enable anomaly/liquidity alert rules in Tabs 01 and 02.")
                                        .size(11.0_f32)
                                        .color(pal.text_muted),
                                );
                            });
                        } else {
                            for rec in delivery_logs.iter().rev() {
                                let ch_col = match rec.channel {
                                    ChannelKind::Telegram => ACCENT_TELEGRAM,
                                    ChannelKind::Discord => ACCENT_DISCORD,
                                    ChannelKind::WhatsApp => ACCENT_WHATSAPP,
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} UTC",
                                            format_timestamp_hms(&rec.timestamp_utc)
                                        ))
                                        .monospace()
                                        .size(10.5_f32)
                                        .color(pal.text_muted),
                                    );
                                    status_pill(ui, rec.channel.label(), ch_col);
                                    status_pill(
                                        ui,
                                        if rec.success { "Sent" } else { "Failed" },
                                        if rec.success {
                                            pal.accent_emerald
                                        } else {
                                            pal.accent_crimson
                                        },
                                    );
                                    ui.label(
                                        RichText::new(&rec.title)
                                            .strong()
                                            .size(11.5_f32)
                                            .color(pal.text_primary),
                                    );
                                });
                                ui.label(
                                    RichText::new(&rec.detail)
                                        .size(10.5_f32)
                                        .color(if rec.success {
                                            pal.text_secondary
                                        } else {
                                            pal.accent_crimson
                                        }),
                                );
                                ui.separator();
                            }
                        }
                    });
            }
            RightInspectorTab::AnomalyTimeline => {
                ScrollArea::vertical()
                    .id_salt("mcp_center_timeline_scroll")
                    .max_height(body_h)
                    .show(ui, |ui| {
                        if anomalies.is_empty() {
                            ui.add_space(28.0_f32);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("No anomaly events recorded yet.")
                                        .size(12.0_f32)
                                        .color(pal.text_muted),
                                );
                            });
                        } else {
                            for ev in anomalies.iter().rev().take(60) {
                                let hms = format_timestamp_hms(&ev.timestamp_utc);
                                let dom_vol_z = if ev.rolling_vol_z.abs() > ev.welford_vol_z.abs() {
                                    ev.rolling_vol_z
                                } else {
                                    ev.welford_vol_z
                                };
                                let dom_price_z =
                                    if ev.rolling_price_z.abs() > ev.welford_price_z.abs() {
                                        ev.rolling_price_z
                                    } else {
                                        ev.welford_price_z
                                    };
                                let btn_col = if dom_price_z.abs() >= dom_vol_z.abs() {
                                    if dom_price_z >= 0.0 {
                                        pal.accent_emerald
                                    } else {
                                        pal.accent_crimson
                                    }
                                } else {
                                    pal.accent_amber
                                };

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("{hms} UTC"))
                                            .monospace()
                                            .size(10.5_f32)
                                            .color(pal.text_muted),
                                    );
                                    if ui
                                        .small_button(
                                            RichText::new(&ev.symbol)
                                                .strong()
                                                .color(btn_col),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        actions.jump_to_symbol =
                                            Some((ev.symbol.clone(), ev.source.clone()));
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "Max {:.2}σ (Vol {:+.2}σ / Price {:+.2}σ)",
                                            ev.max_abs_z, dom_vol_z, dom_price_z
                                        ))
                                        .monospace()
                                        .size(11.0_f32)
                                        .color(pal.text_primary),
                                    );
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "{} · Price {} · Vol {} ({:.2}x) · {}",
                                        ev.source,
                                        format_price(ev.price_usd),
                                        format_usd_compact(ev.volume_24h_usd),
                                        ev.volume_vs_mean_ratio,
                                        ev.trigger_reason
                                    ))
                                    .size(10.5_f32)
                                    .color(pal.text_secondary),
                                );
                                ui.separator();
                            }
                        }
                    });
            }
            RightInspectorTab::McpJsonPayload => {
                egui::Frame::NONE
                    .fill(pal.bg_inset)
                    .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::same(11))
                    .show(ui, |ui| {
                        ScrollArea::both()
                            .id_salt("mcp_center_json_scroll")
                            .max_height(body_h)
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(cached_mcp_json)
                                        .monospace()
                                        .size(11.0_f32)
                                        .color(pal.text_primary),
                                );
                            });
                    });
            }
        }
    });
}
