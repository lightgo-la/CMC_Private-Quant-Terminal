use crate::alerts::{
    dispatch_multichannel_alert, matches_symbol_filter, redact_secrets, AlertCategory,
    AlertChannelsConfig, AlertCooldownRegistry, AlertDeliveryRecord, AlertPayload,
    AnomalyAlertRule, ChannelKind, CustomAlertRule, CustomRuleState, LiquidityAlertRule,
};
use crate::data::credit_budget::{self, BudgetInput, BudgetPlan};
use crate::data::cmc_client::{
    build_shared_http_client, load_api_key_from_env_or_dotenv, CmcApiClient, LiveFetchDiagnostics,
};
use crate::data::models::{AnomalyEvent, AssetMarketsSnapshot, CmcKeyInfo, MarketTick};
use crate::data::{dotenv_file_has_key, resolve_project_file};
use crate::mcp::{
    build_mcp_anomaly_payload, run_local_mcp_bridge, BridgeBindState, McpSharedState,
};
use crate::stats::liquidity::{analyze_asset_liquidity, AssetLiquidityReport, RiskLevel};
use crate::stats::online::{prune_stale_trackers, AssetAnomalyTracker};
use crate::storage::{DbWriteCommand, PersistenceWorker, SecretVault, WarmStartBundle};
use crate::ui::anomaly_tab::{
    compute_visible_watchlist_indices, render_anomaly_tab, AnomalyChartView, AnomalyViewContext,
    MultiZMetric, WatchlistFilter, WatchlistSortState,
};
use crate::ui::liquidity_tab::{
    render_liquidity_tab, BoxPlotViewMode, LiquiditySortState, LiquidityViewContext,
};
use crate::ui::mcp_settings_tab::{render_mcp_settings_tab, HubViewContext};
use crate::ui::theme::{
    accent_bar, card_frame, gold_action_button, live_dot, nav_item, paint_brand_crest,
    render_floating_toast, status_pill, ToastKind, ToastNotice, ACCENT_AMBER, ACCENT_CRIMSON,
    ACCENT_DISCORD, ACCENT_EMERALD, ACCENT_GOLD, ACCENT_GOLD_METALLIC, ACCENT_TELEGRAM,
    ACCENT_VIOLET, ACCENT_WHATSAPP, BG_CANVAS, BG_CARD, BG_HEADER_BAR, BG_PANEL, BORDER_SUBTLE,
    TEXT_GOLD_STRONG, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::{format_price, format_usd_compact};
use chrono::Utc;
use egui::{CornerRadius, CursorIcon, Frame, Key, Margin, ProgressBar, RichText, Sense, Stroke};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{mpsc, Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum ActiveTab {
    AnomalyDetection,
    LiquidityBoxPlot,
    McpSettings,
}

impl ActiveTab {
    fn step_code(self) -> &'static str {
        match self {
            Self::AnomalyDetection => "01",
            Self::LiquidityBoxPlot => "02",
            Self::McpSettings => "03",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::AnomalyDetection => "실시간 CMC 이상치 감시 · 다중 비교 워크스페이스",
            Self::LiquidityBoxPlot => "실시간 멀티거래소 유동성 · 다차원 비교 Box Plot",
            Self::McpSettings => "멀티채널 알림 허브 & 로컬 MCP 센터",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct TerminalSettings {
    active_tab: ActiveTab,
    z_threshold: f64,
    rolling_window: usize,
    /// User floor for the anomaly tick poll (the credit budget may only lengthen it).
    poll_interval_secs: f32,
    liquidity_interval_secs: f32,
    custom_alert_rules: Vec<CustomAlertRule>,
    anomaly_chart_view: AnomalyChartView,
    multi_z_metric: MultiZMetric,
    compared_anomaly_keys: Vec<String>,
    pin_selected_in_compare: bool,
    boxplot_mode: BoxPlotViewMode,
    compared_liquidity_assets: Vec<String>,
    full_width_liquidity_chart: bool,
    anomaly_alert_rule: AnomalyAlertRule,
    liquidity_alert_rule: LiquidityAlertRule,
    alert_channels: AlertChannelsConfig,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            active_tab: ActiveTab::AnomalyDetection,
            z_threshold: 2.5,
            rolling_window: 20,
            poll_interval_secs: credit_budget::DEFAULT_TICK_INTERVAL_SECS as f32,
            liquidity_interval_secs: credit_budget::DEFAULT_LIQUIDITY_INTERVAL_SECS as f32,
            custom_alert_rules: Vec::new(),
            anomaly_chart_view: AnomalyChartView::Dual,
            multi_z_metric: MultiZMetric::DominantSignedZ,
            compared_anomaly_keys: Vec::new(),
            pin_selected_in_compare: true,
            boxplot_mode: BoxPlotViewMode::AllAssetsDeviationBps,
            compared_liquidity_assets: Vec::new(),
            full_width_liquidity_chart: false,
            anomaly_alert_rule: AnomalyAlertRule::default(),
            liquidity_alert_rule: LiquidityAlertRule::default(),
            alert_channels: AlertChannelsConfig::default(),
        }
    }
}

const SETTINGS_FILE: &str = "terminal_settings.json";
const MCP_PORT: u16 = 8787;
const MAX_RING_LOG_ITEMS: usize = 200;
const SETTINGS_SAVE_DEBOUNCE: Duration = Duration::from_millis(450);
const KEY_INFO_REFRESH_INTERVAL: Duration = Duration::from_secs(180);
/// Trackers not seen in any feed for this long are dropped (rotating DEX pools, delisted coins).
const TRACKER_STALE_SECS: i64 = 6 * 3_600;
const MAX_TRACKERS: usize = 64;

enum AsyncResult {
    KeyInfo {
        epoch: u64,
        result: Result<(CmcKeyInfo, u128), String>,
    },
    LiveTicks {
        epoch: u64,
        result: Result<(Vec<MarketTick>, LiveFetchDiagnostics), String>,
    },
    LiveRwaSnapshots {
        epoch: u64,
        result: Result<(Vec<AssetMarketsSnapshot>, LiveFetchDiagnostics), String>,
    },
    AlertDelivered {
        cooldown_key: Option<String>,
        records: Vec<AlertDeliveryRecord>,
    },
}

pub struct CmcQuantApp {
    rt: Arc<Runtime>,
    http_client: Client,
    db_worker: PersistenceWorker,
    sqlite_db_label: String,
    request_epoch: u64,
    active_tab: ActiveTab,
    api_key: String,
    focus_api_key_next_frame: bool,
    key_info: Option<CmcKeyInfo>,
    last_key_info_fetch: Option<Instant>,
    last_latency_ms: Option<u128>,
    partial_feed_notice: Option<String>,
    polling_enabled: bool,
    poll_interval_secs: f32,
    liquidity_interval_secs: f32,
    tick_cost_estimate: f64,
    liquidity_cost_estimate: f64,
    budget_exhausted_notified: bool,
    last_poll: Instant,
    last_liquidity_auto_poll: Instant,
    settings_dirty_since: Option<Instant>,
    secrets_dirty: bool,
    tick_counter: u64,
    next_anomaly_id: u64,

    z_threshold: f64,
    rolling_window: usize,
    filter_mode: WatchlistFilter,
    chart_view: AnomalyChartView,
    multi_z_metric: MultiZMetric,
    compared_anomaly_keys: Vec<String>,
    pin_selected_in_compare: bool,
    watchlist_sort: WatchlistSortState,
    search_query: String,
    trackers: Vec<AssetAnomalyTracker>,
    selected_tracker_idx: usize,
    anomalies: VecDeque<AnomalyEvent>,
    cached_mcp_json: String,
    show_anomaly_alert_drawer: bool,

    liquidity_reports: Vec<AssetLiquidityReport>,
    selected_liquidity_idx: usize,
    boxplot_mode: BoxPlotViewMode,
    compared_liquidity_assets: Vec<String>,
    full_width_liquidity_chart: bool,
    liquidity_sort: LiquiditySortState,
    show_liquidity_alert_drawer: bool,

    anomaly_alert_rule: AnomalyAlertRule,
    liquidity_alert_rule: LiquidityAlertRule,
    alert_channels: AlertChannelsConfig,
    alert_cooldowns: AlertCooldownRegistry,
    delivery_logs: VecDeque<AlertDeliveryRecord>,
    custom_alert_rules: Vec<CustomAlertRule>,
    custom_rule_state: CustomRuleState,

    tx: mpsc::Sender<AsyncResult>,
    rx: mpsc::Receiver<AsyncResult>,
    in_flight_ticks: bool,
    in_flight_rwa: bool,

    mcp_shared: Arc<RwLock<McpSharedState>>,
    mcp_bind_state_cache: BridgeBindState,
    status_message: String,
    toast: Option<ToastNotice>,
}

impl CmcQuantApp {
    pub fn new(rt: Arc<Runtime>) -> Self {
        let (tx, rx) = mpsc::channel();
        let http_client = build_shared_http_client();
        let (mut saved, had_legacy_plaintext) = load_settings_with_legacy_flag();
        let (vault_cmc_key, migrated_legacy) =
            SecretVault::hydrate_and_migrate(&mut saved.alert_channels, had_legacy_plaintext);

        let api_key = if !vault_cmc_key.is_empty() {
            vault_cmc_key
        } else {
            load_api_key_from_env_or_dotenv()
        };
        let has_key = !api_key.trim().is_empty();

        // A key that only exists in the plaintext .env is copied into the OS credential vault,
        // and the user is told the .env line can be deleted (the app never deletes it itself).
        let mut startup_notice: Option<String> = None;
        if has_key && !SecretVault::vault_has("cmc_api_key") {
            let _ = SecretVault::save_secret("cmc_api_key", &api_key);
        }
        if dotenv_file_has_key("CMC_API_KEY") && SecretVault::vault_has("cmc_api_key") {
            startup_notice = Some(
                "CMC 키가 Windows 자격 증명에 저장돼 있습니다. 프로젝트 폴더 .env의 CMC_API_KEY 줄(평문, OneDrive 동기화 대상)은 지워도 됩니다."
                    .to_string(),
            );
        }

        let z_threshold = sanitize_f64(saved.z_threshold, 1.5, 5.0, 2.5);
        let rolling_window = saved.rolling_window.clamp(5, 60);
        let poll_interval = credit_budget::clamp_user_interval(saved.poll_interval_secs as f64) as f32;
        let liquidity_interval =
            credit_budget::clamp_user_interval(saved.liquidity_interval_secs as f64) as f32;

        let (db_worker, warm_live) = PersistenceWorker::spawn_default();
        let sqlite_db_label = db_worker.db_path().display().to_string();
        let WarmStartBundle {
            mut trackers,
            anomalies,
            next_anomaly_id,
            liquidity_reports,
            mut delivery_logs,
        } = warm_live.unwrap_or_default();

        // Older builds wrote reqwest errors (with the Telegram bot token in the URL) into the
        // delivery log: mask them in memory and in SQLite.
        let secrets = saved.alert_channels.secret_values();
        if !secrets.is_empty() {
            for rec in &mut delivery_logs {
                rec.detail = redact_secrets(&rec.detail, &secrets);
            }
            db_worker.send(DbWriteCommand::ScrubSecrets(secrets));
        }

        let mut restored_tick_counter = 0u64;
        for tr in &mut trackers {
            tr.migrate_after_load();
            if tr.volume_rolling.window_size() != rolling_window {
                tr.set_rolling_window(rolling_window);
            }
            if let Some(last_pt) = tr.plot_history.back() {
                restored_tick_counter = restored_tick_counter.max(last_pt.tick_index);
            }
        }
        let warm_started = !trackers.is_empty();

        let vec_anoms: Vec<AnomalyEvent> = anomalies.iter().cloned().collect();
        let mcp_shared = Arc::new(RwLock::new(McpSharedState {
            z_threshold,
            anomalies: vec_anoms.clone(),
            liquidity_reports: liquidity_reports.clone(),
            bind_state: BridgeBindState::Starting,
        }));

        let mcp_clone = Arc::clone(&mcp_shared);
        rt.spawn(async move {
            let _ = run_local_mcp_bridge(MCP_PORT, mcp_clone).await;
        });

        let initial_payload = build_mcp_anomaly_payload(&vec_anoms, z_threshold);
        let initial_json =
            serde_json::to_string_pretty(&initial_payload).unwrap_or_else(|_| "{}".into());

        let mut app = Self {
            rt,
            http_client,
            db_worker,
            sqlite_db_label,
            request_epoch: 1,
            active_tab: saved.active_tab,
            api_key,
            focus_api_key_next_frame: false,
            key_info: None,
            last_key_info_fetch: None,
            last_latency_ms: None,
            partial_feed_notice: None,
            polling_enabled: true,
            poll_interval_secs: poll_interval,
            liquidity_interval_secs: liquidity_interval,
            tick_cost_estimate: credit_budget::DEFAULT_TICK_CREDITS,
            liquidity_cost_estimate: credit_budget::DEFAULT_LIQUIDITY_CREDITS,
            budget_exhausted_notified: false,
            last_poll: Instant::now(),
            last_liquidity_auto_poll: Instant::now(),
            settings_dirty_since: None,
            secrets_dirty: false,
            tick_counter: restored_tick_counter,
            next_anomaly_id: next_anomaly_id.max(1),
            z_threshold,
            rolling_window,
            filter_mode: WatchlistFilter::All,
            chart_view: saved.anomaly_chart_view,
            multi_z_metric: saved.multi_z_metric,
            compared_anomaly_keys: saved.compared_anomaly_keys,
            pin_selected_in_compare: saved.pin_selected_in_compare,
            watchlist_sort: WatchlistSortState::default(),
            search_query: String::new(),
            trackers,
            selected_tracker_idx: 0,
            anomalies,
            cached_mcp_json: initial_json,
            show_anomaly_alert_drawer: false,
            liquidity_reports,
            selected_liquidity_idx: 0,
            boxplot_mode: saved.boxplot_mode,
            compared_liquidity_assets: saved.compared_liquidity_assets,
            full_width_liquidity_chart: saved.full_width_liquidity_chart,
            liquidity_sort: LiquiditySortState::default(),
            show_liquidity_alert_drawer: false,
            anomaly_alert_rule: saved.anomaly_alert_rule,
            liquidity_alert_rule: saved.liquidity_alert_rule,
            alert_channels: saved.alert_channels,
            alert_cooldowns: AlertCooldownRegistry::default(),
            delivery_logs,
            custom_alert_rules: saved.custom_alert_rules,
            custom_rule_state: CustomRuleState::default(),
            tx,
            rx,
            in_flight_ticks: false,
            in_flight_rwa: false,
            mcp_shared,
            mcp_bind_state_cache: BridgeBindState::Starting,
            status_message: if has_key {
                if warm_started {
                    format!("CMC Live 웜스타트 복원 (#{restored_tick_counter})")
                } else {
                    "CMC Live 실시간 연결 중...".into()
                }
            } else {
                "CMC API Key 등록 필요".into()
            },
            toast: startup_notice.map(|m| ToastNotice::new(m, ToastKind::Info)),
        };

        if migrated_legacy {
            app.flush_settings_now(true);
        }

        if has_key {
            app.fetch_key_info(true);
            app.trigger_tick_poll();
            app.trigger_rwa_refresh(false);
        }

        app
    }

    fn has_api_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    fn mark_settings_dirty(&mut self, secrets_changed: bool) {
        if self.settings_dirty_since.is_none() {
            self.settings_dirty_since = Some(Instant::now());
        }
        self.secrets_dirty |= secrets_changed;
    }

    fn flush_settings_if_due(&mut self) {
        if let Some(since) = self.settings_dirty_since {
            if since.elapsed() >= SETTINGS_SAVE_DEBOUNCE {
                let sync_secrets = self.secrets_dirty;
                self.flush_settings_now(sync_secrets);
            }
        }
    }

    fn flush_settings_now(&mut self, sync_secrets: bool) {
        self.settings_dirty_since = None;
        if sync_secrets {
            self.secrets_dirty = false;
            let _ = SecretVault::persist_all(&self.api_key, &self.alert_channels);
        }
        let settings = TerminalSettings {
            active_tab: self.active_tab,
            z_threshold: self.z_threshold,
            rolling_window: self.rolling_window,
            poll_interval_secs: self.poll_interval_secs,
            liquidity_interval_secs: self.liquidity_interval_secs,
            custom_alert_rules: self.custom_alert_rules.clone(),
            anomaly_chart_view: self.chart_view,
            multi_z_metric: self.multi_z_metric,
            compared_anomaly_keys: self.compared_anomaly_keys.clone(),
            pin_selected_in_compare: self.pin_selected_in_compare,
            boxplot_mode: self.boxplot_mode,
            compared_liquidity_assets: self.compared_liquidity_assets.clone(),
            full_width_liquidity_chart: self.full_width_liquidity_chart,
            anomaly_alert_rule: self.anomaly_alert_rule.clone(),
            liquidity_alert_rule: self.liquidity_alert_rule.clone(),
            alert_channels: self.alert_channels.clone(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&settings) {
            let path = resolve_project_file(SETTINGS_FILE);
            let tmp_path = path.with_extension("json.tmp");
            if std::fs::write(&tmp_path, &json).is_ok() {
                let _ = std::fs::rename(&tmp_path, &path);
            } else {
                let _ = std::fs::write(&path, json);
            }
        }
    }

    fn refresh_mcp_bind_state_cache(&mut self) {
        let guard = self
            .mcp_shared
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.mcp_bind_state_cache != guard.bind_state {
            self.mcp_bind_state_cache = guard.bind_state.clone();
        }
    }

    fn dispatch_alert(
        &mut self,
        payload: AlertPayload,
        send_tg: bool,
        send_dc: bool,
        send_wa: bool,
        notify_if_unconfigured: bool,
        cooldown_key: Option<String>,
    ) {
        let any_ready = (send_tg && self.alert_channels.telegram.is_ready())
            || (send_dc && self.alert_channels.discord.is_ready())
            || (send_wa && self.alert_channels.whatsapp.is_ready());

        if !any_ready {
            if let Some(ck) = &cooldown_key {
                self.alert_cooldowns.release(ck);
            }
            if notify_if_unconfigured {
                self.active_tab = ActiveTab::McpSettings;
                self.toast = Some(ToastNotice::new(
                    "활성화된 알림 채널이 없습니다. '03 알림 · MCP 센터'에서 토큰/웹훅을 설정해 주세요.",
                    ToastKind::Info,
                ));
            }
            return;
        }

        let http = self.http_client.clone();
        let channels_snapshot = self.alert_channels.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let records = dispatch_multichannel_alert(
                http,
                channels_snapshot,
                payload,
                send_tg,
                send_dc,
                send_wa,
            )
            .await;
            let _ = tx.send(AsyncResult::AlertDelivered {
                cooldown_key,
                records,
            });
        });
    }

    fn send_manual_anomaly_briefing_for_selected(&mut self) {
        let Some(tr) = self.trackers.get(self.selected_tracker_idx) else {
            return;
        };
        let (dom_chan, dom_z) = tr.dominant_channel_and_z();
        let vol_ratio = if tr.volume_welford.mean() > 1.0 {
            tr.latest_volume / tr.volume_welford.mean()
        } else {
            1.0
        };
        let payload = AlertPayload {
            category: AlertCategory::Anomaly,
            symbol: tr.symbol.clone(),
            title: format!(
                "[CMC 실시간 이상치 브리핑] {} ({} {:+.2}σ)",
                tr.symbol,
                dom_chan.label_ko(),
                dom_z
            ),
            headline: format!(
                "{} ({}) 실시간 Z-Score 및 거래량 요약입니다.",
                tr.symbol, tr.source
            ),
            fields: vec![
                ("현재 체결가".into(), format_price(tr.latest_price)),
                (
                    "24h 거래량".into(),
                    format!(
                        "{} (평균 대비 {:.2}x)",
                        format_usd_compact(tr.latest_volume),
                        vol_ratio
                    ),
                ),
                (
                    "로그거래량 Z".into(),
                    format!(
                        "Welford {:+.2}σ / Rolling {:+.2}σ",
                        tr.latest_welford_vol_z, tr.latest_rolling_vol_z
                    ),
                ),
                (
                    "로그수익률 Z".into(),
                    format!(
                        "Welford {:+.2}σ / Rolling {:+.2}σ ({:+.1} bps)",
                        tr.latest_welford_price_z,
                        tr.latest_rolling_price_z,
                        tr.latest_log_return_bps
                    ),
                ),
            ],
            timestamp_utc: Utc::now().to_rfc3339(),
        };
        self.dispatch_alert(
            payload,
            self.anomaly_alert_rule.use_telegram,
            self.anomaly_alert_rule.use_discord,
            self.anomaly_alert_rule.use_whatsapp,
            true,
            None,
        );
    }

    fn send_manual_liquidity_briefing_for_selected(&mut self) {
        let Some(rep) = self.liquidity_reports.get(self.selected_liquidity_idx) else {
            return;
        };
        let top_venue = rep
            .market_rows
            .first()
            .map(|r| format!("{} ({:.1}%)", r.exchange, r.share_pct))
            .unwrap_or_else(|| "-".into());
        let payload = AlertPayload {
            category: AlertCategory::LiquidityBoxPlot,
            symbol: rep.symbol.clone(),
            title: format!(
                "[CMC 실시간 유동성·Box Plot 브리핑] {} ({})",
                rep.symbol,
                rep.risk_level.label_ko()
            ),
            headline: format!(
                "{} ({}개 마켓) HHI 집중도 및 거래소 괴리율 리포트입니다.",
                rep.name, rep.market_count
            ),
            fields: vec![
                ("VWAP 평균가".into(), format_price(rep.spread.vwap)),
                (
                    "최대 스프레드".into(),
                    format!(
                        "{:.3}% ({:.1} bps)",
                        rep.spread.max_min_spread_pct, rep.spread.spread_bps
                    ),
                ),
                (
                    "HHI 집중도".into(),
                    format!("{:.0}점 · 1위 {}", rep.hhi.hhi_10000, top_venue),
                ),
                (
                    "이상치 거래소".into(),
                    format!(
                        "{}곳 (리스크 {:.1}/100)",
                        rep.deviation_bps_percentiles.outliers.len(),
                        rep.risk_score
                    ),
                ),
            ],
            timestamp_utc: Utc::now().to_rfc3339(),
        };
        self.dispatch_alert(
            payload,
            self.liquidity_alert_rule.use_telegram,
            self.liquidity_alert_rule.use_discord,
            self.liquidity_alert_rule.use_whatsapp,
            true,
            None,
        );
    }

    fn send_single_channel_test(&mut self, ch: ChannelKind) {
        let mut cfg = self.alert_channels.clone();
        let is_configured = match ch {
            ChannelKind::Telegram => {
                cfg.telegram.enabled = true;
                self.alert_channels.telegram.enabled = true;
                cfg.telegram.is_configured()
            }
            ChannelKind::Discord => {
                cfg.discord.enabled = true;
                self.alert_channels.discord.enabled = true;
                cfg.discord.is_configured()
            }
            ChannelKind::WhatsApp => {
                cfg.whatsapp.enabled = true;
                self.alert_channels.whatsapp.enabled = true;
                cfg.whatsapp.is_configured()
            }
        };

        if !is_configured {
            self.toast = Some(ToastNotice::new(
                format!("{} 채널의 토큰 또는 웹훅 정보를 먼저 입력해 주세요.", ch.label()),
                ToastKind::Error,
            ));
            return;
        }

        self.flush_settings_now(true);
        let http = self.http_client.clone();
        let payload = AlertPayload::sample_test(ch.label(), "BTC · PAXG");
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let records = dispatch_multichannel_alert(
                http,
                cfg,
                payload,
                ch == ChannelKind::Telegram,
                ch == ChannelKind::Discord,
                ch == ChannelKind::WhatsApp,
            )
            .await;
            let _ = tx.send(AsyncResult::AlertDelivered {
                cooldown_key: None,
                records,
            });
        });
    }

    fn fetch_key_info(&mut self, force: bool) {
        if !self.has_api_key() {
            return;
        }
        if !force
            && self
                .last_key_info_fetch
                .is_some_and(|t| t.elapsed() < KEY_INFO_REFRESH_INTERVAL)
        {
            return;
        }
        self.last_key_info_fetch = Some(Instant::now());
        let epoch = self.request_epoch;
        let client = CmcApiClient::with_client(self.http_client.clone(), self.api_key.clone());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let result = client.fetch_key_info().await;
            let _ = tx.send(AsyncResult::KeyInfo { epoch, result });
        });
    }

    fn reconnect_live_api(&mut self) {
        if !self.has_api_key() {
            self.focus_api_key_next_frame = true;
            self.toast = Some(ToastNotice::new(
                "유효한 CMC Pro API Key를 먼저 입력해 주세요.",
                ToastKind::Error,
            ));
            return;
        }
        self.flush_settings_now(true);
        self.request_epoch = self.request_epoch.wrapping_add(1);
        self.poll_interval_secs =
            credit_budget::clamp_user_interval(self.poll_interval_secs as f64) as f32;
        self.budget_exhausted_notified = false;
        self.in_flight_ticks = false;
        self.in_flight_rwa = false;
        self.fetch_key_info(true);
        self.trigger_tick_poll();
        self.trigger_rwa_refresh(false);
        self.toast = Some(ToastNotice::new(
            "CMC API 키를 OS 암호화 금고에 저장하고 실시간 스트림을 연결했습니다.",
            ToastKind::Info,
        ));
    }

    fn ingest_ticks(&mut self, ticks: Vec<MarketTick>, evaluate_alerts: bool) {
        let mut any_ingested = false;
        let mut new_anomalies: Vec<AnomalyEvent> = Vec::new();
        let mut pending_alerts: Vec<(String, AlertPayload)> = Vec::new();
        let mut pending_custom: Vec<(String, AlertPayload, [bool; 3])> = Vec::new();
        let next_tick_no = self.tick_counter + 1;
        let now_epoch = Utc::now().timestamp();

        for tick in ticks {
            let tracker_idx = if let Some(pos) = self
                .trackers
                .iter()
                .position(|t| t.symbol == tick.symbol && t.source == tick.source)
            {
                pos
            } else {
                self.trackers.push(AssetAnomalyTracker::new(
                    tick.symbol.clone(),
                    tick.name.clone(),
                    tick.source.clone(),
                    self.rolling_window,
                ));
                self.trackers.len() - 1
            };
            self.trackers[tracker_idx].mark_seen(now_epoch);

            if self.trackers[tracker_idx].check_and_mark_upstream(
                tick.upstream_updated_at.as_deref(),
                tick.price_usd,
                tick.volume_24h_usd,
            ) {
                continue;
            }

            any_ingested = true;
            self.trackers[tracker_idx].latest_change_24h = tick.percent_change_24h;
            self.trackers[tracker_idx].latest_change_1h = tick.percent_change_1h;
            let prior_mean_vol = self.trackers[tracker_idx].volume_welford.mean();
            // Sample instant = upstream `last_updated` (CMC refresh time), so interval
            // normalization and gap detection follow the data, not our polling jitter.
            let point = self.trackers[tracker_idx].ingest_sample(
                next_tick_no,
                tick.timestamp_utc.clone(),
                tick.upstream_updated_at.as_deref(),
                tick.price_usd,
                tick.volume_24h_usd,
                self.z_threshold,
            );

            if point.max_abs_z >= self.z_threshold {
                let vol_ratio = if prior_mean_vol > 1.0 {
                    tick.volume_24h_usd / prior_mean_vol
                } else {
                    1.0
                };
                let vol_breach = point.welford_vol_z.abs() >= self.z_threshold
                    || point.rolling_vol_z.abs() >= self.z_threshold;
                let price_breach = point.welford_price_z.abs() >= self.z_threshold
                    || point.rolling_price_z.abs() >= self.z_threshold;

                let reason = match (vol_breach, price_breach) {
                    (true, true) => "거래량·수익률 동시 급변 (Volume & Return Z 초과)",
                    (true, false) => "거래량 비정상 급변 (Log-Volume Z 초과)",
                    (false, true) => "수익률 변동성 이상치 (Log-Return Z 초과)",
                    (false, false) => "통계적 이상치 임계 돌파",
                };

                let event = AnomalyEvent {
                    id: self.next_anomaly_id,
                    timestamp_utc: tick.timestamp_utc,
                    symbol: tick.symbol,
                    name: tick.name,
                    source: tick.source,
                    price_usd: tick.price_usd,
                    volume_24h_usd: tick.volume_24h_usd,
                    welford_vol_z: point.welford_vol_z,
                    rolling_vol_z: point.rolling_vol_z,
                    welford_price_z: point.welford_price_z,
                    rolling_price_z: point.rolling_price_z,
                    max_abs_z: point.max_abs_z,
                    volume_vs_mean_ratio: vol_ratio,
                    trigger_reason: reason.into(),
                };
                self.next_anomaly_id += 1;
                new_anomalies.push(event.clone());
                self.anomalies.push_back(event);
                if self.anomalies.len() > MAX_RING_LOG_ITEMS {
                    self.anomalies.pop_front();
                }
            }

            if evaluate_alerts {
                let tr_ref = &self.trackers[tracker_idx];
                if let Some(alert_payload) = self.anomaly_alert_rule.evaluate(tr_ref) {
                    let cd_key = format!("anom:{}:{}", tr_ref.symbol, tr_ref.source);
                    if self
                        .alert_cooldowns
                        .try_acquire(&cd_key, self.anomaly_alert_rule.cooldown_secs)
                    {
                        pending_alerts.push((cd_key, alert_payload));
                    }
                }

                // User-defined condition rules
                let tr_ref = &self.trackers[tracker_idx];
                for rule in &self.custom_alert_rules {
                    if !rule.enabled || !matches_symbol_filter(&rule.symbol_filter, &tr_ref.symbol) {
                        continue;
                    }
                    let matched = rule.matched_value(tr_ref);
                    let key = rule.state_key(tr_ref);
                    if self
                        .custom_rule_state
                        .should_fire(&key, rule, matched.is_some())
                    {
                        if let Some(value) = matched {
                            if self.alert_cooldowns.try_acquire(&key, rule.cooldown_secs) {
                                pending_custom.push((
                                    key,
                                    rule.build_payload(tr_ref, value),
                                    [rule.use_telegram, rule.use_discord, rule.use_whatsapp],
                                ));
                            } else {
                                // Swallowed by the cooldown: re-arm so it fires once it expires.
                                self.custom_rule_state.rearm(&key);
                            }
                        }
                    }
                }
            }
        }

        let pruned = self.prune_trackers(now_epoch);

        if any_ingested {
            self.tick_counter = next_tick_no;
        }
        if any_ingested || pruned > 0 {
            self.db_worker
                .send(DbWriteCommand::SaveTrackers(self.trackers.clone()));
        }

        let use_tg = self.anomaly_alert_rule.use_telegram;
        let use_dc = self.anomaly_alert_rule.use_discord;
        let use_wa = self.anomaly_alert_rule.use_whatsapp;
        for (cd_key, payload) in pending_alerts {
            self.dispatch_alert(payload, use_tg, use_dc, use_wa, false, Some(cd_key));
        }
        for (cd_key, payload, [tg, dc, wa]) in pending_custom {
            self.dispatch_alert(payload, tg, dc, wa, false, Some(cd_key));
        }

        if !new_anomalies.is_empty() {
            self.db_worker
                .send(DbWriteCommand::AppendAnomalies(new_anomalies));
            self.sync_mcp_anomalies();
        }
    }

    /// Drops trackers not seen for `TRACKER_STALE_SECS` and caps the total, keeping the
    /// current selection when it survives. Returns how many were removed.
    fn prune_trackers(&mut self, now_epoch: i64) -> usize {
        let selected_key = self
            .trackers
            .get(self.selected_tracker_idx)
            .map(|t| (t.symbol.clone(), t.source.clone()));
        let removed =
            prune_stale_trackers(&mut self.trackers, now_epoch, TRACKER_STALE_SECS, MAX_TRACKERS);
        if removed > 0 {
            self.selected_tracker_idx = selected_key
                .and_then(|(sym, src)| {
                    self.trackers
                        .iter()
                        .position(|t| t.symbol == sym && t.source == src)
                })
                .unwrap_or(0);
        }
        removed
    }

    fn update_liquidity_reports(
        &mut self,
        snapshots: Vec<AssetMarketsSnapshot>,
        evaluate_alerts: bool,
    ) {
        self.liquidity_reports = snapshots
            .into_iter()
            .map(|s| analyze_asset_liquidity(s.symbol, s.name, s.category, &s.quotes))
            .collect();

        self.db_worker
            .send(DbWriteCommand::SaveLiquidity(self.liquidity_reports.clone()));

        if evaluate_alerts && self.liquidity_alert_rule.enabled {
            let mut pending: Vec<(String, AlertPayload)> = Vec::new();
            for rep in &self.liquidity_reports {
                if let Some(payload) = self.liquidity_alert_rule.evaluate(rep) {
                    let cd_key = format!("liq:{}", rep.symbol);
                    if self
                        .alert_cooldowns
                        .try_acquire(&cd_key, self.liquidity_alert_rule.cooldown_secs)
                    {
                        pending.push((cd_key, payload));
                    }
                }
            }
            let use_tg = self.liquidity_alert_rule.use_telegram;
            let use_dc = self.liquidity_alert_rule.use_discord;
            let use_wa = self.liquidity_alert_rule.use_whatsapp;
            for (cd_key, payload) in pending {
                self.dispatch_alert(payload, use_tg, use_dc, use_wa, false, Some(cd_key));
            }
        }

        let mut guard = self
            .mcp_shared
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.liquidity_reports = self.liquidity_reports.clone();
    }

    fn sync_mcp_anomalies(&mut self) {
        let vec_anoms: Vec<AnomalyEvent> = self.anomalies.iter().cloned().collect();
        let payload = build_mcp_anomaly_payload(&vec_anoms, self.z_threshold);
        self.cached_mcp_json =
            serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());

        let mut guard = self
            .mcp_shared
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.z_threshold = self.z_threshold;
        guard.anomalies = vec_anoms;
    }

    fn trigger_tick_poll(&mut self) {
        self.last_poll = Instant::now();
        if !self.has_api_key() || self.in_flight_ticks {
            return;
        }
        self.in_flight_ticks = true;
        self.status_message = "CMC 실시간 수신 중...".into();
        let epoch = self.request_epoch;
        let client = CmcApiClient::with_client(self.http_client.clone(), self.api_key.clone());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let result = client.fetch_latest_ticks_with_diagnostics(14).await;
            let _ = tx.send(AsyncResult::LiveTicks { epoch, result });
        });
    }

    fn trigger_rwa_refresh(&mut self, show_toast: bool) {
        self.last_liquidity_auto_poll = Instant::now();
        if !self.has_api_key() {
            if show_toast {
                self.active_tab = ActiveTab::McpSettings;
                self.focus_api_key_next_frame = true;
                self.toast = Some(ToastNotice::new(
                    "CMC API Key를 먼저 등록해 주세요.",
                    ToastKind::Info,
                ));
            }
            return;
        }
        if self.in_flight_rwa {
            return;
        }
        self.in_flight_rwa = true;
        let epoch = self.request_epoch;
        let client = CmcApiClient::with_client(self.http_client.clone(), self.api_key.clone());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let result = client.fetch_live_liquidity_with_diagnostics().await;
            let _ = tx.send(AsyncResult::LiveRwaSnapshots { epoch, result });
        });
    }

    fn process_async_results(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                AsyncResult::KeyInfo { epoch, result } => {
                    if epoch != self.request_epoch {
                        continue;
                    }
                    match result {
                        Ok((info, ms)) => {
                            self.key_info = Some(info);
                            self.last_latency_ms = Some(ms);
                        }
                        Err(err) => {
                            self.status_message = format!("! {err}");
                            self.toast = Some(ToastNotice::new(err, ToastKind::Error));
                        }
                    }
                }
                AsyncResult::LiveTicks { epoch, result } => {
                    if epoch != self.request_epoch {
                        continue;
                    }
                    self.in_flight_ticks = false;
                    match result {
                        Ok((ticks, diag)) => {
                            self.last_latency_ms = Some(diag.elapsed_ms);
                            self.partial_feed_notice = if diag.partial_warnings.is_empty() {
                                None
                            } else {
                                Some(diag.partial_warnings.join("\n"))
                            };
                            self.tick_cost_estimate = credit_budget::update_cost_estimate(
                                self.tick_cost_estimate,
                                diag.credits_used,
                            );
                            if let Some(info) = &mut self.key_info {
                                info.credits_used_month =
                                    info.credits_used_month.saturating_add(diag.credits_used);
                                info.credits_left_month =
                                    info.credits_left_month.saturating_sub(diag.credits_used);
                            }
                            let count = ticks.len();
                            self.ingest_ticks(ticks, true);
                            self.status_message = format!(
                                "CMC Live {count}종목 · #{} ({}ms)",
                                self.tick_counter, diag.elapsed_ms
                            );
                            self.fetch_key_info(false);
                        }
                        Err(err) => {
                            self.status_message = format!("! {err}");
                            self.toast = Some(ToastNotice::new(err, ToastKind::Error));
                        }
                    }
                }
                AsyncResult::LiveRwaSnapshots { epoch, result } => {
                    if epoch != self.request_epoch {
                        continue;
                    }
                    self.in_flight_rwa = false;
                    match result {
                        Ok((snaps, diag)) => {
                            self.last_latency_ms = Some(diag.elapsed_ms);
                            if !diag.partial_warnings.is_empty() {
                                self.partial_feed_notice = Some(diag.partial_warnings.join("\n"));
                            }
                            self.liquidity_cost_estimate = credit_budget::update_cost_estimate(
                                self.liquidity_cost_estimate,
                                diag.credits_used,
                            );
                            if let Some(info) = &mut self.key_info {
                                info.credits_used_month =
                                    info.credits_used_month.saturating_add(diag.credits_used);
                                info.credits_left_month =
                                    info.credits_left_month.saturating_sub(diag.credits_used);
                            }
                            let count = snaps.len();
                            let pools: usize = snaps.iter().map(|s| s.quotes.len()).sum();
                            self.update_liquidity_reports(snaps, true);
                            self.status_message = format!(
                                "유동성 {count}개 자산 · {pools}개 거래소·풀 ({}ms · {} cr)",
                                diag.elapsed_ms, diag.credits_used
                            );
                            self.fetch_key_info(false);
                        }
                        Err(err) => {
                            self.toast = Some(ToastNotice::new(err, ToastKind::Error));
                        }
                    }
                }
                AsyncResult::AlertDelivered {
                    cooldown_key,
                    records,
                } => {
                    let ok_cnt = records.iter().filter(|r| r.success).count();
                    let total = records.len();
                    if ok_cnt == 0 {
                        if let Some(ck) = cooldown_key {
                            self.alert_cooldowns.release(&ck);
                            if ck.starts_with("custom:") {
                                self.custom_rule_state.rearm(&ck);
                            }
                        }
                    }
                    if records.is_empty() {
                        continue;
                    }
                    let ch_names: Vec<&str> = records.iter().map(|r| r.channel.label()).collect();
                    if ok_cnt == total {
                        self.toast = Some(ToastNotice::new(
                            format!("알림 발송 완료 ({}): {ok_cnt}건 성공", ch_names.join("·")),
                            ToastKind::Success,
                        ));
                    } else {
                        let first_err = records
                            .iter()
                            .find(|r| !r.success)
                            .map(|r| format!("{}: {}", r.channel.label(), r.detail))
                            .unwrap_or_default();
                        self.toast = Some(ToastNotice::new(
                            format!("알림 일부 실패 ({ok_cnt}/{total} 성공) — {first_err}"),
                            ToastKind::Error,
                        ));
                    }
                    self.db_worker
                        .send(DbWriteCommand::AppendDeliveryLogs(records.clone()));
                    for r in records {
                        self.delivery_logs.push_back(r);
                        if self.delivery_logs.len() > MAX_RING_LOG_ITEMS {
                            self.delivery_logs.pop_front();
                        }
                    }
                }
            }
        }
    }

    fn step_watchlist_selection(&mut self, forward: bool) {
        let visible = compute_visible_watchlist_indices(
            &self.trackers,
            self.z_threshold,
            self.filter_mode,
            self.watchlist_sort,
            &self.search_query,
        );
        if visible.is_empty() {
            return;
        }
        let next_pos = match visible.iter().position(|&idx| idx == self.selected_tracker_idx) {
            Some(pos) => {
                if forward {
                    (pos + 1) % visible.len()
                } else {
                    pos.checked_sub(1).unwrap_or(visible.len() - 1)
                }
            }
            None => 0,
        };
        self.selected_tracker_idx = visible[next_pos];
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut settings_changed = false;
        ctx.input(|i| {
            if i.key_pressed(Key::Num1) {
                self.active_tab = ActiveTab::AnomalyDetection;
                settings_changed = true;
            }
            if i.key_pressed(Key::Num2) {
                self.active_tab = ActiveTab::LiquidityBoxPlot;
                settings_changed = true;
            }
            if i.key_pressed(Key::Num3) {
                self.active_tab = ActiveTab::McpSettings;
                settings_changed = true;
            }
            if i.key_pressed(Key::Space) {
                self.polling_enabled = !self.polling_enabled;
            }
            if i.key_pressed(Key::R) {
                match self.active_tab {
                    ActiveTab::LiquidityBoxPlot => self.trigger_rwa_refresh(true),
                    _ => self.trigger_tick_poll(),
                }
            }
            if i.key_pressed(Key::ArrowDown) {
                match self.active_tab {
                    ActiveTab::AnomalyDetection => self.step_watchlist_selection(true),
                    ActiveTab::LiquidityBoxPlot if !self.liquidity_reports.is_empty() => {
                        self.selected_liquidity_idx =
                            (self.selected_liquidity_idx + 1) % self.liquidity_reports.len();
                    }
                    _ => {}
                }
            }
            if i.key_pressed(Key::ArrowUp) {
                match self.active_tab {
                    ActiveTab::AnomalyDetection => self.step_watchlist_selection(false),
                    ActiveTab::LiquidityBoxPlot if !self.liquidity_reports.is_empty() => {
                        self.selected_liquidity_idx = self
                            .selected_liquidity_idx
                            .checked_sub(1)
                            .unwrap_or(self.liquidity_reports.len() - 1);
                    }
                    _ => {}
                }
            }
        });
        if settings_changed {
            self.mark_settings_dirty(false);
        }
    }

    /// Poll intervals after applying the monthly credit budget.
    fn budget_plan(&self) -> BudgetPlan {
        let liq = self
            .liquidity_alert_rule
            .enabled
            .then_some(self.liquidity_interval_secs as f64);
        match &self.key_info {
            Some(info) if info.credit_limit_monthly > 0 => credit_budget::plan_intervals(BudgetInput {
                credits_left: info.credits_left_month,
                credit_limit_monthly: info.credit_limit_monthly,
                secs_until_reset: credit_budget::secs_until_reset(
                    info.credit_reset_utc.as_deref(),
                    Utc::now(),
                ),
                tick_cost: self.tick_cost_estimate,
                tick_interval_secs: self.poll_interval_secs as f64,
                liquidity_cost: self.liquidity_cost_estimate,
                liquidity_interval_secs: liq,
            }),
            _ => BudgetPlan::unbudgeted(self.poll_interval_secs as f64, liq),
        }
    }

    fn schedule_smart_repaint(&self, ctx: &egui::Context, plan: &BudgetPlan) {
        if self.in_flight_ticks || self.in_flight_rwa {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let mut next_wake = Duration::from_secs(1);
        if self.polling_enabled && self.has_api_key() && !plan.exhausted {
            let interval = Duration::from_secs_f64(plan.tick_interval_secs);
            let remaining = interval.saturating_sub(self.last_poll.elapsed());
            next_wake = next_wake.min(remaining.max(Duration::from_millis(100)));
        }
        if self.toast.is_some() {
            next_wake = next_wake.min(Duration::from_millis(120));
        }
        if self.settings_dirty_since.is_some() {
            next_wake = next_wake.min(Duration::from_millis(250));
        }
        ctx.request_repaint_after(next_wake);
    }

    fn render_left_sidebar(&mut self, ctx: &egui::Context) -> bool {
        let mut settings_dirty = false;
        let sidebar_interval = self.budget_plan().tick_interval_secs;

        let active_anomalies = self
            .trackers
            .iter()
            .filter(|t| t.latest_max_abs_z >= self.z_threshold)
            .count();
        let high_risk_assets = self
            .liquidity_reports
            .iter()
            .filter(|r| matches!(r.risk_level, RiskLevel::High | RiskLevel::Critical))
            .count();
        let has_key = self.has_api_key();

        egui::SidePanel::left("main_navigation_rail")
            .resizable(false)
            .exact_width(240.0_f32)
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(14, 16)),
            )
            .show(ctx, |ui| {
                let crest_status = if self.in_flight_ticks || self.in_flight_rwa {
                    ACCENT_GOLD
                } else if has_key {
                    ACCENT_EMERALD
                } else {
                    ACCENT_AMBER
                };
                ui.horizontal(|ui| {
                    paint_brand_crest(ui, crest_status);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("CMC Private")
                                .strong()
                                .size(14.8_f32)
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new("Quant Terminal")
                                .strong()
                                .size(12.2_f32)
                                .color(TEXT_GOLD_STRONG),
                        );
                    });
                });
                ui.add_space(7.0_f32);
                accent_bar(ui, ACCENT_GOLD_METALLIC);
                ui.add_space(8.0_f32);

                ui.label(
                    RichText::new("워크스페이스")
                        .size(10.5_f32)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(4.0_f32);

                let anom_badge = (active_anomalies > 0).then(|| format!("{active_anomalies}건"));
                if nav_item(
                    ui,
                    self.active_tab == ActiveTab::AnomalyDetection,
                    "01",
                    "실시간 이상치 탐지",
                    "다중 종목 비교 & 4채널 Z",
                    anom_badge.as_deref(),
                    ACCENT_CRIMSON,
                ) {
                    self.active_tab = ActiveTab::AnomalyDetection;
                    settings_dirty = true;
                }

                ui.add_space(5.0_f32);
                let risk_badge =
                    (high_risk_assets > 0).then(|| format!("주의 {high_risk_assets}"));
                if nav_item(
                    ui,
                    self.active_tab == ActiveTab::LiquidityBoxPlot,
                    "02",
                    "유동성 · Box Plot",
                    "거래소 비교 · HHI · 괴리율",
                    risk_badge.as_deref(),
                    ACCENT_AMBER,
                ) {
                    self.active_tab = ActiveTab::LiquidityBoxPlot;
                    settings_dirty = true;
                }

                ui.add_space(5.0_f32);
                let ready_ch = self.alert_channels.ready_count();
                let hub_badge = if ready_ch > 0 {
                    Some(format!("{ready_ch}채널"))
                } else if !self.anomalies.is_empty() {
                    Some(format!("{}", self.anomalies.len()))
                } else {
                    None
                };
                if nav_item(
                    ui,
                    self.active_tab == ActiveTab::McpSettings,
                    "03",
                    "알림 · MCP 센터",
                    "TG · DC · WA & API 설정",
                    hub_badge.as_deref(),
                    if ready_ch > 0 {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_GOLD
                    },
                ) {
                    self.active_tab = ActiveTab::McpSettings;
                    settings_dirty = true;
                }

                ui.add_space(12.0_f32);

                card_frame().show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        live_dot(
                            ui,
                            if has_key && self.polling_enabled {
                                ACCENT_EMERALD
                            } else {
                                ACCENT_AMBER
                            },
                        );
                        ui.label(
                            RichText::new(if has_key {
                                "실시간 CMC LIVE 전용"
                            } else {
                                "CMC API Key 필요"
                            })
                            .size(11.5_f32)
                            .strong()
                            .color(if has_key {
                                TEXT_GOLD_STRONG
                            } else {
                                ACCENT_AMBER
                            }),
                        );
                    });
                    ui.add_space(5.0_f32);

                    if !has_key {
                        if gold_action_button(ui, "API Key 입력하러 가기", true) {
                            self.active_tab = ActiveTab::McpSettings;
                            self.focus_api_key_next_frame = true;
                            settings_dirty = true;
                        }
                    } else {
                        let btn_label = if self.polling_enabled {
                            "스트림 일시정지 (Space)"
                        } else {
                            "스트림 재개 (Space)"
                        };
                        if ui
                            .add_sized([ui.available_width(), 28.0_f32], egui::Button::new(btn_label))
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.polling_enabled = !self.polling_enabled;
                        }
                        ui.add_space(4.0_f32);

                        let refresh_label = match self.active_tab {
                            ActiveTab::LiquidityBoxPlot => "유동성 지금 갱신 (R)",
                            _ => "이상치 지금 갱신 (R)",
                        };
                        if ui
                            .add_sized(
                                [ui.available_width(), 28.0_f32],
                                egui::Button::new(refresh_label),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            match self.active_tab {
                                ActiveTab::LiquidityBoxPlot => self.trigger_rwa_refresh(true),
                                _ => self.trigger_tick_poll(),
                            }
                        }
                    }
                    ui.add_space(5.0_f32);
                    ui.label(
                        RichText::new(format!(
                            "주기 {:.0}초 · {}",
                            sidebar_interval, self.status_message
                        ))
                        .size(10.5_f32)
                        .color(TEXT_SECONDARY),
                    );
                });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        RichText::new("단축키: 1/2/3 · Space · R · ↑↓")
                            .monospace()
                            .size(10.0_f32)
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(6.0_f32);

                    if let Some(info) = &self.key_info {
                        card_frame().show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            let rem_frac = if info.credit_limit_monthly > 0 {
                                (info.credits_left_month as f32 / info.credit_limit_monthly as f32)
                                    .clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            ui.label(
                                RichText::new(format!(
                                    "월간 크레딧 {}/{}",
                                    info.credits_left_month, info.credit_limit_monthly
                                ))
                                .size(10.5_f32)
                                .strong()
                                .color(TEXT_SECONDARY),
                            );
                            ui.add(
                                ProgressBar::new(rem_frac)
                                    .fill(ACCENT_GOLD_METALLIC)
                                    .desired_height(6.0_f32),
                            );
                        });
                    }
                });
            });

        settings_dirty
    }

    fn render_top_header_bar(&mut self, ctx: &egui::Context) -> bool {
        let mut open_hub = false;
        let has_key = self.has_api_key();

        egui::TopBottomPanel::top("workspace_telemetry_ribbon")
            .exact_height(44.0_f32)
            .frame(
                Frame::NONE
                    .fill(BG_HEADER_BAR)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(18, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    status_pill(ui, self.active_tab.step_code(), ACCENT_GOLD);
                    ui.label(
                        RichText::new(self.active_tab.title())
                            .strong()
                            .size(14.5_f32)
                            .color(TEXT_PRIMARY),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("UTC {}", Utc::now().format("%H:%M:%S")))
                                .monospace()
                                .size(11.5_f32)
                                .strong()
                                .color(TEXT_SECONDARY),
                        );
                        ui.separator();

                        let (mcp_txt, mcp_col) = match &self.mcp_bind_state_cache {
                            BridgeBindState::Listening => {
                                (format!("MCP :{MCP_PORT}"), ACCENT_EMERALD)
                            }
                            BridgeBindState::Starting => ("MCP 준비".into(), ACCENT_GOLD),
                            BridgeBindState::Failed(_) => ("MCP 포트충돌".into(), ACCENT_AMBER),
                        };
                        status_pill(ui, &mcp_txt, mcp_col);

                        if let Some(ms) = self.last_latency_ms {
                            status_pill(ui, &format!("{ms}ms"), ACCENT_VIOLET);
                        }

                        if let Some(warn_text) = &self.partial_feed_notice {
                            let pill_resp = Frame::NONE
                                .fill(egui::Color32::from_rgba_unmultiplied(186, 96, 10, 22))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    egui::Color32::from_rgba_unmultiplied(186, 96, 10, 120),
                                ))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("일부 피드 제한")
                                            .size(10.5_f32)
                                            .strong()
                                            .color(ACCENT_AMBER),
                                    );
                                })
                                .response;
                            pill_resp.on_hover_text(format!(
                                "일부 보조 DEX/거래소 피드 응답 제한 (핵심 CMC 피드 정상):\n{warn_text}"
                            ));
                        }

                        let ch_resp = Frame::NONE
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    for (code, ready, col) in [
                                        (
                                            ChannelKind::Telegram.short_code(),
                                            self.alert_channels.telegram.is_ready(),
                                            ACCENT_TELEGRAM,
                                        ),
                                        (
                                            ChannelKind::Discord.short_code(),
                                            self.alert_channels.discord.is_ready(),
                                            ACCENT_DISCORD,
                                        ),
                                        (
                                            ChannelKind::WhatsApp.short_code(),
                                            self.alert_channels.whatsapp.is_ready(),
                                            ACCENT_WHATSAPP,
                                        ),
                                    ] {
                                        live_dot(ui, if ready { col } else { TEXT_MUTED });
                                        ui.label(
                                            RichText::new(code)
                                                .monospace()
                                                .size(10.5_f32)
                                                .strong()
                                                .color(if ready { col } else { TEXT_MUTED }),
                                        );
                                    }
                                });
                            })
                            .response;
                        if ch_resp
                            .interact(Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("메신저 알림 연동 설정 열기 (Telegram · Discord · WhatsApp)")
                            .clicked()
                        {
                            open_hub = true;
                        }

                        status_pill(
                            ui,
                            if has_key {
                                "CMC 실시간"
                            } else {
                                "API Key 필요"
                            },
                            if has_key {
                                ACCENT_EMERALD
                            } else {
                                ACCENT_AMBER
                            },
                        );
                    });
                });
            });

        if open_hub && self.active_tab != ActiveTab::McpSettings {
            self.active_tab = ActiveTab::McpSettings;
            true
        } else {
            false
        }
    }
}

