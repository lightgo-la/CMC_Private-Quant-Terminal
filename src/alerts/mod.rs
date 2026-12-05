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
    pub fn label(self) -> &'static str {
        match self {
            Self::MetaCloudApi => "Meta Cloud API",
            Self::CallMeBotOrWebhook => "CallMeBot / Webhook",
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
    /// Meta Cloud API approved template name. Business-initiated messages outside the 24h
    /// customer-service window are only delivered as templates; free-form text fails there.
    /// The template body must have exactly one `{{1}}` text variable.
    #[serde(default)]
    pub meta_template_name: String,
    #[serde(default = "default_template_lang")]
    pub meta_template_lang: String,
}

fn default_template_lang() -> String {
    "en".into()
}

impl Default for WhatsAppConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: WhatsAppProvider::CallMeBotOrWebhook,
            recipient_phone: read_config_env_var("WHATSAPP_PHONE"),
            api_key_or_token: read_config_env_var("WHATSAPP_API_KEY"),
            phone_number_id: read_config_env_var("WHATSAPP_PHONE_NUMBER_ID"),
            meta_template_name: String::new(),
            meta_template_lang: default_template_lang(),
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
    /// Secret values that must never appear in logs, toasts or the SQLite delivery history.
    pub fn secret_values(&self) -> Vec<String> {
        let mut out = vec![
            self.telegram.bot_token.trim().to_string(),
            self.discord.webhook_url.trim().to_string(),
            self.whatsapp.api_key_or_token.trim().to_string(),
        ];
        // The path token of a Discord webhook is the credential; mask it on its own as well.
        if let Some(tok) = self.discord.webhook_url.trim().rsplit('/').next() {
            out.push(tok.to_string());
        }
        out.retain(|v| v.chars().count() >= 8);
        out.sort();
        out.dedup();
        out
    }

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
    pub fn label(self) -> &'static str {
        match self {
            Self::AllChannels => "All (Vol & Price)",
            Self::VolumeOnly => "Volume Only",
            Self::PriceOnly => "Price Only",
            Self::SimultaneousBoth => "Vol & Price Both",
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
                "[CMC Anomaly Alert] {} ({} {:+.2}σ)",
                tr.symbol,
                dom_chan.label(),
                dom_z
            ),
            headline: format!(
                "{} ({}) breached configured anomaly threshold (|Z| ≥ {:.1}σ).",
                tr.symbol, tr.source, self.min_abs_z
            ),
            fields: vec![
                (
                    "Last Price".into(),
                    format!("{} ({:+.2}% vs mean)", format_price(tr.latest_price), price_pct),
                ),
                (
                    "24h Volume".into(),
                    format!(
                        "{} ({:.2}x vs avg)",
                        format_usd_compact(tr.latest_volume),
                        vol_ratio
                    ),
                ),
                (
                    "Volume Z-Score".into(),
                    format!(
                        "Welford {:+.2}σ / Rolling {:+.2}σ",
                        tr.latest_welford_vol_z, tr.latest_rolling_vol_z
                    ),
                ),
                (
                    "Price Z-Score".into(),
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
    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "OR (Any Match)",
            Self::All => "AND (All Match)",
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
            // Outlier venues have their own condition; the spread condition uses the
            // outlier-free spread so a single stale pool cannot trigger it.
            if rep.spread.robust_spread_bps >= self.min_spread_bps {
                matched_reasons.push(format!(
                    "Outlier-free spread {:.1} bps (min ≥ {:.1} bps, max {:.1} bps)",
                    rep.spread.robust_spread_bps, self.min_spread_bps, rep.spread.spread_bps
                ));
            }
        }
        if self.check_hhi {
            active_checks += 1;
            // HHI over identified venues is only a lower bound; with little coverage it says
            // nothing about concentration, so it cannot satisfy the condition.
            if rep.hhi.is_reliable() && rep.hhi.hhi_10000 >= self.min_hhi {
                matched_reasons.push(format!(
                    "HHI concentration {:.0} (min ≥ {:.0}, identified vol {:.0}%)",
                    rep.hhi.hhi_10000, self.min_hhi, rep.hhi.coverage_pct
                ));
            }
        }
        if self.check_outliers {
            active_checks += 1;
            let out_cnt = rep.deviation_bps_percentiles.outliers.len();
            if out_cnt >= self.min_outlier_venues {
                matched_reasons.push(format!(
                    "{} outlier venue(s) (min ≥ {})",
                    out_cnt, self.min_outlier_venues
                ));
            }
        }
        if self.check_risk_score {
            active_checks += 1;
            if rep.risk_score >= self.min_risk_score {
                matched_reasons.push(format!(
                    "Risk score {:.1}/100 (min ≥ {:.1})",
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
            .iter()
            .find(|r| !r.aggregate)
            .map(|r| format!("{} ({:.1}%)", r.exchange, r.share_pct))
            .unwrap_or_else(|| "-".into());

        Some(AlertPayload {
            category: AlertCategory::LiquidityBoxPlot,
            symbol: rep.symbol.clone(),
            title: format!(
                "[CMC Liquidity Alert] {} ({})",
                rep.symbol,
                rep.risk_level.label()
            ),
            headline: format!("Matched: {}", matched_reasons.join(" · ")),
            fields: vec![
                ("VWAP Reference".into(), format_price(rep.spread.vwap)),
                (
                    "Spread (excl. outliers)".into(),
                    format!(
                        "{:.1} bps · full range {} ~ {} ({:.1} bps)",
                        rep.spread.robust_spread_bps,
                        format_price(rep.spread.min_price),
                        format_price(rep.spread.max_price),
                        rep.spread.spread_bps
                    ),
                ),
                (
                    "Concentration (HHI)".into(),
                    format!("{:.0} pts · Top {}", rep.hhi.hhi_10000, top_venue),
                ),
                (
                    "Box Plot Dispersion".into(),
                    format!(
                        "Q1 {:+.1} ~ Med {:+.1} ~ Q3 {:+.1} bps ({} outliers)",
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
    Custom,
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
            title: format!("[CMC Private Quant Terminal] {source_label} Connection Test"),
            headline: "Telegram, Discord, and WhatsApp real-time alert bridge is connected."
                .into(),
            fields: vec![
                ("Target Symbol".into(), symbol.to_string()),
                ("Channel".into(), source_label.to_string()),
                ("Status".into(), "Delivery Verified (OK)".into()),
            ],
            timestamp_utc: Utc::now().to_rfc3339(),
        }
    }

    pub fn to_plain_text(&self) -> String {
        let mut out = format!("{}\n{}\n", self.title, self.headline);
        for (k, v) in &self.fields {
            let _ = writeln!(out, "• {k}: {v}");
        }
        let _ = write!(out, "Time: {}", self.timestamp_utc);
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
    let secrets = channels.secret_values();
    let do_tg = send_tg && channels.telegram.is_ready();
    let do_dc = send_dc && channels.discord.is_ready();
    let do_wa = send_wa && channels.whatsapp.is_ready();

    let tg_fut = async {
        if do_tg {
            Some(
                deliver_with_retry(ChannelKind::Telegram, &payload, &secrets, || {
                    telegram_request(&http, &channels.telegram, &payload)
                })
                .await,
            )
        } else {
            None
        }
    };
    let dc_fut = async {
        if do_dc {
            Some(
                deliver_with_retry(ChannelKind::Discord, &payload, &secrets, || {
                    discord_request(&http, &channels.discord, &payload)
                })
                .await,
            )
        } else {
            None
        }
    };
    let wa_fut = async {
        if do_wa {
            Some(
                deliver_with_retry(ChannelKind::WhatsApp, &payload, &secrets, || {
                    whatsapp_request(&http, &channels.whatsapp, &payload)
                })
                .await,
            )
        } else {
            None
        }
    };

    let (tg_res, dc_res, wa_res) = tokio::join!(tg_fut, dc_fut, wa_fut);
    [tg_res, dc_res, wa_res].into_iter().flatten().collect()
}

const MAX_RETRY_WAIT: Duration = Duration::from_secs(10);

/// Sends once, and retries once only when the failure is transient (connection error, 5xx,
/// 429). 4xx such as a wrong token or chat id fail immediately; 429 honours `retry_after`.
async fn deliver_with_retry<F>(
    channel: ChannelKind,
    payload: &AlertPayload,
    secrets: &[String],
    build: F,
) -> AlertDeliveryRecord
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let (rec, retry) = send_once(channel, payload, secrets, build()).await;
    match retry {
        Some(wait) if !rec.success => {
            tokio::time::sleep(wait.min(MAX_RETRY_WAIT)).await;
            send_once(channel, payload, secrets, build()).await.0
        }
        _ => rec,
    }
}

async fn send_once(
    channel: ChannelKind,
    payload: &AlertPayload,
    secrets: &[String],
    req: reqwest::RequestBuilder,
) -> (AlertDeliveryRecord, Option<Duration>) {
    let start = Instant::now();
    let make = |success: bool, detail: String| AlertDeliveryRecord {
        timestamp_utc: Utc::now().to_rfc3339(),
        channel,
        symbol: payload.symbol.clone(),
        title: payload.title.clone(),
        success,
        detail: redact_secrets(&detail, secrets),
    };
    match req.send().await {
        Ok(resp) => {
            let ms = start.elapsed().as_millis();
            let status = resp.status().as_u16();
            if resp.status().is_success() {
                let what = if channel == ChannelKind::Discord {
                    "Embed delivered"
                } else {
                    "Delivered"
                };
                return (make(true, format!("{what} ({ms}ms)")), None);
            }
            let header_wait = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<f64>().ok());
            let txt = resp.text().await.unwrap_or_default();
            let hint = failure_hint(channel, status, &txt);
            let detail = format!("HTTP {status} · {}{hint}", truncate_chars(&txt, 80));
            (make(false, detail), retry_delay(status, header_wait, &txt))
        }
        // `without_url`: reqwest's Display embeds the request URL, which for Telegram carries
        // the bot token in its path and for CallMeBot the API key in its query.
        Err(e) => (
            make(false, format!("Connection error: {}", e.without_url())),
            Some(Duration::from_millis(550)),
        ),
    }
}

/// Retry policy for an HTTP failure: 5xx and 429 are transient, other 4xx are not.
pub fn retry_delay(status: u16, retry_after_header: Option<f64>, body: &str) -> Option<Duration> {
    if status >= 500 {
        return Some(Duration::from_millis(800));
    }
    if status != 429 {
        return None;
    }
    let from_body = serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| {
        v.pointer("/parameters/retry_after")
            .or_else(|| v.get("retry_after"))
            .and_then(serde_json::Value::as_f64)
    });
    let secs = from_body.or(retry_after_header).unwrap_or(1.0);
    Some(Duration::from_secs_f64(secs.clamp(0.2, MAX_RETRY_WAIT.as_secs_f64())))
}

fn failure_hint(channel: ChannelKind, status: u16, body: &str) -> &'static str {
    match channel {
        // 131047: re-engagement message (outside the 24h window) — needs an approved template.
        ChannelKind::WhatsApp if body.contains("131047") => {
            " → Outside 24h conversation window; configure an approved Meta template name"
        }
        ChannelKind::Telegram if status == 401 => " → Verify your bot token",
        ChannelKind::Telegram if status == 400 && body.contains("chat not found") => {
            " → Verify chat_id and send a message to the bot first"
        }
        ChannelKind::Discord if status == 404 => " → Webhook was deleted or URL is invalid",
        _ => "",
    }
}

/// Replaces every secret value occurring in `text` with a masked marker.
pub fn redact_secrets(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for sec in secrets {
        let sec = sec.trim();
        if sec.chars().count() < 8 {
            continue;
        }
        if out.contains(sec) {
            out = out.replace(sec, "***");
        }
        let encoded = percent_encode_query(sec);
        if encoded != sec && out.contains(&encoded) {
            out = out.replace(&encoded, "***");
        }
    }
    out
}

fn telegram_request(http: &Client, cfg: &TelegramConfig, payload: &AlertPayload) -> reqwest::RequestBuilder {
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
    http.post(url).json(&body)
}

fn discord_request(http: &Client, cfg: &DiscordConfig, payload: &AlertPayload) -> reqwest::RequestBuilder {
    let embed_color: u32 = match payload.category {
        AlertCategory::Anomaly => 0xCE2242,
        AlertCategory::LiquidityBoxPlot => 0x185ADB,
        AlertCategory::Custom => 0x0A8764,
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
    http.post(cfg.webhook_url.trim()).json(&body)
}

/// Meta template parameters may not contain newlines, tabs or more than 4 consecutive spaces.
pub fn template_param_text(plain: &str) -> String {
    let one_line = plain
        .replace(['\r', '\t'], " ")
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let squashed = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&squashed, 1000)
}

fn whatsapp_request(http: &Client, cfg: &WhatsAppConfig, payload: &AlertPayload) -> reqwest::RequestBuilder {
    let plain = payload.to_plain_text();
    let phone_digits: String = cfg
        .recipient_phone
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();

    match cfg.provider {
        WhatsAppProvider::MetaCloudApi => {
            let url = format!(
                "https://graph.facebook.com/v21.0/{}/messages",
                cfg.phone_number_id.trim()
            );
            let template = cfg.meta_template_name.trim();
            let body = if template.is_empty() {
                json!({
                    "messaging_product": "whatsapp",
                    "to": phone_digits,
                    "type": "text",
                    "text": { "preview_url": false, "body": plain }
                })
            } else {
                let lang = if cfg.meta_template_lang.trim().is_empty() {
                    "en".to_string()
                } else {
                    cfg.meta_template_lang.trim().to_string()
                };
                json!({
                    "messaging_product": "whatsapp",
                    "to": phone_digits,
                    "type": "template",
                    "template": {
                        "name": template,
                        "language": { "code": lang },
                        "components": [{
                            "type": "body",
                            "parameters": [{ "type": "text", "text": template_param_text(&plain) }]
                        }]
                    }
                })
            };
            http.post(url)
                .bearer_auth(cfg.api_key_or_token.trim())
                .json(&body)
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
                http.post(key_or_url).json(&body)
            } else {
                let url = format!(
                    "https://api.callmebot.com/whatsapp.php?phone={}&text={}&apikey={}",
                    percent_encode_query(&phone_digits),
                    percent_encode_query(&plain),
                    percent_encode_query(key_or_url)
                );
                http.get(url)
            }
        }
    }
}

/// Quantity a custom rule watches on each live tracker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CustomMetric {
    /// CMC `percent_change_1h` (%).
    Change1hPct,
    /// CMC `percent_change_24h` (%).
    Change24hPct,
    /// Price move since the previous received sample (%).
    StepChangePct,
    /// Price move versus the rule's own reference price (%), e.g. an entry price.
    ChangeFromReferencePct,
    /// Last price (USD).
    PriceUsd,
    /// 24h volume versus its long-run average (%): +50 means 1.5x the usual volume.
    VolumeVsAveragePct,
    /// 24h volume (USD).
    Volume24hUsd,
    /// Strongest statistical Z-score across volume/return channels (σ).
    ZScore,
}

impl CustomMetric {
    pub const ALL: [CustomMetric; 8] = [
        CustomMetric::Change1hPct,
        CustomMetric::Change24hPct,
        CustomMetric::StepChangePct,
        CustomMetric::ChangeFromReferencePct,
        CustomMetric::PriceUsd,
        CustomMetric::VolumeVsAveragePct,
        CustomMetric::Volume24hUsd,
        CustomMetric::ZScore,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Change1hPct => "1h Change",
            Self::Change24hPct => "24h Change",
            Self::StepChangePct => "Tick-to-Tick Change",
            Self::ChangeFromReferencePct => "Change vs Ref Price",
            Self::PriceUsd => "Last Price",
            Self::VolumeVsAveragePct => "Volume vs Avg",
            Self::Volume24hUsd => "24h Volume",
            Self::ZScore => "Anomaly Z-Score",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::PriceUsd | Self::Volume24hUsd => "USD",
            Self::ZScore => "σ",
            _ => "%",
        }
    }

    pub fn is_percent(self) -> bool {
        self.unit() == "%"
    }

    pub fn format_value(self, v: f64) -> String {
        match self {
            Self::PriceUsd => format_price(v),
            Self::Volume24hUsd => format_usd_compact(v),
            Self::ZScore => format!("{v:+.2}σ"),
            _ => format!("{v:+.2}%"),
        }
    }

    /// Current value on `tr`, or `None` when it is not defined yet (no reference price,
    /// no baseline, no previous sample).
    pub fn value_of(self, tr: &AssetAnomalyTracker, reference_price: f64) -> Option<f64> {
        let v = match self {
            Self::Change1hPct => tr.latest_change_1h,
            Self::Change24hPct => tr.latest_change_24h,
            Self::StepChangePct => {
                if tr.prev_price.is_none() || tr.plot_history.len() < 2 || tr.latest_gap_reset {
                    return None;
                }
                ((tr.latest_log_return_bps / 10_000.0).exp() - 1.0) * 100.0
            }
            Self::ChangeFromReferencePct => {
                if !(reference_price.is_finite() && reference_price > 0.0) || tr.latest_price <= 0.0 {
                    return None;
                }
                (tr.latest_price / reference_price - 1.0) * 100.0
            }
            Self::PriceUsd => tr.latest_price,
            Self::VolumeVsAveragePct => {
                let mean = tr.volume_welford.mean();
                if tr.volume_welford.count() < 5 || mean <= 1.0 {
                    return None;
                }
                (tr.latest_volume / mean - 1.0) * 100.0
            }
            Self::Volume24hUsd => tr.latest_volume,
            Self::ZScore => tr.dominant_z_score(),
        };
        v.is_finite().then_some(v)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CustomComparator {
    /// value ≥ threshold
    AtLeast,
    /// value ≤ threshold
    AtMost,
    /// |value| ≥ threshold (either direction)
    AbsAtLeast,
}

impl CustomComparator {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::AtLeast => "≥",
            Self::AtMost => "≤",
            Self::AbsAtLeast => "|val| ≥",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AtLeast => "At Least (≥)",
            Self::AtMost => "At Most (≤)",
            Self::AbsAtLeast => "Abs At Least (±)",
        }
    }

    pub fn holds(self, value: f64, threshold: f64) -> bool {
        match self {
            Self::AtLeast => value >= threshold,
            Self::AtMost => value <= threshold,
            Self::AbsAtLeast => value.abs() >= threshold.abs(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CustomTriggerMode {
    /// Alert once when the condition becomes true; re-arm after it turns false again.
    OnCross,
    /// Alert every cooldown period while the condition stays true.
    WhileTrue,
}

impl CustomTriggerMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::OnCross => "Once on Cross",
            Self::WhileTrue => "Repeat While Active",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomAlertRule {
    pub id: u64,
    pub enabled: bool,
    /// Optional label shown in the alert title.
    #[serde(default)]
    pub name: String,
    /// Comma/space separated symbols; empty = every tracked symbol.
    pub symbol_filter: String,
    pub metric: CustomMetric,
    pub comparator: CustomComparator,
    pub threshold: f64,
    /// Only used by `CustomMetric::ChangeFromReferencePct`.
    #[serde(default)]
    pub reference_price: f64,
    pub trigger: CustomTriggerMode,
    pub cooldown_secs: u64,
    pub use_telegram: bool,
    pub use_discord: bool,
    pub use_whatsapp: bool,
}

impl CustomAlertRule {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            enabled: true,
            name: String::new(),
            symbol_filter: "BTC".into(),
            metric: CustomMetric::Change1hPct,
            comparator: CustomComparator::AbsAtLeast,
            threshold: 3.0,
            reference_price: 0.0,
            trigger: CustomTriggerMode::OnCross,
            cooldown_secs: 300,
            use_telegram: true,
            use_discord: true,
            use_whatsapp: true,
        }
    }

    /// Human readable condition, e.g. `BTC · 1h Change |val| ≥ 3.00%`.
    pub fn describe(&self) -> String {
        let target = if self.symbol_filter.trim().is_empty() {
            "All Assets".to_string()
        } else {
            self.symbol_filter.trim().to_string()
        };
        let thr = match self.metric {
            CustomMetric::PriceUsd => format_price(self.threshold),
            CustomMetric::Volume24hUsd => format_usd_compact(self.threshold),
            CustomMetric::ZScore => format!("{:.2}σ", self.threshold),
            _ => format!("{:.2}%", self.threshold),
        };
        let reference = if self.metric == CustomMetric::ChangeFromReferencePct {
            format!(" (ref {})", format_price(self.reference_price))
        } else {
            String::new()
        };
        format!(
            "{target} · {}{reference} {} {thr}",
            self.metric.label(),
            self.comparator.symbol()
        )
    }

    /// The watched value when the rule applies to `tr` and its condition holds.
    pub fn matched_value(&self, tr: &AssetAnomalyTracker) -> Option<f64> {
        if !self.enabled || !self.threshold.is_finite() {
            return None;
        }
        if !matches_symbol_filter(&self.symbol_filter, &tr.symbol) {
            return None;
        }
        let v = self.metric.value_of(tr, self.reference_price)?;
        self.comparator.holds(v, self.threshold).then_some(v)
    }

    pub fn state_key(&self, tr: &AssetAnomalyTracker) -> String {
        format!("custom:{}:{}:{}", self.id, tr.symbol, tr.source)
    }

    pub fn build_payload(&self, tr: &AssetAnomalyTracker, value: f64) -> AlertPayload {
        let label = if self.name.trim().is_empty() {
            self.metric.label().to_string()
        } else {
            self.name.trim().to_string()
        };
        AlertPayload {
            category: AlertCategory::Custom,
            symbol: tr.symbol.clone(),
            title: format!(
                "[CMC Rule Alert] {} · {} {}",
                tr.symbol,
                label,
                self.metric.format_value(value)
            ),
            headline: format!("Rule matched: {}", self.describe()),
            fields: vec![
                ("Last Price".into(), format_price(tr.latest_price)),
                ("1h / 24h".into(), format!("{:+.2}% / {:+.2}%", tr.latest_change_1h, tr.latest_change_24h)),
                ("24h Volume".into(), format_usd_compact(tr.latest_volume)),
                ("Source".into(), tr.source.clone()),
            ],
            timestamp_utc: Utc::now().to_rfc3339(),
        }
    }
}

/// Edge/level trigger bookkeeping for custom rules, keyed by `CustomAlertRule::state_key`.
#[derive(Debug, Default)]
pub struct CustomRuleState {
    last_matched: HashMap<String, bool>,
}

impl CustomRuleState {
    /// Returns `true` when `rule` should fire now for the tracker identified by `key`, given
    /// whether its condition currently `matched`. Cooldowns are applied by the caller.
    pub fn should_fire(&mut self, key: &str, rule: &CustomAlertRule, matched: bool) -> bool {
        let was = self.last_matched.insert(key.to_string(), matched).unwrap_or(false);
        match rule.trigger {
            CustomTriggerMode::OnCross => matched && !was,
            CustomTriggerMode::WhileTrue => matched,
        }
    }

    /// Re-arms an edge-triggered rule whose delivery failed, so the next tick retries it.
    pub fn rearm(&mut self, key: &str) {
        self.last_matched.remove(key);
    }

    /// Drops state of rules that were deleted or edited.
    pub fn forget_rule(&mut self, rule_id: u64) {
        let prefix = format!("custom:{rule_id}:");
        self.last_matched.retain(|k, _| !k.starts_with(&prefix));
    }

    pub fn clear(&mut self) {
        self.last_matched.clear();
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
    let mut out = String::with_capacity(s.len().min(max_chars + 4));
    for (i, ch) in s.chars().enumerate() {
        if i == max_chars {
            out.push('…');
            break;
        }
        out.push(match ch {
            '\r' | '\n' => ' ',
            other => other,
        });
    }
    out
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
                aggregate: false,
            },
            MarketQuote {
                exchange: "ThinPool".into(),
                chain: "Ethereum".into(),
                pair: "OUSG/USDC".into(),
                market_type: MarketType::Dex,
                price_usd: 109.2,
                volume_24h_usd: 500_000.0,
                aggregate: false,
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

    fn tracker_with(symbol: &str, prices: &[f64]) -> AssetAnomalyTracker {
        let mut tr = AssetAnomalyTracker::new(symbol.into(), symbol.into(), "CMC Spot".into(), 10);
        for (i, p) in prices.iter().enumerate() {
            let ts = format!("2026-12-05T00:{:02}:00Z", i);
            tr.ingest(i as u64, ts, *p, 1e9, 2.5);
        }
        tr
    }

    #[test]
    fn test_custom_rule_percent_threshold_and_symbol_filter() {
        let mut tr = tracker_with("BTC", &[100_000.0, 100_100.0]);
        tr.latest_change_1h = 5.4;
        let mut rule = CustomAlertRule::new(1);
        rule.metric = CustomMetric::Change1hPct;
        rule.comparator = CustomComparator::AtLeast;
        rule.threshold = 5.0;
        rule.symbol_filter = "BTC".into();
        assert_eq!(rule.matched_value(&tr), Some(5.4));

        rule.threshold = 6.0;
        assert!(rule.matched_value(&tr).is_none());

        rule.threshold = 5.0;
        rule.symbol_filter = "ETH".into();
        assert!(rule.matched_value(&tr).is_none());

        // ± form: a -5.4% move also satisfies |value| >= 5
        rule.symbol_filter.clear();
        rule.comparator = CustomComparator::AbsAtLeast;
        tr.latest_change_1h = -5.4;
        assert_eq!(rule.matched_value(&tr), Some(-5.4));
        let payload = rule.build_payload(&tr, -5.4);
        assert!(payload.title.contains("-5.40%"), "{}", payload.title);
        assert_eq!(payload.category, AlertCategory::Custom);
    }

    #[test]
    fn test_custom_rule_price_level_reference_and_step_change() {
        let tr = tracker_with("ETH", &[3_000.0, 3_000.0, 3_150.0]);
        let mut rule = CustomAlertRule::new(2);
        rule.symbol_filter = "ETH".into();

        rule.metric = CustomMetric::PriceUsd;
        rule.comparator = CustomComparator::AtLeast;
        rule.threshold = 3_100.0;
        assert_eq!(rule.matched_value(&tr), Some(3_150.0));

        rule.metric = CustomMetric::ChangeFromReferencePct;
        rule.threshold = 10.0;
        rule.reference_price = 0.0;
        assert!(rule.matched_value(&tr).is_none(), "no reference price -> undefined");
        rule.reference_price = 2_800.0; // +12.5%
        let v = rule.matched_value(&tr).unwrap();
        assert!((v - 12.5).abs() < 1e-9);

        rule.metric = CustomMetric::StepChangePct;
        rule.threshold = 4.9;
        let step = rule.matched_value(&tr).unwrap();
        assert!((step - 5.0).abs() < 1e-9, "step={step}");
    }

    #[test]
    fn test_custom_rule_on_cross_fires_once_until_rearmed() {
        let rule = CustomAlertRule {
            trigger: CustomTriggerMode::OnCross,
            ..CustomAlertRule::new(3)
        };
        let mut st = CustomRuleState::default();
        assert!(st.should_fire("k", &rule, true), "first crossing fires");
        assert!(!st.should_fire("k", &rule, true), "still above: no repeat");
        assert!(!st.should_fire("k", &rule, false));
        assert!(st.should_fire("k", &rule, true), "re-cross fires again");
        st.rearm("k");
        assert!(st.should_fire("k", &rule, true), "failed delivery re-armed");

        let level = CustomAlertRule {
            trigger: CustomTriggerMode::WhileTrue,
            ..CustomAlertRule::new(4)
        };
        assert!(st.should_fire("w", &level, true));
        assert!(st.should_fire("w", &level, true));
    }

    #[test]
    fn test_custom_rule_roundtrips_through_settings_json() {
        let mut rule = CustomAlertRule::new(9);
        rule.metric = CustomMetric::VolumeVsAveragePct;
        rule.threshold = 50.0;
        let json = serde_json::to_string(&rule).unwrap();
        let back: CustomAlertRule = serde_json::from_str(&json).unwrap();
        assert_eq!(back.metric, CustomMetric::VolumeVsAveragePct);
        assert_eq!(back.threshold, 50.0);
        assert!(back.describe().contains("Volume vs Avg"));
    }

    #[test]
    fn test_redact_secrets_masks_tokens_in_delivery_details() {
        let mut cfg = AlertChannelsConfig::default();
        cfg.telegram.bot_token = "123456:ABCdefGhIJKlmnoPQRstu".into();
        cfg.discord.webhook_url = "https://discord.com/api/webhooks/42/SeCrEtWeBhOoKtOkEn".into();
        let secrets = cfg.secret_values();
        let leaked = "Connection error: error sending request for url (https://api.telegram.org/bot123456:ABCdefGhIJKlmnoPQRstu/sendMessage) · https://discord.com/api/webhooks/42/SeCrEtWeBhOoKtOkEn";
        let clean = redact_secrets(leaked, &secrets);
        assert!(!clean.contains("ABCdefGhIJ"), "{clean}");
        assert!(!clean.contains("SeCrEtWeBhOoKtOkEn"), "{clean}");
    }

    #[tokio::test]
    async fn test_connection_error_detail_does_not_contain_the_request_url() {
        // Port 9 on localhost refuses connections; the URL carries a fake bot token.
        let http = Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let payload = AlertPayload::sample_test("Telegram", "BTC");
        let (rec, retry) = send_once(
            ChannelKind::Telegram,
            &payload,
            &[],
            http.post("http://127.0.0.1:9/botFAKE_TOKEN_SHOULD_NOT_LEAK/sendMessage"),
        )
        .await;
        assert!(!rec.success);
        assert!(!rec.detail.contains("FAKE_TOKEN_SHOULD_NOT_LEAK"), "{}", rec.detail);
        assert!(retry.is_some(), "connection errors are retried");
    }

    #[test]
    fn test_retry_policy_only_for_transient_failures() {
        assert!(retry_delay(400, None, r#"{"ok":false}"#).is_none());
        assert!(retry_delay(401, None, "").is_none());
        assert_eq!(retry_delay(502, None, ""), Some(Duration::from_millis(800)));
        let tg = retry_delay(429, None, r#"{"ok":false,"parameters":{"retry_after":3}}"#);
        assert_eq!(tg, Some(Duration::from_secs(3)));
        let dc = retry_delay(429, None, r#"{"retry_after":0.5}"#);
        assert_eq!(dc, Some(Duration::from_millis(500)));
        let capped = retry_delay(429, Some(120.0), "");
        assert_eq!(capped, Some(MAX_RETRY_WAIT));
    }

    #[test]
    fn test_whatsapp_template_param_is_single_line() {
        let p = template_param_text("[Title]\nBody  line\n\n• Field:    value\tend");
        assert!(!p.contains('\n') && !p.contains('\t') && !p.contains("  "), "{p}");
        assert!(p.contains("[Title] · Body line · • Field: value end"), "{p}");
    }

    #[test]
    fn test_hhi_condition_needs_enough_identified_coverage() {
        // One identified venue with 40% of volume + a 60% residual bucket: HHI lower bound 1600.
        let quotes = vec![
            MarketQuote {
                exchange: "OnlyVenue".into(),
                chain: "CEX".into(),
                pair: "X/USD".into(),
                market_type: MarketType::Cex,
                price_usd: 10.0,
                volume_24h_usd: 4e6,
                aggregate: false,
            },
            MarketQuote {
                exchange: "Other Global CEXs".into(),
                chain: "CEX".into(),
                pair: "X/USD (CEX Residual)".into(),
                market_type: MarketType::Cex,
                price_usd: 10.0,
                volume_24h_usd: 6e6,
                aggregate: true,
            },
        ];
        let rep = analyze_asset_liquidity("X".into(), "X".into(), "RWA".into(), &quotes);
        assert!((rep.hhi.hhi_10000 - 1600.0).abs() < 1e-6);
        let rule = LiquidityAlertRule {
            enabled: true,
            join_mode: ConditionJoinMode::Any,
            check_spread: false,
            check_hhi: true,
            min_hhi: 1500.0,
            check_outliers: false,
            check_risk_score: false,
            ..Default::default()
        };
        assert!(
            rule.evaluate(&rep).is_none(),
            "40% coverage: HHI is not trustworthy enough to alert"
        );
    }

    #[test]
    fn test_cooldown_registry_blocks_duplicates() {
        let mut reg = AlertCooldownRegistry::default();
        assert!(reg.try_acquire("anom:BTC", 60));
        assert!(!reg.try_acquire("anom:BTC", 60));
        assert!(reg.try_acquire("anom:ETH", 60));
    }
}
