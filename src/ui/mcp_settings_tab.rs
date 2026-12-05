use crate::alerts::{
    AlertChannelsConfig, AlertDeliveryRecord, ChannelKind, CustomAlertRule, WhatsAppProvider,
};
use crate::data::credit_budget::{self, BudgetPlan};
use crate::data::models::{AnomalyEvent, CmcKeyInfo};
use crate::mcp::BridgeBindState;
use crate::stats::online::AssetAnomalyTracker;
use crate::ui::custom_alerts::render_custom_alerts_card;
use crate::ui::theme::{
    accent_bar, card_frame, gold_action_button, insight_banner, live_dot, section_heading,
    buttons_room, leading_trailing_row, plain_columns, segmented_control, status_pill, ToastKind, ToastNotice, ACCENT_AMBER, ACCENT_CRIMSON,
    ACCENT_CYAN, ACCENT_DISCORD, ACCENT_EMERALD, ACCENT_GOLD, ACCENT_GOLD_METALLIC,
    ACCENT_TELEGRAM, ACCENT_VIOLET, ACCENT_WHATSAPP, BG_INSET, BORDER_SUBTLE, TEXT_GOLD_STRONG,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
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

    let ready_ch = ctx.channels.ready_count();
    let (banner_accent, badge_text, subtext) = match ctx.mcp_bind_state {
        BridgeBindState::Listening => (
            if ready_ch > 0 {
                ACCENT_EMERALD
            } else {
                ACCENT_GOLD
            },
            format!("알림 채널 {ready_ch}개 활성 · MCP :{}", ctx.mcp_port),
            format!(
                "이상치(|Z| ≥ {:.1}σ) 및 유동성 Box Plot 조건 충족 시 지정된 메신저로 즉시 푸시되며, 로컬 MCP 브릿지(127.0.0.1:{})가 정상 수신 대기 중입니다.",
                ctx.z_threshold, ctx.mcp_port
            ),
        ),
        BridgeBindState::Starting => (
            ACCENT_GOLD,
            format!("알림 채널 {ready_ch}개 · MCP 초기화 중"),
            "로컬 MCP 브릿지 소켓을 초기화하고 있습니다.".to_string(),
        ),
        BridgeBindState::Failed(err) => (
            ACCENT_AMBER,
            format!("알림 채널 {ready_ch}개 · MCP 포트 충돌"),
            format!("메신저 알림은 정상 작동합니다. 로컬 MCP 포트 안내: {err}"),
        ),
    };

    insight_banner(
        ui,
        banner_accent,
        &badge_text,
        "메신저 멀티채널 알림 허브 & 로컬 LLM 브릿지",
        &subtext,
        |ui| {
            if ui
                .button("MCP JSON 복사")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                ui.ctx().copy_text(ctx.cached_mcp_json.to_string());
                actions.new_toast = Some(ToastNotice::new(
                    "MCP 컨텍스트 JSON을 클립보드에 복사했습니다.",
                    ToastKind::Success,
                ));
            }
            if ui
                .button("JSON 파일 저장")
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

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD);
        leading_trailing_row(
            ui,
            "messenger_card_head",
            220.0_f32,
            |ui| {
                section_heading(
                    ui,
                    "메신저 알림 채널 연동 (Telegram · Discord · WhatsApp)",
                    ACCENT_GOLD,
                );
                status_pill(ui, "OS 암호화 금고", ACCENT_EMERALD);
            },
            |ui| {
                if ui
                    .small_button(if reveal_secrets {
                        "토큰 숨김"
                    } else {
                        "토큰 표시"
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
            "Telegram (활성)"
        } else {
            "Telegram"
        };
        let dc_lbl = if channels.discord.is_ready() {
            "Discord (활성)"
        } else {
            "Discord"
        };
        let wa_lbl = if channels.whatsapp.is_ready() {
            "WhatsApp (활성)"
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
                            RichText::new("Telegram Bot 알림 수신 사용").strong(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    status_pill(
                        ui,
                        if channels.telegram.is_ready() {
                            "연동 준비됨"
                        } else if channels.telegram.is_configured() {
                            "대기 중"
                        } else {
                            "키 입력 필요"
                        },
                        if channels.telegram.is_ready() {
                            ACCENT_TELEGRAM
                        } else {
                            TEXT_MUTED
                        },
                    );
                });
                ui.label(
                    RichText::new("BotFather에서 발급받은 Bot Token과 수신할 개인·그룹 Chat ID를 입력합니다.")
                        .size(11.0_f32)
                        .color(TEXT_MUTED),
                );
                ui.add_space(4.0_f32);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Bot Token:").size(11.5_f32).color(TEXT_SECONDARY));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.telegram.bot_token)
                                .password(!reveal_secrets)
                                .desired_width(ui.available_width())
                                .hint_text("예: 123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Chat ID:    ").size(11.5_f32).color(TEXT_SECONDARY));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.telegram.chat_id)
                                .desired_width((ui.available_width() - buttons_room(ui, &["Telegram 테스트"])).max(120.0_f32))
                                .hint_text("예: -100192837465 또는 개인 Chat ID"),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if gold_action_button(ui, "Telegram 테스트", false) {
                        actions.test_single_channel = Some(ChannelKind::Telegram);
                    }
                });
            }
            ChannelKind::Discord => {
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(
                            &mut channels.discord.enabled,
                            RichText::new("Discord 리치 카드(Embed) 웹훅 사용").strong(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    status_pill(
                        ui,
                        if channels.discord.is_ready() {
                            "연동 준비됨"
                        } else if channels.discord.is_configured() {
                            "대기 중"
                        } else {
                            "URL 필요"
                        },
                        if channels.discord.is_ready() {
                            ACCENT_DISCORD
                        } else {
                            TEXT_MUTED
                        },
                    );
                });
                ui.label(
                    RichText::new("디스코드 채널 설정 → 연동(Integrations) → 웹후크 URL을 등록합니다.")
                        .size(11.0_f32)
                        .color(TEXT_MUTED),
                );
                ui.add_space(4.0_f32);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Webhook:").size(11.5_f32).color(TEXT_SECONDARY));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.discord.webhook_url)
                                .password(!reveal_secrets)
                                .desired_width((ui.available_width() - buttons_room(ui, &["Discord 테스트"])).max(120.0_f32))
                                .hint_text("https://discord.com/api/webhooks/..."),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if gold_action_button(ui, "Discord 테스트", false) {
                        actions.test_single_channel = Some(ChannelKind::Discord);
                    }
                });
            }
            ChannelKind::WhatsApp => {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(
                            &mut channels.whatsapp.enabled,
                            RichText::new("WhatsApp 실시간 메시지 사용").strong(),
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
                            (WhatsAppProvider::CallMeBotOrWebhook, "CallMeBot / 웹훅"),
                            (WhatsAppProvider::MetaCloudApi, "Meta Cloud API"),
                        ],
                    ) {
                        actions.channels_changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(RichText::new("수신 번호:").size(11.5_f32).color(TEXT_SECONDARY));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.whatsapp.recipient_phone)
                                .desired_width(155.0_f32)
                                .hint_text("국가코드 포함 (예: 821012345678)"),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if channels.whatsapp.provider == WhatsAppProvider::MetaCloudApi {
                        ui.label(RichText::new("Phone ID:").size(11.5_f32).color(TEXT_SECONDARY));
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
                        ui.label(RichText::new("템플릿:").size(11.5_f32).color(TEXT_SECONDARY));
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut channels.whatsapp.meta_template_name)
                                    .desired_width(150.0_f32)
                                    .hint_text("승인된 템플릿 이름"),
                            )
                            .on_hover_text(
                                "Meta는 24시간 대화 창 밖에서 먼저 보내는 메시지를 승인된 템플릿으로만 전달합니다.\n\
                                 본문에 {{1}} 변수 하나가 있는 템플릿을 만들어 이름을 넣으세요. 비우면 일반 텍스트로 보냅니다.",
                            )
                            .changed()
                        {
                            actions.channels_changed = true;
                        }
                        ui.label(RichText::new("언어:").size(11.5_f32).color(TEXT_SECONDARY));
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut channels.whatsapp.meta_template_lang)
                                    .desired_width(48.0_f32)
                                    .hint_text("ko"),
                            )
                            .changed()
                        {
                            actions.channels_changed = true;
                        }
                    });
                    if channels.whatsapp.meta_template_name.trim().is_empty() {
                        ui.label(
                            RichText::new("템플릿 없이 보내면 수신자가 24시간 안에 먼저 메시지를 보낸 경우에만 전달됩니다.")
                                .size(10.5_f32)
                                .color(ACCENT_AMBER),
                        );
                    }
                }

                ui.horizontal(|ui| {
                    let (key_label, key_hint) = match channels.whatsapp.provider {
                        WhatsAppProvider::MetaCloudApi => {
                            ("Bearer 토큰:", "Meta Graph API Access Token")
                        }
                        WhatsAppProvider::CallMeBotOrWebhook => (
                            "API키/웹훅:",
                            "CallMeBot API Key 또는 커스텀 https:// 웹훅 URL",
                        ),
                    };
                    ui.label(RichText::new(key_label).size(11.5_f32).color(TEXT_SECONDARY));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut channels.whatsapp.api_key_or_token)
                                .password(!reveal_secrets)
                                .desired_width((ui.available_width() - buttons_room(ui, &["WhatsApp 테스트"])).max(115.0_f32))
                                .hint_text(key_hint),
                        )
                        .changed()
                    {
                        actions.channels_changed = true;
                    }
                    if gold_action_button(ui, "WhatsApp 테스트", false) {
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
    budget: BudgetPlan,
    mcp_port: u16,
    sqlite_db_label: &'a str,
}

