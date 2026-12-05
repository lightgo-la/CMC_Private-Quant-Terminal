use crate::alerts::{AlertChannelsConfig, AlertDeliveryRecord};
use crate::data::models::AnomalyEvent;
use crate::data::{read_config_env_var, resolve_project_file};
use crate::stats::liquidity::AssetLiquidityReport;
use crate::stats::online::AssetAnomalyTracker;
use chrono::Utc;
use rusqlite::{params, Connection};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

const KEYRING_SERVICE: &str = "CMCPrivateQuantTerminal";
const DB_FILENAME: &str = "quant_terminal.db";
const LIVE_MODE_KEY: &str = "live";
const MAX_PERSISTED_ANOMALIES: usize = 500;
const MAX_PERSISTED_DELIVERY_LOGS: usize = 300;

/// Resolves the local SQLite database path inside `%LOCALAPPDATA%\CMCPrivateQuantTerminal`
/// (outside OneDrive/Dropbox desktop folders to prevent cloud sync WAL lock contention
/// and avoid uploading local market/alert history to cloud drives).
pub fn default_sqlite_db_path() -> PathBuf {
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let dir = PathBuf::from(local_app_data).join("CMCPrivateQuantTerminal");
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir.join(DB_FILENAME);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let dir = PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("CMCPrivateQuantTerminal");
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir.join(DB_FILENAME);
        }
    }
    resolve_project_file(DB_FILENAME)
}

/// OS-encrypted credential vault backed by Windows Credential Manager (`keyring` native backend),
/// with transparent fallback to `.env` environment variables and automatic one-way migration
/// from legacy plaintext JSON settings.
pub struct SecretVault;

impl SecretVault {
    pub fn load_secret(account: &str, env_fallback_key: &str) -> String {
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, account) {
            if let Ok(secret) = entry.get_password() {
                let trimmed = secret.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
        }
        read_config_env_var(env_fallback_key)
    }

    /// True when the OS credential vault itself (not the `.env` fallback) holds `account`.
    pub fn vault_has(account: &str) -> bool {
        keyring::Entry::new(KEYRING_SERVICE, account)
            .ok()
            .and_then(|e| e.get_password().ok())
            .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn save_secret(account: &str, value: &str) -> bool {
        let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, account) else {
            return false;
        };
        let trimmed = value.trim();
        if trimmed.is_empty() {
            let _ = entry.delete_credential();
            true
        } else {
            entry.set_password(trimmed).is_ok()
        }
    }

    pub fn hydrate_and_migrate(
        channels: &mut AlertChannelsConfig,
        had_legacy_plaintext_on_disk: bool,
    ) -> (String, bool) {
        let mut migrated = false;
        let cmc_key = Self::load_secret("cmc_api_key", "CMC_API_KEY");

        let mut resolve_field = |field: &mut String, account: &str, env_key: &str| {
            let vault_val = Self::load_secret(account, env_key);
            if had_legacy_plaintext_on_disk && !field.trim().is_empty() {
                let _ = Self::save_secret(account, field);
                migrated = true;
            } else if !vault_val.is_empty() {
                *field = vault_val;
            }
        };

        resolve_field(
            &mut channels.telegram.bot_token,
            "telegram_bot_token",
            "TELEGRAM_BOT_TOKEN",
        );
        resolve_field(
            &mut channels.telegram.chat_id,
            "telegram_chat_id",
            "TELEGRAM_CHAT_ID",
        );
        resolve_field(
            &mut channels.discord.webhook_url,
            "discord_webhook_url",
            "DISCORD_WEBHOOK_URL",
        );
        resolve_field(
            &mut channels.whatsapp.recipient_phone,
            "whatsapp_recipient_phone",
            "WHATSAPP_PHONE",
        );
        resolve_field(
            &mut channels.whatsapp.api_key_or_token,
            "whatsapp_api_key_or_token",
            "WHATSAPP_API_KEY",
        );
        resolve_field(
            &mut channels.whatsapp.phone_number_id,
            "whatsapp_phone_number_id",
            "WHATSAPP_PHONE_NUMBER_ID",
        );

        (cmc_key, migrated)
    }

