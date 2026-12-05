use crate::data::read_config_env_var;
use crate::stats::liquidity::AssetLiquidityReport;
use crate::stats::online::AssetAnomalyTracker;
use crate::ui::{format_price, format_usd_compact};
use chrono::Utc;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelKind {
    Telegram,
    Discord,
    WhatsApp,
}

impl ChannelKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Telegram => "Telegram",
            Self::Discord => "Discord",
            Self::WhatsApp => "WhatsApp",
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            Self::Telegram => "TG",
            Self::Discord => "DC",
            Self::WhatsApp => "WA",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhatsAppProvider {
    MetaCloudApi,
    CallMeBotOrWebhook,
}

impl WhatsAppProvider {
    pub fn label_ko(self) -> &'static str {
        match self {
            Self::MetaCloudApi => "Meta Cloud API",
            Self::CallMeBotOrWebhook => "CallMeBot / 웹훅",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramConfig {
    pub enabled: bool,
    #[serde(skip_serializing, default)]
    pub bot_token: String,
    #[serde(skip_serializing, default)]
    pub chat_id: String,
}

impl Default for TelegramConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token: read_config_env_var("TELEGRAM_BOT_TOKEN"),
            chat_id: read_config_env_var("TELEGRAM_CHAT_ID"),
        }
    }
}

impl TelegramConfig {
    pub fn is_configured(&self) -> bool {
        !self.bot_token.trim().is_empty() && !self.chat_id.trim().is_empty()
    }

    pub fn is_ready(&self) -> bool {
        self.enabled && self.is_configured()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscordConfig {
    pub enabled: bool,
    #[serde(skip_serializing, default)]
    pub webhook_url: String,
}

impl Default for DiscordConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            webhook_url: read_config_env_var("DISCORD_WEBHOOK_URL"),
        }
    }
}

impl DiscordConfig {
    pub fn is_configured(&self) -> bool {
        let u = self.webhook_url.trim();
        u.starts_with("https://") || u.starts_with("http://")
    }

    pub fn is_ready(&self) -> bool {
        self.enabled && self.is_configured()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppConfig {
    pub enabled: bool,
    pub provider: WhatsAppProvider,
    #[serde(skip_serializing, default)]
    pub recipient_phone: String,
    #[serde(skip_serializing, default)]
    pub api_key_or_token: String,
    #[serde(skip_serializing, default)]
    pub phone_number_id: String,
}

impl Default for WhatsAppConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: WhatsAppProvider::CallMeBotOrWebhook,
            recipient_phone: read_config_env_var("WHATSAPP_PHONE"),
            api_key_or_token: read_config_env_var("WHATSAPP_API_KEY"),
            phone_number_id: read_config_env_var("WHATSAPP_PHONE_NUMBER_ID"),
        }
    }
}

impl WhatsAppConfig {
    pub fn is_configured(&self) -> bool {
        match self.provider {
            WhatsAppProvider::MetaCloudApi => {
                !self.recipient_phone.trim().is_empty()
                    && !self.api_key_or_token.trim().is_empty()
                    && !self.phone_number_id.trim().is_empty()
            }
            WhatsAppProvider::CallMeBotOrWebhook => {
                let key = self.api_key_or_token.trim();
                if key.starts_with("https://") || key.starts_with("http://") {
                    true
                } else {
                    !self.recipient_phone.trim().is_empty() && !key.is_empty()
                }
            }
        }
    }