impl eframe::App for CmcQuantApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG_CANVAS.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.settings_dirty_since.is_some() || self.secrets_dirty {
            let sync = self.secrets_dirty;
            self.flush_settings_now(sync);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_async_results();
        self.refresh_mcp_bind_state_cache();
        if self.toast.as_ref().is_some_and(ToastNotice::is_expired) {
            self.toast = None;
        }
        self.handle_keyboard_shortcuts(ctx);

        let plan = self.budget_plan();
        if plan.exhausted {
            if !self.budget_exhausted_notified && self.has_api_key() {
                self.budget_exhausted_notified = true;
                self.status_message = format!(
                    "! 크레딧 예비분({}) 도달 — 자동 폴링 중지",
                    plan.reserve_credits
                );
                self.toast = Some(ToastNotice::new(
                    "CMC 월간 크레딧이 예비분 이하라 자동 폴링을 멈췄습니다. 수동 갱신(R)은 가능합니다.",
                    ToastKind::Error,
                ));
            }
        } else {
            self.budget_exhausted_notified = false;
            if self.polling_enabled
                && self.has_api_key()
                && self.last_poll.elapsed() >= Duration::from_secs_f64(plan.tick_interval_secs)
            {
                self.trigger_tick_poll();
            }

            if let Some(liq_secs) = plan.liquidity_interval_secs {
                if self.polling_enabled
                    && self.has_api_key()
                    && self.last_liquidity_auto_poll.elapsed() >= Duration::from_secs_f64(liq_secs)
                {
                    self.trigger_rwa_refresh(false);
                }
            }
        }