    pub fn persist_all(cmc_api_key: &str, channels: &AlertChannelsConfig) -> bool {
        let ok_cmc = Self::save_secret("cmc_api_key", cmc_api_key);
        let ok_tg1 = Self::save_secret("telegram_bot_token", &channels.telegram.bot_token);
        let ok_tg2 = Self::save_secret("telegram_chat_id", &channels.telegram.chat_id);
        let ok_dc = Self::save_secret("discord_webhook_url", &channels.discord.webhook_url);
        let ok_wa1 =
            Self::save_secret("whatsapp_recipient_phone", &channels.whatsapp.recipient_phone);
        let ok_wa2 =
            Self::save_secret("whatsapp_api_key_or_token", &channels.whatsapp.api_key_or_token);
        let ok_wa3 =
            Self::save_secret("whatsapp_phone_number_id", &channels.whatsapp.phone_number_id);
        ok_cmc && ok_tg1 && ok_tg2 && ok_dc && ok_wa1 && ok_wa2 && ok_wa3
    }
}

#[derive(Debug, Default)]
pub struct WarmStartBundle {
    pub trackers: Vec<AssetAnomalyTracker>,
    pub anomalies: VecDeque<AnomalyEvent>,
    pub next_anomaly_id: u64,
    pub liquidity_reports: Vec<AssetLiquidityReport>,
    pub delivery_logs: VecDeque<AlertDeliveryRecord>,
}

pub struct QuantPersistenceDb {
    conn: Connection,
}

impl QuantPersistenceDb {
    pub fn open_default() -> Result<Self, String> {
        Self::open_at(&default_sqlite_db_path())
    }

    pub fn open_at(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("Failed to open SQLite ({}): {e}", path.display()))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn =
            Connection::open_in_memory().map_err(|e| format!("In-memory SQLite failed: {e}"))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA busy_timeout = 3000;

                 CREATE TABLE IF NOT EXISTS tracker_snapshots (
                     mode TEXT NOT NULL,
                     ord_idx INTEGER NOT NULL,
                     symbol TEXT NOT NULL,
                     source TEXT NOT NULL,
                     tracker_json TEXT NOT NULL,
                     updated_epoch_secs INTEGER NOT NULL,
                     PRIMARY KEY (mode, symbol, source)
                 );

                 CREATE TABLE IF NOT EXISTS anomaly_events (
                     mode TEXT NOT NULL,
                     id INTEGER NOT NULL,
                     timestamp_utc TEXT NOT NULL,
                     event_json TEXT NOT NULL,
                     created_epoch_secs INTEGER NOT NULL,
                     PRIMARY KEY (mode, id)
                 );

                 CREATE TABLE IF NOT EXISTS liquidity_snapshots (
                     mode TEXT NOT NULL,
                     ord_idx INTEGER NOT NULL,
                     symbol TEXT NOT NULL,
                     report_json TEXT NOT NULL,
                     updated_epoch_secs INTEGER NOT NULL,
                     PRIMARY KEY (mode, symbol)
                 );

                 CREATE TABLE IF NOT EXISTS delivery_logs (
                     seq INTEGER PRIMARY KEY AUTOINCREMENT,
                     timestamp_utc TEXT NOT NULL,
                     record_json TEXT NOT NULL
                 );