fn render_cmc_api_and_mcp_card(
    ui: &mut Ui,
    input: CmcCardInput<'_>,
    actions: &mut McpSettingsActions,
) {
    let rest_anom_url = format!("http://127.0.0.1:{}/mcp/anomalies", input.mcp_port);
    let rest_liq_url = format!("http://127.0.0.1:{}/mcp/liquidity", input.mcp_port);
    let rpc_url = format!("http://127.0.0.1:{}/mcp", input.mcp_port);

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD_METALLIC);
        ui.horizontal(|ui| {
            section_heading(
                ui,
                "CoinMarketCap API · 크레딧 & MCP 엔드포인트",
                ACCENT_GOLD_METALLIC,
            );
            status_pill(
                ui,
                if input.has_api_key {
                    "CMC LIVE 전용"
                } else {
                    "API Key 필요"
                },
                if input.has_api_key {
                    ACCENT_EMERALD
                } else {
                    ACCENT_AMBER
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
                    .desired_width((ui.available_width() - buttons_room(ui, &["숨김", "연결 적용"])).max(120.0_f32))
                    .hint_text("X-CMC_PRO_API_KEY 입력"),
            );
            if input.focus_api_key {
                resp.request_focus();
            }
            if ui
                .button(if reveal_key { "숨김" } else { "표시" })
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                reveal_key = !reveal_key;
                ui.data_mut(|d| d.insert_temp(show_key_id, reveal_key));
            }
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter
                || ui
                    .button("연결 적용")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                actions.reconnect_api = true;
            }
        });

        if let Some(info) = input.key_info {
            let used_frac = if info.credit_limit_monthly > 0 {
                (info.credits_used_month as f32 / info.credit_limit_monthly as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "월간 크레딧 잔여: {} / {}",
                        info.credits_left_month, info.credit_limit_monthly
                    ))
                    .strong()
                    .size(12.0_f32)
                    .color(TEXT_GOLD_STRONG),
                );
                if let Some(ms) = input.last_latency_ms {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_pill(ui, &format!("응답 {ms} ms"), ACCENT_VIOLET);
                    });
                }
            });
            ui.add(
                ProgressBar::new(1.0_f32 - used_frac)
                    .fill(ACCENT_GOLD_METALLIC)
                    .desired_height(8.5_f32),
            );
        }

        ui.add_space(4.0_f32);
        let interval_range =
            credit_budget::MIN_INTERVAL_SECS as f32..=credit_budget::MAX_USER_INTERVAL_SECS as f32;
        ui.horizontal(|ui| {
            ui.label(RichText::new("이상치 폴링 간격:").size(11.5_f32).color(TEXT_SECONDARY));
            if ui
                .add(
                    egui::Slider::new(input.poll_interval_secs, interval_range.clone())
                        .logarithmic(true)
                        .suffix("초")
                        .fixed_decimals(0),
                )
                .on_hover_text("CMC 시세는 60초마다 갱신되므로 60초보다 짧게 하면 같은 값을 다시 받아 크레딧만 씁니다.")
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
                    .button(RichText::new("확인").strong().color(ACCENT_CRIMSON))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.data_mut(|d| d.remove::<Instant>(confirm_id));
                    actions.reset_stats = true;
                }
            } else if ui
                .button("통계 초기화")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                ui.data_mut(|d| d.insert_temp(confirm_id, now));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("유동성 갱신 간격:").size(11.5_f32).color(TEXT_SECONDARY));
            if ui
                .add(
                    egui::Slider::new(input.liquidity_interval_secs, interval_range)
                        .logarithmic(true)
                        .suffix("초")
                        .fixed_decimals(0),
                )
                .on_hover_text("유동성 알림을 켰을 때만 자동 갱신합니다 (회당 약 6 크레딧).")
                .changed()
            {
                actions.poll_interval_changed = true;
            }
            if !input.liquidity_auto_refresh {
                ui.label(RichText::new("(유동성 알림 꺼짐 → 자동 갱신 안 함)").size(10.5_f32).color(TEXT_MUTED));
            }
        });

        let plan = input.budget;
        let (budget_text, budget_col) = if plan.exhausted {
            (
                format!(
                    "크레딧이 예비분({}) 이하라 자동 폴링을 멈췄습니다. 수동 갱신(R)만 가능합니다.",
                    plan.reserve_credits
                ),
                ACCENT_CRIMSON,
            )
        } else if plan.stretch > 1.001 {
            (
                format!(
                    "크레딧 보호: 리셋까지 버티도록 간격을 ×{:.1} 늘렸습니다 → 이상치 {:.0}초{} · 예상 {:.0} cr/시간",
                    plan.stretch,
                    plan.tick_interval_secs,
                    plan.liquidity_interval_secs
                        .map(|l| format!(" · 유동성 {l:.0}초"))
                        .unwrap_or_default(),
                    plan.projected_credits_per_hour
                ),
                ACCENT_AMBER,
            )
        } else {
            (
                format!(
                    "실효 간격 이상치 {:.0}초{} · 예상 {:.0} cr/시간 (월 리셋까지 예산 안)",
                    plan.tick_interval_secs,
                    plan.liquidity_interval_secs
                        .map(|l| format!(" · 유동성 {l:.0}초"))
                        .unwrap_or_default(),
                    plan.projected_credits_per_hour
                ),
                TEXT_MUTED,
            )
        };
        ui.label(RichText::new(budget_text).size(10.5_f32).color(budget_col));

        ui.horizontal_wrapped(|ui| {
            status_pill(ui, "SQLite WAL 웜스타트", ACCENT_CYAN);
            ui.label(
                RichText::new(input.sqlite_db_label)
                    .monospace()
                    .size(10.0_f32)
                    .color(TEXT_MUTED),
            );
        });

        ui.separator();

        for (tag, tag_col, url, desc) in [
            ("REST(이상치)", ACCENT_EMERALD, &rest_anom_url, "이상치 REST URL"),
            ("REST(유동성)", ACCENT_CYAN, &rest_liq_url, "유동성 REST URL"),
            ("JSON-RPC 2.0", ACCENT_GOLD, &rpc_url, "MCP JSON-RPC URL"),
        ] {
            ui.horizontal(|ui| {
                live_dot(ui, tag_col);
                ui.label(RichText::new(tag).size(10.5_f32).strong().color(tag_col));
                ui.label(
                    RichText::new(url)
                        .monospace()
                        .size(10.5_f32)
                        .color(TEXT_PRIMARY),
                );
                if ui
                    .small_button("복사")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.ctx().copy_text(url.clone());
                    actions.new_toast = Some(ToastNotice::new(
                        format!("{desc}을(를) 복사했습니다."),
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
    let tab_id = Id::new("mcp_right_inspector_tab");
    let mut tab: RightInspectorTab = ui
        .data(|d| d.get_temp(tab_id))
        .unwrap_or(RightInspectorTab::AlertLogs);

    card_frame().show(ui, |ui| {
        accent_bar(ui, ACCENT_GOLD_METALLIC);
        let log_label = format!("알림 발송 로그 ({})", delivery_logs.len());
        let tl_label = format!("이상치 타임라인 ({})", anomalies.len());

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
                    (RightInspectorTab::McpJsonPayload, "LLM용 MCP JSON"),
                ],
            ) {
                ui.data_mut(|d| d.insert_temp(tab_id, tab));
            }

        }, |ui| {
            if tab_now == RightInspectorTab::AlertLogs
                && !delivery_logs.is_empty()
                && ui
                    .small_button("로그 비우기")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                clear_logs = true;
            } else if tab_now == RightInspectorTab::AnomalyTimeline
                && !anomalies.is_empty()
                && ui
                    .small_button("타임라인 비우기")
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
                                    RichText::new("발송된 텔레그램 · 디스코드 · 왓츠앱 알림 이력이 없습니다.")
                                        .strong()
                                        .size(12.5_f32)
                                        .color(TEXT_SECONDARY),
                                );
                                ui.add_space(4.0_f32);
                                ui.label(
                                    RichText::new("좌측에서 채널 토큰·웹훅을 입력한 뒤 테스트 발송을 실행하거나,\n01 실시간 이상치 · 02 유동성 Box Plot 탭에서 조건 알림을 켜 보세요.")
                                        .size(11.0_f32)
                                        .color(TEXT_MUTED),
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
                                        .color(TEXT_MUTED),
                                    );
                                    status_pill(ui, rec.channel.label(), ch_col);
                                    status_pill(
                                        ui,
                                        if rec.success { "성공" } else { "실패" },
                                        if rec.success {
                                            ACCENT_EMERALD
                                        } else {
                                            ACCENT_CRIMSON
                                        },
                                    );
                                    ui.label(
                                        RichText::new(&rec.title)
                                            .strong()
                                            .size(11.5_f32)
                                            .color(TEXT_PRIMARY),
                                    );
                                });
                                ui.label(
                                    RichText::new(&rec.detail)
                                        .size(10.5_f32)
                                        .color(if rec.success {
                                            TEXT_SECONDARY
                                        } else {
                                            ACCENT_CRIMSON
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
                                    RichText::new("기록된 이상치 탐지 내역이 없습니다.")
                                        .size(12.0_f32)
                                        .color(TEXT_MUTED),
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

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("{hms} UTC"))
                                            .monospace()
                                            .size(10.5_f32)
                                            .color(TEXT_MUTED),
                                    );
                                    if ui
                                        .small_button(
                                            RichText::new(&ev.symbol)
                                                .strong()
                                                .color(ACCENT_CRIMSON),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        actions.jump_to_symbol =
                                            Some((ev.symbol.clone(), ev.source.clone()));
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "Max {:.2}σ (거래량 {:+.2}σ / 가격 {:+.2}σ)",
                                            ev.max_abs_z, dom_vol_z, dom_price_z
                                        ))
                                        .monospace()
                                        .size(11.0_f32)
                                        .color(TEXT_PRIMARY),
                                    );
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "{} · 체결가 {} · 거래량 {} ({:.2}x) · {}",
                                        ev.source,
                                        format_price(ev.price_usd),
                                        format_usd_compact(ev.volume_24h_usd),
                                        ev.volume_vs_mean_ratio,
                                        ev.trigger_reason
                                    ))
                                    .size(10.5_f32)
                                    .color(TEXT_SECONDARY),
                                );
                                ui.separator();
                            }
                        }
                    });
            }
            RightInspectorTab::McpJsonPayload => {
                egui::Frame::NONE
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                                        .color(TEXT_PRIMARY),
                                );
                            });
                    });
            }
        }
    });
}