        self.schedule_smart_repaint(ctx, &plan);

        let mut settings_dirty = self.render_left_sidebar(ctx);
        let mut secrets_dirty = false;
        if self.render_top_header_bar(ctx) {
            settings_dirty = true;
        }

        let has_key = self.has_api_key();

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG_CANVAS)
                    .inner_margin(Margin::symmetric(16, 13)),
            )
            .show(ctx, |ui| match self.active_tab {
                ActiveTab::AnomalyDetection => {
                    let prev_thresh = self.z_threshold;
                    let actions = render_anomaly_tab(
                        ui,
                        AnomalyViewContext {
                            has_api_key: has_key,
                            in_flight_ticks: self.in_flight_ticks,
                            trackers: &self.trackers,
                            selected_idx: &mut self.selected_tracker_idx,
                            z_threshold: &mut self.z_threshold,
                            rolling_window: &mut self.rolling_window,
                            filter_mode: &mut self.filter_mode,
                            chart_view: &mut self.chart_view,
                            multi_z_metric: &mut self.multi_z_metric,
                            compared_keys: &mut self.compared_anomaly_keys,
                            pin_selected_in_compare: &mut self.pin_selected_in_compare,
                            sort_state: &mut self.watchlist_sort,
                            search_query: &mut self.search_query,
                            total_anomalies: self.anomalies.len(),
                            cached_mcp_json: &self.cached_mcp_json,
                            alert_rule: &mut self.anomaly_alert_rule,
                            channels: &self.alert_channels,
                            show_alert_drawer: &mut self.show_anomaly_alert_drawer,
                        },
                    );

                    if let Some(t) = actions.new_toast {
                        self.toast = Some(t);
                    }
                    if actions.alert_rule_changed || actions.comparison_changed {
                        settings_dirty = true;
                    }
                    if actions.refresh_live_now {
                        self.trigger_tick_poll();
                    }
                    if actions.send_test_alert_for_selected {
                        self.send_manual_anomaly_briefing_for_selected();
                    }
                    if actions.open_mcp_center {
                        self.active_tab = ActiveTab::McpSettings;
                        if actions.focus_api_key {
                            self.focus_api_key_next_frame = true;
                        }
                        settings_dirty = true;
                    }
                    if (prev_thresh - self.z_threshold).abs() > 1e-6 {
                        self.sync_mcp_anomalies();
                        settings_dirty = true;
                    }
                    if let Some(new_win) = actions.rolling_window_changed {
                        for t in &mut self.trackers {
                            t.set_rolling_window(new_win);
                        }
                        self.db_worker
                            .send(DbWriteCommand::SaveTrackers(self.trackers.clone()));
                        settings_dirty = true;
                    }
                    if actions.reset_stats {
                        self.request_epoch = self.request_epoch.wrapping_add(1);
                        for t in &mut self.trackers {
                            t.reset();
                        }
                        self.tick_counter = 0;
                        self.anomalies.clear();
                        self.alert_cooldowns.clear();
                        self.custom_rule_state.clear();
                        self.db_worker.send(DbWriteCommand::ClearLiveStats);
                        self.sync_mcp_anomalies();
                        self.toast = Some(ToastNotice::new(
                            "누적 및 이동 윈도우 통계를 초기화했습니다.",
                            ToastKind::Info,
                        ));
                    }
                }
                ActiveTab::LiquidityBoxPlot => {
                    let prev_bp = self.boxplot_mode;
                    // Short windows scroll instead of squeezing charts/table below their minimums.
                    let actions = egui::ScrollArea::vertical()
                        .id_salt("liquidity_tab_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| render_liquidity_tab(
                        ui,
                        LiquidityViewContext {
                            has_api_key: has_key,
                            in_flight_rwa: self.in_flight_rwa,
                            reports: &self.liquidity_reports,
                            selected_idx: &mut self.selected_liquidity_idx,
                            boxplot_mode: &mut self.boxplot_mode,
                            compared_assets: &mut self.compared_liquidity_assets,
                            full_width_chart: &mut self.full_width_liquidity_chart,
                            sort_state: &mut self.liquidity_sort,
                            alert_rule: &mut self.liquidity_alert_rule,
                            channels: &self.alert_channels,
                            show_alert_drawer: &mut self.show_liquidity_alert_drawer,
                        },
                    ))
                    .inner;
                    if prev_bp != self.boxplot_mode
                        || actions.alert_rule_changed
                        || actions.view_prefs_changed
                    {
                        settings_dirty = true;
                    }
                    if actions.send_test_alert_for_selected {
                        self.send_manual_liquidity_briefing_for_selected();
                    }
                    if actions.open_mcp_center {
                        self.active_tab = ActiveTab::McpSettings;
                        if actions.focus_api_key {
                            self.focus_api_key_next_frame = true;
                        }
                        settings_dirty = true;
                    }
                    if actions.refresh_rwa_data {
                        self.trigger_rwa_refresh(true);
                    }
                    if actions.export_liquidity_json {
                        if let Ok(json) = serde_json::to_string_pretty(&self.liquidity_reports) {
                            match save_json_with_resolved_path("rwa_liquidity_report.json", &json) {
                                Ok(full_path) => {
                                    self.toast = Some(ToastNotice::new(
                                        format!("유동성 리포트 저장 완료: {full_path}"),
                                        ToastKind::Success,
                                    ));
                                }
                                Err(e) => {
                                    self.toast = Some(ToastNotice::new(
                                        format!("저장 실패: {e}"),
                                        ToastKind::Error,
                                    ));
                                }
                            }
                        }
                    }
                }
                ActiveTab::McpSettings => {
                    let focus_key = std::mem::take(&mut self.focus_api_key_next_frame);
                    let budget = self.budget_plan();
                    let default_symbol = self
                        .trackers
                        .get(self.selected_tracker_idx)
                        .map(|t| t.symbol.split(['/', ' ']).next().unwrap_or("BTC").to_string())
                        .unwrap_or_else(|| "BTC".to_string());
                    let actions = egui::ScrollArea::vertical()
                        .id_salt("mcp_tab_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| render_mcp_settings_tab(
                        ui,
                        HubViewContext {
                            has_api_key: has_key,
                            api_key: &mut self.api_key,
                            focus_api_key: focus_key,
                            key_info: self.key_info.as_ref(),
                            last_latency_ms: self.last_latency_ms,
                            poll_interval_secs: &mut self.poll_interval_secs,
                            liquidity_interval_secs: &mut self.liquidity_interval_secs,
                            liquidity_auto_refresh: self.liquidity_alert_rule.enabled,
                            budget,
                            custom_rules: &mut self.custom_alert_rules,
                            trackers: &self.trackers,
                            default_symbol: &default_symbol,
                            z_threshold: self.z_threshold,
                            anomalies: &self.anomalies,
                            cached_mcp_json: &self.cached_mcp_json,
                            mcp_port: MCP_PORT,
                            mcp_bind_state: &self.mcp_bind_state_cache,
                            channels: &mut self.alert_channels,
                            delivery_logs: &self.delivery_logs,
                            sqlite_db_label: &self.sqlite_db_label,
                        },
                    ))
                    .inner;
                    if let Some(t) = actions.new_toast {
                        self.toast = Some(t);
                    }
                    if actions.poll_interval_changed || actions.custom_rules_changed {
                        settings_dirty = true;
                    }
                    for id in &actions.touched_custom_rule_ids {
                        self.custom_rule_state.forget_rule(*id);
                    }
                    if actions.channels_changed {
                        settings_dirty = true;
                        secrets_dirty = true;
                    }
                    if let Some(ch) = actions.test_single_channel {
                        self.send_single_channel_test(ch);
                    }
                    if actions.reconnect_api {
                        self.reconnect_live_api();
                    }
                    if let Some((sym, src)) = actions.jump_to_symbol {
                        if let Some(idx) = self
                            .trackers
                            .iter()
                            .position(|t| t.symbol == sym && t.source == src)
                            .or_else(|| self.trackers.iter().position(|t| t.symbol == sym))
                        {
                            self.selected_tracker_idx = idx;
                            self.filter_mode = WatchlistFilter::All;
                            self.search_query.clear();
                            self.active_tab = ActiveTab::AnomalyDetection;
                            settings_dirty = true;
                        }
                    }
                    if actions.reset_stats {
                        self.request_epoch = self.request_epoch.wrapping_add(1);
                        for t in &mut self.trackers {
                            t.reset();
                        }
                        self.tick_counter = 0;
                        self.anomalies.clear();
                        self.alert_cooldowns.clear();
                        self.custom_rule_state.clear();
                        self.db_worker.send(DbWriteCommand::ClearLiveStats);
                        self.sync_mcp_anomalies();
                        self.toast = Some(ToastNotice::new(
                            "전체 스트리밍 통계를 초기화했습니다.",
                            ToastKind::Info,
                        ));
                    }
                    if actions.clear_anomalies {
                        self.anomalies.clear();
                        self.db_worker.send(DbWriteCommand::ClearLiveAnomalies);
                        self.sync_mcp_anomalies();
                        self.toast = Some(ToastNotice::new(
                            "이상치 타임라인을 비웠습니다.",
                            ToastKind::Info,
                        ));
                    }
                    if actions.clear_delivery_logs {
                        self.delivery_logs.clear();
                        self.db_worker.send(DbWriteCommand::ClearDeliveryLogs);
                        self.toast = Some(ToastNotice::new(
                            "알림 발송 로그를 비웠습니다.",
                            ToastKind::Info,
                        ));
                    }
                    if actions.save_mcp_json {
                        match save_json_with_resolved_path(
                            "mcp_anomalies_latest.json",
                            &self.cached_mcp_json,
                        ) {
                            Ok(full_path) => {
                                self.toast = Some(ToastNotice::new(
                                    format!("MCP JSON 저장 완료: {full_path}"),
                                    ToastKind::Success,
                                ));
                            }
                            Err(e) => {
                                self.toast = Some(ToastNotice::new(
                                    format!("저장 실패: {e}"),
                                    ToastKind::Error,
                                ));
                            }
                        }
                    }
                }
            });

        render_floating_toast(ctx, &mut self.toast);

        if settings_dirty {
            self.mark_settings_dirty(secrets_dirty);
        }
        self.flush_settings_if_due();
    }
}

fn sanitize_f64(val: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if val.is_finite() {
        val.clamp(min, max)
    } else {
        fallback
    }
}

fn save_json_with_resolved_path(filename: &str, content: &str) -> Result<String, String> {
    let path = resolve_project_file(filename);
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

fn load_settings_with_legacy_flag() -> (TerminalSettings, bool) {
    let path = resolve_project_file(SETTINGS_FILE);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return (TerminalSettings::default(), false);
    };
    let had_legacy_plaintext = raw.contains("\"bot_token\"")
        || raw.contains("\"webhook_url\"")
        || raw.contains("\"api_key_or_token\"");
    let parsed = serde_json::from_str::<TerminalSettings>(&raw).unwrap_or_default();
    (parsed, had_legacy_plaintext)
}