    pub fn is_ready(&self) -> bool {
        self.enabled && self.is_configured()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AlertChannelsConfig {
    pub telegram: TelegramConfig,
    pub discord: DiscordConfig,
    pub whatsapp: WhatsAppConfig,
}

impl AlertChannelsConfig {
    pub fn ready_count(&self) -> usize {
        usize::from(self.telegram.is_ready())
            + usize::from(self.discord.is_ready())
            + usize::from(self.whatsapp.is_ready())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnomalyTriggerScope {
    AllChannels,
    VolumeOnly,
    PriceOnly,
    SimultaneousBoth,
}

impl AnomalyTriggerScope {
    pub fn label_ko(self) -> &'static str {
        match self {
            Self::AllChannels => "전체 (거래량·가격)",
            Self::VolumeOnly => "거래량만",
            Self::PriceOnly => "가격만",
            Self::SimultaneousBoth => "거래량·가격 동시",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnomalyAlertRule {
    pub enabled: bool,
    pub min_abs_z: f64,
    pub min_volume_ratio: f64,
    pub scope: AnomalyTriggerScope,
    pub symbol_filter: String,
    pub cooldown_secs: u64,
    pub use_telegram: bool,
    pub use_discord: bool,
    pub use_whatsapp: bool,
}

impl Default for AnomalyAlertRule {
    fn default() -> Self {
        Self {
            enabled: false,
            min_abs_z: 2.8,
            min_volume_ratio: 1.15,
            scope: AnomalyTriggerScope::AllChannels,
            symbol_filter: String::new(),
            cooldown_secs: 60,
            use_telegram: true,
            use_discord: true,
            use_whatsapp: true,
        }
    }
}

impl AnomalyAlertRule {
    pub fn evaluate(&self, tr: &AssetAnomalyTracker) -> Option<AlertPayload> {
        if !self.enabled || tr.volume_welford.count() < 5 {
            return None;
        }
        if !matches_symbol_filter(&self.symbol_filter, &tr.symbol) {
            return None;
        }

        let dom_vol_z = tr.dominant_volume_z();
        let dom_price_z = tr.dominant_price_z();
        let vol_ratio = if tr.volume_welford.mean() > 1.0 {
            tr.latest_volume / tr.volume_welford.mean()
        } else {
            1.0
        };

        let vol_ok = dom_vol_z.abs() >= self.min_abs_z && vol_ratio >= self.min_volume_ratio;
        let price_ok = dom_price_z.abs() >= self.min_abs_z;

        let triggered = match self.scope {
            AnomalyTriggerScope::AllChannels => vol_ok || price_ok,
            AnomalyTriggerScope::VolumeOnly => vol_ok,
            AnomalyTriggerScope::PriceOnly => price_ok,
            AnomalyTriggerScope::SimultaneousBoth => vol_ok && price_ok,
        };

        if !triggered {
            return None;
        }

        let (dom_chan, dom_z) = tr.dominant_channel_and_z();
        let price_mean = tr.price_welford.mean();
        let price_pct = if price_mean > 1e-12 {
            ((tr.latest_price - price_mean) / price_mean) * 100.0
        } else {
            0.0
        };

        Some(AlertPayload {
            category: AlertCategory::Anomaly,
            symbol: tr.symbol.clone(),
            title: format!(
                "[CMC 이상치 경보] {} ({} {:+.2}σ)",
                tr.symbol,
                dom_chan.label_ko(),
                dom_z
            ),
            headline: format!(
                "{} ({}) 설정 조건(|Z| ≥ {:.1}σ) 돌파가 감지되었습니다.",
                tr.symbol, tr.source, self.min_abs_z
            ),
            fields: vec![
                (
                    "현재 체결가".into(),
                    format!("{} (평균 대비 {:+.2}%)", format_price(tr.latest_price), price_pct),
                ),
                (
                    "24h 거래량".into(),
                    format!(
                        "{} (평소 대비 {:.2}배)",
                        format_usd_compact(tr.latest_volume),
                        vol_ratio
                    ),
                ),
                (
                    "거래량 Z-Score".into(),
                    format!(
                        "Welford {:+.2}σ / Rolling {:+.2}σ",
                        tr.latest_welford_vol_z, tr.latest_rolling_vol_z
                    ),
                ),
                (
                    "가격 Z-Score".into(),
                    format!(
                        "Welford {:+.2}σ / Rolling {:+.2}σ",
                        tr.latest_welford_price_z, tr.latest_rolling_price_z
                    ),
                ),
            ],
            timestamp_utc: Utc::now().to_rfc3339(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConditionJoinMode {
    Any,
    All,
}

impl ConditionJoinMode {
    pub fn label_ko(self) -> &'static str {
        match self {
            Self::Any => "OR (단일 충족)",
            Self::All => "AND (전체 충족)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiquidityAlertRule {
    pub enabled: bool,
    pub join_mode: ConditionJoinMode,
    pub check_spread: bool,
    pub min_spread_bps: f64,
    pub check_hhi: bool,
    pub min_hhi: f64,
    pub check_outliers: bool,
    pub min_outlier_venues: usize,
    pub check_risk_score: bool,
    pub min_risk_score: f64,
    pub symbol_filter: String,
    pub cooldown_secs: u64,
    pub use_telegram: bool,
    pub use_discord: bool,
    pub use_whatsapp: bool,
}

impl Default for LiquidityAlertRule {
    fn default() -> Self {
        Self {
            enabled: false,
            join_mode: ConditionJoinMode::Any,
            check_spread: true,
            min_spread_bps: 45.0,
            check_hhi: true,
            min_hhi: 2500.0,
            check_outliers: true,
            min_outlier_venues: 1,
            check_risk_score: false,
            min_risk_score: 55.0,
            symbol_filter: String::new(),
            cooldown_secs: 120,
            use_telegram: true,
            use_discord: true,
            use_whatsapp: true,
        }
    }
}

impl LiquidityAlertRule {
    pub fn evaluate(&self, rep: &AssetLiquidityReport) -> Option<AlertPayload> {
        if !self.enabled || rep.market_count == 0 {
            return None;
        }
        if !matches_symbol_filter(&self.symbol_filter, &rep.symbol) {
            return None;
        }

        let mut active_checks = 0usize;
        let mut matched_reasons: Vec<String> = Vec::new();

        if self.check_spread {
            active_checks += 1;
            if rep.spread.spread_bps >= self.min_spread_bps {
                matched_reasons.push(format!(
                    "스프레드 {:.1} bps (기준 ≥ {:.1} bps)",
                    rep.spread.spread_bps, self.min_spread_bps
                ));
            }
        }
        if self.check_hhi {
            active_checks += 1;
            if rep.hhi.hhi_10000 >= self.min_hhi {
                matched_reasons.push(format!(
                    "HHI 집중도 {:.0} (기준 ≥ {:.0})",
                    rep.hhi.hhi_10000, self.min_hhi
                ));
            }
        }
        if self.check_outliers {
            active_checks += 1;
            let out_cnt = rep.deviation_bps_percentiles.outliers.len();
            if out_cnt >= self.min_outlier_venues {
                matched_reasons.push(format!(
                    "이상치 거래소 {}곳 (기준 ≥ {}곳)",
                    out_cnt, self.min_outlier_venues
                ));
            }
        }
        if self.check_risk_score {
            active_checks += 1;
            if rep.risk_score >= self.min_risk_score {
                matched_reasons.push(format!(
                    "리스크 점수 {:.1}/100 (기준 ≥ {:.1})",
                    rep.risk_score, self.min_risk_score
                ));
            }
        }

        if active_checks == 0 {
            return None;
        }

        let triggered = match self.join_mode {
            ConditionJoinMode::Any => !matched_reasons.is_empty(),
            ConditionJoinMode::All => matched_reasons.len() == active_checks,
        };

        if !triggered {
            return None;
        }

        let top_venue = rep
            .market_rows
            .first()
            .map(|r| format!("{} ({:.1}%)", r.exchange, r.share_pct))
            .unwrap_or_else(|| "-".into());

        Some(AlertPayload {
            category: AlertCategory::LiquidityBoxPlot,
            symbol: rep.symbol.clone(),
            title: format!(
                "[CMC 유동성·괴리 경보] {} ({})",
                rep.symbol,
                rep.risk_level.label_ko()
            ),
            headline: format!("충족 조건: {}", matched_reasons.join(" · ")),
            fields: vec![
                ("VWAP 기준가".into(), format_price(rep.spread.vwap)),
                (
                    "최저~최고 스프레드".into(),
                    format!(
                        "{} ~ {} ({:.1} bps)",
                        format_price(rep.spread.min_price),
                        format_price(rep.spread.max_price),
                        rep.spread.spread_bps
                    ),
                ),
                (
                    "유동성 집중도 (HHI)".into(),
                    format!("{:.0}점 · 1위 {}", rep.hhi.hhi_10000, top_venue),
                ),
                (
                    "Box Plot 분포".into(),
                    format!(
                        "Q1 {:+.1} ~ 중앙 {:+.1} ~ Q3 {:+.1} bps (이상치 {}곳)",
                        rep.deviation_bps_percentiles.q1,
                        rep.deviation_bps_percentiles.median,
                        rep.deviation_bps_percentiles.q3,
                        rep.deviation_bps_percentiles.outliers.len()
                    ),
                ),
            ],
            timestamp_utc: Utc::now().to_rfc3339(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertCategory {
    Anomaly,
    LiquidityBoxPlot,
    TestMessage,
}

#[derive(Debug, Clone)]
pub struct AlertPayload {
    pub category: AlertCategory,
    pub symbol: String,
    pub title: String,
    pub headline: String,
    pub fields: Vec<(String, String)>,
    pub timestamp_utc: String,
}

impl AlertPayload {
    pub fn sample_test(source_label: &str, symbol: &str) -> Self {
        Self {
            category: AlertCategory::TestMessage,
            symbol: symbol.to_string(),
            title: format!("[CMC Private Quant Terminal] {source_label} 연동 테스트"),
            headline: "텔레그램 · 디스코드 · 왓츠앱 실시간 알림 브릿지가 정상 연결되었습니다."
                .into(),
            fields: vec![
                ("테스트 대상".into(), symbol.to_string()),
                ("발송 채널".into(), source_label.to_string()),
                ("상태".into(), "정상 수신 확인 (OK)".into()),
            ],
            timestamp_utc: Utc::now().to_rfc3339(),
        }
    }

    pub fn to_plain_text(&self) -> String {
        let mut out = format!("{}\n{}\n", self.title, self.headline);
        for (k, v) in &self.fields {
            let _ = writeln!(out, "• {k}: {v}");
        }
        let _ = write!(out, "시각: {}", self.timestamp_utc);
        out
    }

    pub fn to_telegram_html(&self) -> String {
        let mut out = format!(
            "<b>{}</b>\n{}\n\n",
            escape_html(&self.title),
            escape_html(&self.headline)
        );
        for (k, v) in &self.fields {
            let _ = writeln!(
                out,
                "• <b>{}</b>: <code>{}</code>",
                escape_html(k),
                escape_html(v)
            );
        }
        let _ = write!(out, "\n<i>UTC {}</i>", escape_html(&self.timestamp_utc));
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertDeliveryRecord {
    pub timestamp_utc: String,
    pub channel: ChannelKind,
    pub symbol: String,
    pub title: String,
    pub success: bool,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct AlertCooldownRegistry {
    last_sent: HashMap<String, Instant>,
}

impl AlertCooldownRegistry {
    pub fn try_acquire(&mut self, key: &str, cooldown_secs: u64) -> bool {
        let now = Instant::now();
        let cd = Duration::from_secs(cooldown_secs);
        if let Some(&prev) = self.last_sent.get(key) {
            if now.duration_since(prev) < cd {
                return false;
            }
        }
        self.last_sent.insert(key.to_string(), now);
        true
    }

    pub fn release(&mut self, key: &str) {
        self.last_sent.remove(key);
    }

    pub fn is_cooling_down(&self, key: &str, cooldown_secs: u64) -> bool {
        let now = Instant::now();
        let cd = Duration::from_secs(cooldown_secs);
        self.last_sent
            .get(key)
            .is_some_and(|&prev| now.duration_since(prev) < cd)
    }

    pub fn mark_sent(&mut self, key: &str) {
        self.last_sent.insert(key.to_string(), Instant::now());
    }

    pub fn clear(&mut self) {
        self.last_sent.clear();
    }
}

/// Dispatches `payload` concurrently across all enabled and configured channels using a shared HTTP pool.
pub async fn dispatch_multichannel_alert(
    http: Client,
    channels: AlertChannelsConfig,
    payload: AlertPayload,
    send_tg: bool,
    send_dc: bool,
    send_wa: bool,
) -> Vec<AlertDeliveryRecord> {
    let do_tg = send_tg && channels.telegram.is_ready();
    let do_dc = send_dc && channels.discord.is_ready();
    let do_wa = send_wa && channels.whatsapp.is_ready();

    let tg_fut = async {
        if do_tg {
            let mut rec = send_via_telegram(&http, &channels.telegram, &payload).await;
            if !rec.success {
                tokio::time::sleep(Duration::from_millis(550)).await;
                rec = send_via_telegram(&http, &channels.telegram, &payload).await;
            }
            Some(rec)
        } else {
            None
        }
    };
    let dc_fut = async {
        if do_dc {
            let mut rec = send_via_discord(&http, &channels.discord, &payload).await;
            if !rec.success {
                tokio::time::sleep(Duration::from_millis(550)).await;
                rec = send_via_discord(&http, &channels.discord, &payload).await;
            }
            Some(rec)
        } else {
            None
        }
    };
    let wa_fut = async {
        if do_wa {
            let mut rec = send_via_whatsapp(&http, &channels.whatsapp, &payload).await;
            if !rec.success {
                tokio::time::sleep(Duration::from_millis(550)).await;
                rec = send_via_whatsapp(&http, &channels.whatsapp, &payload).await;
            }
            Some(rec)
        } else {
            None
        }
    };

    let (tg_res, dc_res, wa_res) = tokio::join!(tg_fut, dc_fut, wa_fut);
    [tg_res, dc_res, wa_res].into_iter().flatten().collect()
}

async fn send_via_telegram(
    http: &Client,
    cfg: &TelegramConfig,
    payload: &AlertPayload,
) -> AlertDeliveryRecord {
    let start = Instant::now();
    let url = format!(
        "https://api.telegram.org/bot{}/sendMessage",
        cfg.bot_token.trim()
    );
    let body = json!({
        "chat_id": cfg.chat_id.trim(),
        "text": payload.to_telegram_html(),
        "parse_mode": "HTML",
        "disable_web_page_preview": true
    });

    match http.post(&url).json(&body).send().await {
        Ok(resp) => {
            let ms = start.elapsed().as_millis();
            if resp.status().is_success() {
                AlertDeliveryRecord {
                    timestamp_utc: Utc::now().to_rfc3339(),
                    channel: ChannelKind::Telegram,
                    symbol: payload.symbol.clone(),
                    title: payload.title.clone(),
                    success: true,
                    detail: format!("전송 완료 ({ms}ms)"),
                }
            } else {
                let status = resp.status().as_u16();
                let txt = resp.text().await.unwrap_or_default();
                AlertDeliveryRecord {
                    timestamp_utc: Utc::now().to_rfc3339(),
                    channel: ChannelKind::Telegram,
                    symbol: payload.symbol.clone(),
                    title: payload.title.clone(),
                    success: false,
                    detail: format!("HTTP {status} · {}", truncate_chars(&txt, 80)),
                }
            }
        }
        Err(e) => AlertDeliveryRecord {
            timestamp_utc: Utc::now().to_rfc3339(),
            channel: ChannelKind::Telegram,
            symbol: payload.symbol.clone(),
            title: payload.title.clone(),
            success: false,
            detail: format!("연결 오류: {e}"),
        },
    }
}

async fn send_via_discord(
    http: &Client,
    cfg: &DiscordConfig,
    payload: &AlertPayload,
) -> AlertDeliveryRecord {
    let start = Instant::now();
    let embed_color: u32 = match payload.category {
        AlertCategory::Anomaly => 0xCE2242,
        AlertCategory::LiquidityBoxPlot => 0x185ADB,
        AlertCategory::TestMessage => 0x0684B4,
    };
    let embed_fields: Vec<_> = payload
        .fields
        .iter()
        .map(|(k, v)| json!({ "name": k, "value": v, "inline": true }))
        .collect();

    let body = json!({
        "username": "CMC Private Quant Terminal",
        "embeds": [{
            "title": payload.title,
            "description": payload.headline,
            "color": embed_color,
            "fields": embed_fields,
            "footer": { "text": "CMC Private Quant Terminal · Live Alert Dispatch" },
            "timestamp": payload.timestamp_utc
        }]
    });

    match http.post(cfg.webhook_url.trim()).json(&body).send().await {
        Ok(resp) => {
            let ms = start.elapsed().as_millis();
            if resp.status().is_success() {
                AlertDeliveryRecord {
                    timestamp_utc: Utc::now().to_rfc3339(),
                    channel: ChannelKind::Discord,
                    symbol: payload.symbol.clone(),
                    title: payload.title.clone(),
                    success: true,
                    detail: format!("Embed 전송 완료 ({ms}ms)"),
                }
            } else {
                let status = resp.status().as_u16();
                let txt = resp.text().await.unwrap_or_default();
                AlertDeliveryRecord {
                    timestamp_utc: Utc::now().to_rfc3339(),
                    channel: ChannelKind::Discord,
                    symbol: payload.symbol.clone(),
                    title: payload.title.clone(),
                    success: false,
                    detail: format!("HTTP {status} · {}", truncate_chars(&txt, 80)),
                }
            }
        }
        Err(e) => AlertDeliveryRecord {
            timestamp_utc: Utc::now().to_rfc3339(),
            channel: ChannelKind::Discord,
            symbol: payload.symbol.clone(),
            title: payload.title.clone(),
            success: false,
            detail: format!("연결 오류: {e}"),
        },
    }
}

async fn send_via_whatsapp(
    http: &Client,
    cfg: &WhatsAppConfig,
    payload: &AlertPayload,
) -> AlertDeliveryRecord {
    let start = Instant::now();
    let plain = payload.to_plain_text();
    let phone_digits: String = cfg
        .recipient_phone
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();

    let req_result = match cfg.provider {
        WhatsAppProvider::MetaCloudApi => {
            let url = format!(
                "https://graph.facebook.com/v21.0/{}/messages",
                cfg.phone_number_id.trim()
            );
            let body = json!({
                "messaging_product": "whatsapp",
                "to": phone_digits,
                "type": "text",
                "text": { "preview_url": false, "body": plain }
            });
            http.post(&url)
                .bearer_auth(cfg.api_key_or_token.trim())
                .json(&body)
                .send()
                .await
        }
        WhatsAppProvider::CallMeBotOrWebhook => {
            let key_or_url = cfg.api_key_or_token.trim();
            if key_or_url.starts_with("https://") || key_or_url.starts_with("http://") {
                let body = json!({
                    "to": phone_digits,
                    "phone": phone_digits,
                    "text": plain,
                    "body": plain
                });
                http.post(key_or_url).json(&body).send().await
            } else {
                let url = format!(
                    "https://api.callmebot.com/whatsapp.php?phone={}&text={}&apikey={}",
                    percent_encode_query(&phone_digits),
                    percent_encode_query(&plain),
                    percent_encode_query(key_or_url)
                );
                http.get(&url).send().await
            }
        }
    };

    match req_result {
        Ok(resp) => {
            let ms = start.elapsed().as_millis();
            if resp.status().is_success() {
                AlertDeliveryRecord {
                    timestamp_utc: Utc::now().to_rfc3339(),
                    channel: ChannelKind::WhatsApp,
                    symbol: payload.symbol.clone(),
                    title: payload.title.clone(),
                    success: true,
                    detail: format!("전송 완료 ({ms}ms)"),
                }
            } else {
                let status = resp.status().as_u16();
                let txt = resp.text().await.unwrap_or_default();
                AlertDeliveryRecord {
                    timestamp_utc: Utc::now().to_rfc3339(),
                    channel: ChannelKind::WhatsApp,
                    symbol: payload.symbol.clone(),
                    title: payload.title.clone(),
                    success: false,
                    detail: format!("HTTP {status} · {}", truncate_chars(&txt, 80)),
                }
            }
        }
        Err(e) => AlertDeliveryRecord {
            timestamp_utc: Utc::now().to_rfc3339(),
            channel: ChannelKind::WhatsApp,
            symbol: payload.symbol.clone(),
            title: payload.title.clone(),
            success: false,
            detail: format!("연결 오류: {e}"),
        },
    }
}

pub fn matches_symbol_filter(filter_csv: &str, symbol: &str) -> bool {
    let trimmed = filter_csv.trim();
    if trimmed.is_empty() {
        return true;
    }
    let sym_upper = symbol.to_uppercase();
    trimmed
        .split([',', ' ', ';'])
        .map(str::trim)
        .filter(|tok| !tok.is_empty())
        .any(|tok| {
            let t = tok.to_uppercase();
            sym_upper == t
                || sym_upper.starts_with(&format!("{t}/"))
                || sym_upper.starts_with(&format!("{t} "))
        })
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let cleaned = s.replace(['\r', '\n'], " ");
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= max_chars {
        cleaned
    } else {
        format!("{}…", chars[..max_chars].iter().collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::liquidity::{analyze_asset_liquidity, MarketQuote, MarketType};

    #[test]
    fn test_anomaly_alert_rule_evaluation_and_symbol_filter() {
        let mut tr = AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 10);
        for i in 1..=8 {
            tr.ingest(
                i,
                "2026-12-05T00:00:00Z".into(),
                96_000.0 + (i % 2) as f64 * 10.0,
                38_000_000_000.0 + (i % 3) as f64 * 10_000_000.0,
                2.5,
            );
        }
        tr.ingest(
            9,
            "2026-12-05T00:01:00Z".into(),
            96_050.0,
            55_000_000_000.0,
            2.5,
        );

        let mut rule = AnomalyAlertRule {
            enabled: true,
            min_abs_z: 2.5,
            min_volume_ratio: 1.2,
            scope: AnomalyTriggerScope::VolumeOnly,
            symbol_filter: "ETH, ONDO".into(),
            ..Default::default()
        };
        assert!(rule.evaluate(&tr).is_none());

        rule.symbol_filter = "ETH, BTC".into();
        let payload = rule.evaluate(&tr).expect("BTC volume spike must match rule");
        assert!(payload.title.contains("BTC"));
        assert!(payload.to_telegram_html().contains("<b>"));
    }

    #[test]
    fn test_liquidity_alert_rule_any_vs_all_modes() {
        let quotes = vec![
            MarketQuote {
                exchange: "DominantEx".into(),
                chain: "CEX".into(),
                pair: "OUSG/USDC".into(),
                market_type: MarketType::Cex,
                price_usd: 108.0,
                volume_24h_usd: 9_000_000.0,
            },
            MarketQuote {
                exchange: "ThinPool".into(),
                chain: "Ethereum".into(),
                pair: "OUSG/USDC".into(),
                market_type: MarketType::Dex,
                price_usd: 109.2,
                volume_24h_usd: 500_000.0,
            },
        ];
        let rep = analyze_asset_liquidity("OUSG".into(), "Ondo".into(), "RWA".into(), &quotes);

        let mut rule = LiquidityAlertRule {
            enabled: true,
            join_mode: ConditionJoinMode::Any,
            check_spread: true,
            min_spread_bps: 80.0,
            check_hhi: true,
            min_hhi: 9900.0,
            check_outliers: false,
            check_risk_score: false,
            ..Default::default()
        };
        assert!(rule.evaluate(&rep).is_some());

        rule.join_mode = ConditionJoinMode::All;
        assert!(rule.evaluate(&rep).is_none());
    }

    #[test]
    fn test_cooldown_registry_blocks_duplicates() {
        let mut reg = AlertCooldownRegistry::default();
        assert!(reg.try_acquire("anom:BTC", 60));
        assert!(!reg.try_acquire("anom:BTC", 60));
        assert!(reg.try_acquire("anom:ETH", 60));
    }
}