                 DELETE FROM tracker_snapshots WHERE mode != 'live';
                 DELETE FROM anomaly_events WHERE mode != 'live';
                 DELETE FROM liquidity_snapshots WHERE mode != 'live';",
            )
            .map_err(|e| format!("SQLite schema initialization failed: {e}"))
    }

    pub fn load_warm_state(&self, max_age_secs: i64) -> WarmStartBundle {
        let now_epoch = Utc::now().timestamp();
        let min_epoch = now_epoch.saturating_sub(max_age_secs.max(60));
        let mut bundle = WarmStartBundle {
            next_anomaly_id: 1,
            ..Default::default()
        };

        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT tracker_json FROM tracker_snapshots
             WHERE mode = ?1 AND updated_epoch_secs >= ?2
             ORDER BY ord_idx ASC",
        ) {
            if let Ok(rows) =
                stmt.query_map(params![LIVE_MODE_KEY, min_epoch], |row| row.get::<_, String>(0))
            {
                for json in rows.flatten() {
                    if let Ok(tr) = serde_json::from_str::<AssetAnomalyTracker>(&json) {
                        bundle.trackers.push(tr);
                    }
                }
            }
        }

        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, event_json FROM anomaly_events
             WHERE mode = ?1
             ORDER BY id DESC
             LIMIT 200",
        ) {
            if let Ok(rows) = stmt.query_map(params![LIVE_MODE_KEY], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            }) {
                let mut rev_events: Vec<AnomalyEvent> = Vec::new();
                let mut max_id = 0u64;
                for (id, json) in rows.flatten() {
                    let uid = id.max(0) as u64;
                    max_id = max_id.max(uid);
                    if let Ok(ev) = serde_json::from_str::<AnomalyEvent>(&json) {
                        rev_events.push(ev);
                    }
                }
                rev_events.reverse();
                bundle.anomalies = rev_events.into_iter().collect();
                bundle.next_anomaly_id = max_id + 1;
            }
        }

        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT report_json FROM liquidity_snapshots
             WHERE mode = ?1 AND updated_epoch_secs >= ?2
             ORDER BY ord_idx ASC",
        ) {
            if let Ok(rows) =
                stmt.query_map(params![LIVE_MODE_KEY, min_epoch], |row| row.get::<_, String>(0))
            {
                for json in rows.flatten() {
                    if let Ok(rep) = serde_json::from_str::<AssetLiquidityReport>(&json) {
                        bundle.liquidity_reports.push(rep);
                    }
                }
            }
        }

        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT record_json FROM delivery_logs
             ORDER BY seq DESC
             LIMIT 200",
        ) {
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                let mut rev_logs: Vec<AlertDeliveryRecord> = Vec::new();
                for json in rows.flatten() {
                    if let Ok(rec) = serde_json::from_str::<AlertDeliveryRecord>(&json) {
                        rev_logs.push(rec);
                    }
                }
                rev_logs.reverse();
                bundle.delivery_logs = rev_logs.into_iter().collect();
            }
        }

        bundle
    }

    pub fn save_trackers(&mut self, trackers: &[AssetAnomalyTracker]) -> Result<(), String> {
        let now_epoch = Utc::now().timestamp();
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM tracker_snapshots WHERE mode = ?1",
            params![LIVE_MODE_KEY],
        )
        .map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO tracker_snapshots (mode, ord_idx, symbol, source, tracker_json, updated_epoch_secs)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|e| e.to_string())?;
            for (idx, tr) in trackers.iter().enumerate() {
                if let Ok(json) = serde_json::to_string(tr) {
                    let _ = stmt.execute(params![
                        LIVE_MODE_KEY,
                        idx as i64,
                        &tr.symbol,
                        &tr.source,
                        json,
                        now_epoch
                    ]);
                }
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn append_anomalies(&mut self, events: &[AnomalyEvent]) -> Result<(), String> {
        if events.is_empty() {
            return Ok(());
        }
        let now_epoch = Utc::now().timestamp();
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO anomaly_events (mode, id, timestamp_utc, event_json, created_epoch_secs)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|e| e.to_string())?;
            for ev in events {
                if let Ok(json) = serde_json::to_string(ev) {
                    let _ = stmt.execute(params![
                        LIVE_MODE_KEY,
                        ev.id as i64,
                        &ev.timestamp_utc,
                        json,
                        now_epoch
                    ]);
                }
            }
        }
        let _ = tx.execute(
            "DELETE FROM anomaly_events
             WHERE mode = ?1 AND id NOT IN (
                 SELECT id FROM anomaly_events WHERE mode = ?1 ORDER BY id DESC LIMIT ?2
             )",
            params![LIVE_MODE_KEY, MAX_PERSISTED_ANOMALIES as i64],
        );
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn save_liquidity_reports(&mut self, reports: &[AssetLiquidityReport]) -> Result<(), String> {
        let now_epoch = Utc::now().timestamp();
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM liquidity_snapshots WHERE mode = ?1",
            params![LIVE_MODE_KEY],
        )
        .map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO liquidity_snapshots (mode, ord_idx, symbol, report_json, updated_epoch_secs)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|e| e.to_string())?;
            for (idx, rep) in reports.iter().enumerate() {
                if let Ok(json) = serde_json::to_string(rep) {
                    let _ = stmt.execute(params![
                        LIVE_MODE_KEY,
                        idx as i64,
                        &rep.symbol,
                        json,
                        now_epoch
                    ]);
                }
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn append_delivery_logs(&mut self, records: &[AlertDeliveryRecord]) -> Result<(), String> {
        if records.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO delivery_logs (timestamp_utc, record_json)
                     VALUES (?1, ?2)",
                )
                .map_err(|e| e.to_string())?;
            for rec in records {
                if let Ok(json) = serde_json::to_string(rec) {
                    let _ = stmt.execute(params![&rec.timestamp_utc, json]);
                }
            }
        }
        let _ = tx.execute(
            "DELETE FROM delivery_logs
             WHERE seq NOT IN (
                 SELECT seq FROM delivery_logs ORDER BY seq DESC LIMIT ?1
             )",
            params![MAX_PERSISTED_DELIVERY_LOGS as i64],
        );
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn clear_live_stats(&mut self) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM tracker_snapshots WHERE mode = ?1",
                params![LIVE_MODE_KEY],
            )
            .map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "DELETE FROM anomaly_events WHERE mode = ?1",
                params![LIVE_MODE_KEY],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_live_anomalies(&mut self) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM anomaly_events WHERE mode = ?1",
                params![LIVE_MODE_KEY],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Masks secret values already persisted in delivery logs (older builds stored reqwest
    /// error text that embedded the Telegram bot token / CallMeBot key in the request URL).
    /// Returns the number of rows rewritten.
    pub fn scrub_delivery_logs(&mut self, secrets: &[String]) -> Result<usize, String> {
        let mut changed = 0usize;
        for sec in secrets {
            let sec = sec.trim();
            if sec.chars().count() < 8 {
                continue;
            }
            let mut variants = vec![sec.to_string()];
            let encoded = crate::alerts::percent_encode_query(sec);
            if encoded != sec {
                variants.push(encoded);
            }
            for v in variants {
                changed += self
                    .conn
                    .execute(
                        "UPDATE delivery_logs SET record_json = replace(record_json, ?1, '***')
                         WHERE instr(record_json, ?1) > 0",
                        params![v],
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(changed)
    }

    pub fn clear_delivery_logs(&mut self) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM delivery_logs", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub enum DbWriteCommand {
    SaveTrackers(Vec<AssetAnomalyTracker>),
    AppendAnomalies(Vec<AnomalyEvent>),
    SaveLiquidity(Vec<AssetLiquidityReport>),
    AppendDeliveryLogs(Vec<AlertDeliveryRecord>),
    ClearLiveStats,
    ClearLiveAnomalies,
    ClearDeliveryLogs,
    ScrubSecrets(Vec<String>),
}

/// Non-blocking background SQLite writer thread so disk persistence adds 0ms to the `egui` frame loop.
pub struct PersistenceWorker {
    tx: Option<mpsc::Sender<DbWriteCommand>>,
    db_path: PathBuf,
}

impl PersistenceWorker {
    pub fn spawn_default() -> (Self, Option<WarmStartBundle>) {
        let db_path = default_sqlite_db_path();
        let warm_live = QuantPersistenceDb::open_at(&db_path)
            .ok()
            .map(|db| db.load_warm_state(86_400));

        let (tx, rx) = mpsc::channel::<DbWriteCommand>();
        let worker_path = db_path.clone();
        let spawned = thread::Builder::new()
            .name("cmc-sqlite-writer".into())
            .spawn(move || {
                let Ok(mut db) = QuantPersistenceDb::open_at(&worker_path) else {
                    return;
                };
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        DbWriteCommand::SaveTrackers(trackers) => {
                            let _ = db.save_trackers(&trackers);
                        }
                        DbWriteCommand::AppendAnomalies(events) => {
                            let _ = db.append_anomalies(&events);
                        }
                        DbWriteCommand::SaveLiquidity(reports) => {
                            let _ = db.save_liquidity_reports(&reports);
                        }
                        DbWriteCommand::AppendDeliveryLogs(records) => {
                            let _ = db.append_delivery_logs(&records);
                        }
                        DbWriteCommand::ClearLiveStats => {
                            let _ = db.clear_live_stats();
                        }
                        DbWriteCommand::ClearLiveAnomalies => {
                            let _ = db.clear_live_anomalies();
                        }
                        DbWriteCommand::ClearDeliveryLogs => {
                            let _ = db.clear_delivery_logs();
                        }
                        DbWriteCommand::ScrubSecrets(secrets) => {
                            let _ = db.scrub_delivery_logs(&secrets);
                        }
                    }
                }
            });

        let sender = spawned.ok().map(|_| tx);
        (
            Self {
                tx: sender,
                db_path,
            },
            warm_live,
        )
    }

    pub fn send(&self, cmd: DbWriteCommand) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::ChannelKind;
    use crate::stats::liquidity::{analyze_asset_liquidity, MarketQuote, MarketType};

    #[test]
    fn test_sqlite_warm_start_roundtrip_trackers_anomalies_liquidity_and_logs() {
        let mut db = QuantPersistenceDb::open_in_memory().expect("in-memory SQLite");

        let mut tr =
            AssetAnomalyTracker::new("BTC".into(), "Bitcoin".into(), "CMC Spot".into(), 12);
        for i in 1..=8 {
            tr.ingest(
                i,
                "2026-12-05T01:00:00Z".into(),
                96_000.0 + i as f64 * 12.0,
                38_000_000_000.0 + i as f64 * 50_000_000.0,
                2.5,
            );
        }
        db.save_trackers(&[tr]).expect("save trackers");

        let ev = AnomalyEvent {
            id: 42,
            timestamp_utc: "2026-12-05T01:05:00Z".into(),
            symbol: "BTC".into(),
            name: "Bitcoin".into(),
            source: "CMC Spot".into(),
            price_usd: 98_500.0,
            volume_24h_usd: 62_000_000_000.0,
            welford_vol_z: 3.9,
            rolling_vol_z: 4.1,
            welford_price_z: 3.2,
            rolling_price_z: 3.5,
            max_abs_z: 4.1,
            volume_vs_mean_ratio: 1.62,
            trigger_reason: "Simultaneous volume & return spike".into(),
        };
        db.append_anomalies(&[ev]).expect("append anomalies");

        let rep = analyze_asset_liquidity(
            "PAXG".into(),
            "PAX Gold".into(),
            "RWA".into(),
            &[
                MarketQuote {
                    exchange: "Binance".into(),
                    chain: "CEX".into(),
                    pair: "PAXG/USDT".into(),
                    market_type: MarketType::Cex,
                    price_usd: 2685.0,
                    volume_24h_usd: 15_000_000.0,
                    aggregate: false,
                },
                MarketQuote {
                    exchange: "Kraken".into(),
                    chain: "CEX".into(),
                    pair: "PAXG/USD".into(),
                    market_type: MarketType::Cex,
                    price_usd: 2686.5,
                    volume_24h_usd: 7_000_000.0,
                    aggregate: false,
                },
            ],
        );
        db.save_liquidity_reports(&[rep]).expect("save liquidity");

        let log = AlertDeliveryRecord {
            timestamp_utc: "2026-12-05T01:05:01Z".into(),
            channel: ChannelKind::Telegram,
            symbol: "BTC".into(),
            title: "[CMC Anomaly Alert] BTC".into(),
            success: true,
            detail: "Delivered (120ms)".into(),
        };
        db.append_delivery_logs(&[log]).expect("append logs");

        let warm = db.load_warm_state(3600);
        assert_eq!(warm.trackers.len(), 1);
        assert_eq!(warm.trackers[0].volume_welford.count(), 8);
        assert_eq!(warm.trackers[0].plot_history.len(), 8);
        assert_eq!(warm.anomalies.len(), 1);
        assert_eq!(warm.next_anomaly_id, 43);
        assert_eq!(warm.liquidity_reports.len(), 1);
        assert_eq!(warm.delivery_logs.len(), 1);
    }

    #[test]
    fn test_scrub_masks_tokens_already_stored_in_delivery_logs() {
        let mut db = QuantPersistenceDb::open_in_memory().expect("in-memory SQLite");
        let token = "123456:ABCdefGhIJKlmnoPQRstu".to_string();
        let leaked = AlertDeliveryRecord {
            timestamp_utc: "2026-12-05T01:05:01Z".into(),
            channel: ChannelKind::Telegram,
            symbol: "BTC".into(),
            title: "t".into(),
            success: false,
            detail: format!("Connection error: error sending request for url (https://api.telegram.org/bot{token}/sendMessage)"),
        };
        db.append_delivery_logs(&[leaked]).unwrap();
        assert_eq!(db.scrub_delivery_logs(std::slice::from_ref(&token)).unwrap(), 1);
        let warm = db.load_warm_state(3600);
        assert_eq!(warm.delivery_logs.len(), 1);
        assert!(!warm.delivery_logs[0].detail.contains(&token));
        assert!(warm.delivery_logs[0].detail.contains("bot***/sendMessage"));
        assert_eq!(db.scrub_delivery_logs(&[token]).unwrap(), 0, "idempotent");
    }

    #[test]
    fn test_alert_channels_json_serialization_strips_plaintext_secrets() {
        let mut cfg = AlertChannelsConfig::default();
        cfg.telegram.enabled = true;
        cfg.telegram.bot_token = "SECRET_TG_TOKEN_123".into();
        cfg.telegram.chat_id = "-100998877".into();
        cfg.discord.enabled = true;
        cfg.discord.webhook_url = "https://discord.com/api/webhooks/SECRET_999".into();
        cfg.whatsapp.enabled = true;
        cfg.whatsapp.api_key_or_token = "SECRET_WA_BEARER_777".into();

        let serialized = serde_json::to_string_pretty(&cfg).expect("serialize config");
        assert!(!serialized.contains("SECRET_TG_TOKEN_123"));
        assert!(!serialized.contains("-100998877"));
        assert!(!serialized.contains("SECRET_999"));
        assert!(!serialized.contains("SECRET_WA_BEARER_777"));
        assert!(serialized.contains("\"enabled\": true"));
    }
}
