use crate::data::models::AnomalyEvent;
use crate::stats::liquidity::AssetLiquidityReport;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::timeout;

const MAX_HTTP_REQUEST_BYTES: usize = 65_536;
const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONCURRENT_MCP_CONNECTIONS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum BridgeBindState {
    #[default]
    Starting,
    Listening,
    Failed(String),
}

#[derive(Debug, Default)]
pub struct McpSharedState {
    pub z_threshold: f64,
    pub anomalies: Vec<AnomalyEvent>,
    pub liquidity_reports: Vec<AssetLiquidityReport>,
    pub bind_state: BridgeBindState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpContextBundle {
    pub protocol: String,
    pub generated_at_utc: String,
    pub z_score_threshold: f64,
    pub anomaly_count: usize,
    pub suggested_llm_prompt: String,
    pub anomalies: Vec<AnomalyEvent>,
}

/// Builds an MCP context payload containing only events meeting `|Z| >= z_threshold`
/// with deduplicated ticker symbols in `suggested_llm_prompt`.
pub fn build_mcp_anomaly_payload(anomalies: &[AnomalyEvent], z_threshold: f64) -> McpContextBundle {
    let filtered: Vec<AnomalyEvent> = anomalies
        .iter()
        .filter(|ev| ev.max_abs_z >= z_threshold)
        .cloned()
        .collect();

    let mut unique_symbols: Vec<&str> = Vec::new();
    for ev in &filtered {
        if !unique_symbols.contains(&ev.symbol.as_str()) {
            unique_symbols.push(ev.symbol.as_str());
        }
    }

    let suggested_prompt = if unique_symbols.is_empty() {
        format!("No assets currently exceed the |Z-score| ≥ {z_threshold:.1} anomaly threshold.")
    } else {
        format!(
            "Anomalies with |Z| ≥ {:.1} (Welford online Z-score and rolling standard deviation) were detected in: {}. \
             Based on breaking news, on-chain whale transfers, DEX pool liquidity shifts, and exchange announcements, \
             please analyze why volume and/or price moved abnormally right now.",
            z_threshold,
            unique_symbols.join(", ")
        )
    };

    McpContextBundle {
        protocol: "mcp/2025-03-26".into(),
        generated_at_utc: Utc::now().to_rfc3339(),
        z_score_threshold: z_threshold,
        anomaly_count: filtered.len(),
        suggested_llm_prompt: suggested_prompt,
        anomalies: filtered,
    }
}

pub async fn run_local_mcp_bridge(
    port: u16,
    shared: Arc<RwLock<McpSharedState>>,
) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let listener = match TcpListener::bind(&addr).await {
        Ok(l) => {
            write_lock_recover(&shared).bind_state = BridgeBindState::Listening;
            l
        }
        Err(e) => {
            let msg = format!("Failed to bind port {port}: {e}");
            write_lock_recover(&shared).bind_state = BridgeBindState::Failed(msg.clone());
            return Err(msg);
        }
    };

    let limiter = Arc::new(Semaphore::new(MAX_CONCURRENT_MCP_CONNECTIONS));

    loop {
        let (socket, _) = match listener.accept().await {
            Ok(pair) => pair,
            Err(_) => continue,
        };
        let Ok(permit) = Arc::clone(&limiter).try_acquire_owned() else {
            continue;
        };
        let state = Arc::clone(&shared);
        tokio::spawn(async move {
            let _permit = permit;
            let _ = timeout(SOCKET_IO_TIMEOUT, handle_http_connection(socket, state)).await;
        });
    }
}

async fn handle_http_connection(
    mut socket: TcpStream,
    state: Arc<RwLock<McpSharedState>>,
) -> Result<(), ()> {
    let raw_bytes = read_complete_http_request(&mut socket).await?;
    let req_text = String::from_utf8_lossy(&raw_bytes);

    let (header_section, body_str) = req_text
        .split_once("\r\n\r\n")
        .or_else(|| req_text.split_once("\n\n"))
        .unwrap_or((&req_text, ""));

    let mut lines = header_section.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_target = parts.next().unwrap_or("/");
    let clean_path = raw_target.split('?').next().unwrap_or("/");

    let mut localhost_origin: Option<String> = None;
    let mut host_allowed = true;
    for line in lines {
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        let v = val.trim();
        if name.eq_ignore_ascii_case("origin") {
            if v.starts_with("http://127.0.0.1") || v.starts_with("http://localhost") {
                localhost_origin = Some(v.to_string());
            }
        } else if name.eq_ignore_ascii_case("host") {
            host_allowed = is_local_host_header(v);
        }
    }

    if !host_allowed {
        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: 36\r\nConnection: close\r\n\r\n{\"error\":\"Forbidden non-local Host\"}";
        let _ = socket.write_all(resp.as_bytes()).await;
        return Ok(());
    }

    if method.eq_ignore_ascii_case("OPTIONS") {
        let cors = localhost_origin
            .map(|o| format!("Access-Control-Allow-Origin: {o}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\n"))
            .unwrap_or_default();
        let resp = format!("HTTP/1.1 204 No Content\r\n{cors}Content-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = socket.write_all(resp.as_bytes()).await;
        return Ok(());
    }

    let mut extra_headers = String::new();
    let (status_line, body_opt) = match (method, clean_path) {
        ("GET", "/mcp/anomalies") => {
            let guard = read_lock_recover(&state);
            let payload = build_mcp_anomaly_payload(&guard.anomalies, guard.z_threshold);
            let json_str = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());
            ("HTTP/1.1 200 OK", Some(json_str))
        }
        ("GET", "/mcp/liquidity") => {
            let guard = read_lock_recover(&state);
            let json_str =
                serde_json::to_string_pretty(&guard.liquidity_reports).unwrap_or_else(|_| "[]".into());
            ("HTTP/1.1 200 OK", Some(json_str))
        }
        ("POST", "/mcp") => match handle_mcp_body(body_str, &state) {
            Some(reply_json) => ("HTTP/1.1 200 OK", Some(reply_json)),
            None => ("HTTP/1.1 202 Accepted", None),
        },
        // Streamable HTTP: a server without an SSE stream answers GET /mcp with 405.
        (_, "/mcp") => {
            extra_headers.push_str("Allow: POST, OPTIONS\r\n");
            let err_json = json!({ "error": "Method Not Allowed", "allow": ["POST", "OPTIONS"] }).to_string();
            ("HTTP/1.1 405 Method Not Allowed", Some(err_json))
        }
        ("GET", "/") => {
            let info = json!({
                "service": "CMC Private Quant Terminal",
                "protocol": "mcp/2025-03-26",
                "endpoints": [
                    "GET /mcp/anomalies",
                    "GET /mcp/liquidity",
                    "POST /mcp"
                ]
            })
            .to_string();
            ("HTTP/1.1 200 OK", Some(info))
        }
        _ => {
            let err_json = json!({ "error": "Not Found", "path": clean_path }).to_string();
            ("HTTP/1.1 404 Not Found", Some(err_json))
        }
    };

    let cors_header = localhost_origin
        .map(|o| format!("Access-Control-Allow-Origin: {o}\r\n"))
        .unwrap_or_default();

    let response = match body_opt {
        Some(body_json) => format!(
            "{status_line}\r\nContent-Type: application/json; charset=utf-8\r\n{cors_header}{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body_json}",
            body_json.len()
        ),
        None => format!(
            "{status_line}\r\n{cors_header}Content-Length: 0\r\nConnection: close\r\n\r\n"
        ),
    };

    let _ = socket.write_all(response.as_bytes()).await;
    Ok(())
}

/// Reads until HTTP headers end and the full `Content-Length` body has arrived.
async fn read_complete_http_request(socket: &mut TcpStream) -> Result<Vec<u8>, ()> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end_offset: Option<usize> = None;
    let mut expected_body_len: usize = 0;

    loop {
        let n = socket.read(&mut chunk).await.map_err(|_| ())?;
        if n == 0 {
            break;
        }
        if buf.len() + n > MAX_HTTP_REQUEST_BYTES {
            return Err(());
        }
        buf.extend_from_slice(&chunk[..n]);

        if header_end_offset.is_none() {
            if let Some((hdr_end, delim_len)) = find_header_terminator(&buf) {
                let body_start = hdr_end + delim_len;
                header_end_offset = Some(body_start);
                expected_body_len = parse_content_length(&buf[..hdr_end]);
            }
        }

        if let Some(body_start) = header_end_offset {
            if buf.len() >= body_start + expected_body_len {
                break;
            }
        }
    }

    if buf.is_empty() {
        Err(())
    } else {
        Ok(buf)
    }
}

fn find_header_terminator(buf: &[u8]) -> Option<(usize, usize)> {
    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some((pos, 4));
    }
    buf.windows(2).position(|w| w == b"\n\n").map(|pos| (pos, 2))
}

fn parse_content_length(header_bytes: &[u8]) -> usize {
    let text = String::from_utf8_lossy(header_bytes);
    for line in text.lines() {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                if let Ok(len) = val.trim().parse::<usize>() {
                    return len.min(MAX_HTTP_REQUEST_BYTES);
                }
            }
        }
    }
    0
}

/// Processes a POST /mcp body: a single JSON-RPC message or a batch (array). Returns `None`
/// when nothing needs answering (only notifications), which maps to `202 Accepted`.
fn handle_mcp_body(raw_body: &str, state: &Arc<RwLock<McpSharedState>>) -> Option<String> {
    let parsed: Value = match serde_json::from_str(raw_body) {
        Ok(v) => v,
        Err(e) => {
            return Some(
                json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                })
                .to_string(),
            );
        }
    };
    match parsed {
        Value::Array(items) => {
            if items.is_empty() {
                return Some(
                    json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32600, "message": "Invalid Request: empty batch" }
                    })
                    .to_string(),
                );
            }
            let replies: Vec<Value> = items
                .into_iter()
                .filter_map(|item| handle_mcp_message(item, state))
                .collect();
            (!replies.is_empty()).then(|| Value::Array(replies).to_string())
        }
        single => handle_mcp_message(single, state).map(|v| v.to_string()),
    }
}

#[cfg(test)]
fn handle_mcp_jsonrpc(raw_body: &str, state: &Arc<RwLock<McpSharedState>>) -> Option<String> {
    handle_mcp_body(raw_body, state)
}

/// Processes one JSON-RPC 2.0 request or notification (`None` for notifications).
fn handle_mcp_message(req: Value, state: &Arc<RwLock<McpSharedState>>) -> Option<Value> {
    if !req.is_object() {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32600, "message": "Invalid Request: not an object" }
        }));
    }

    // JSON-RPC 2.0 notifications omit `id` and must not receive a JSON-RPC response envelope
    let id = req.get("id").cloned()?;

    let Some(method) = req.get("method").and_then(Value::as_str) else {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32600, "message": "Invalid Request: missing method" }
        }));
    };

    let ok_result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-03-26",
            "serverInfo": { "name": "CMC Private Quant Terminal", "version": "0.2.0" },
            "capabilities": { "tools": {} }
        })),
        "ping" => Ok(json!({})),
        "resources/list" => Ok(json!({ "resources": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        "tools/list" => Ok(json!({
            "tools": [
                {
                    "name": "get_realtime_anomalies",
                    "description": "Returns anomaly context for assets exceeding |Z| >= threshold across log-return and log-volume Welford O(1) and rolling Z-scores",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "symbol": { "type": "string", "description": "Optional ticker symbol filter (e.g. BTC, ONDO)" },
                            "min_abs_z": { "type": "number", "description": "Optional minimum |Z| threshold override" }
                        }
                    }
                },
                {
                    "name": "get_rwa_liquidity_risk",
                    "description": "Returns cross-venue HHI concentration, spread dispersion (bps), and percentile box-plot statistics for RWA and multi-chain tokens",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "symbol": { "type": "string", "description": "Optional asset symbol filter (e.g. PAXG, USDY)" }
                        }
                    }
                }
            ]
        })),
        "tools/call" => {
            let tool_name = req
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let args = req.pointer("/params/arguments");
            let sym_filter = args
                .and_then(|a| a.get("symbol"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let min_z_override = args
                .and_then(|a| a.get("min_abs_z"))
                .and_then(Value::as_f64)
                .filter(|z| z.is_finite() && *z > 0.0);

            let guard = read_lock_recover(state);
            match tool_name {
                "get_realtime_anomalies" => {
                    let thresh = min_z_override.unwrap_or(guard.z_threshold);
                    let mut payload = build_mcp_anomaly_payload(&guard.anomalies, thresh);
                    if let Some(sym) = sym_filter {
                        payload
                            .anomalies
                            .retain(|ev| ev.symbol.eq_ignore_ascii_case(sym));
                        payload.anomaly_count = payload.anomalies.len();
                    }
                    let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
                    Ok(json!({ "content": [{ "type": "text", "text": text }] }))
                }
                "get_rwa_liquidity_risk" => {
                    let filtered: Vec<_> = guard
                        .liquidity_reports
                        .iter()
                        .filter(|r| {
                            sym_filter
                                .map(|s| r.symbol.eq_ignore_ascii_case(s))
                                .unwrap_or(true)
                        })
                        .cloned()
                        .collect();
                    let text = serde_json::to_string_pretty(&filtered).unwrap_or_default();
                    Ok(json!({ "content": [{ "type": "text", "text": text }] }))
                }
                other => Err((-32602, format!("Unknown tool name: {other}"))),
            }
        }
        other => Err((-32601, format!("Method not found: {other}"))),
    };

    let envelope = match ok_result {
        Ok(result) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        }),
    };

    Some(envelope)
}

fn read_lock_recover(
    lock: &RwLock<McpSharedState>,
) -> std::sync::RwLockReadGuard<'_, McpSharedState> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write_lock_recover(
    lock: &RwLock<McpSharedState>,
) -> std::sync::RwLockWriteGuard<'_, McpSharedState> {
    lock.write().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn is_local_host_header(raw_host: &str) -> bool {
    let trimmed = raw_host.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with("[::1]") {
        return true;
    }
    let host_only = trimmed.split(':').next().unwrap_or(trimmed);
    host_only.eq_ignore_ascii_case("localhost") || host_only == "127.0.0.1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mcp_payload_filters_by_threshold_and_dedups_symbols() {
        let sample = vec![
            AnomalyEvent {
                id: 1,
                timestamp_utc: "2026-12-05T00:00:00Z".into(),
                symbol: "BTC".into(),
                name: "Bitcoin".into(),
                source: "CMC Spot".into(),
                price_usd: 96000.0,
                volume_24h_usd: 40e9,
                welford_vol_z: 1.9,
                rolling_vol_z: 1.8,
                welford_price_z: 0.4,
                rolling_price_z: 0.3,
                max_abs_z: 1.9,
                volume_vs_mean_ratio: 1.2,
                trigger_reason: "test".into(),
            },
            AnomalyEvent {
                id: 2,
                timestamp_utc: "2026-12-05T00:01:00Z".into(),
                symbol: "ETH".into(),
                name: "Ethereum".into(),
                source: "CMC Spot".into(),
                price_usd: 3500.0,
                volume_24h_usd: 25e9,
                welford_vol_z: 3.4,
                rolling_vol_z: 3.1,
                welford_price_z: 1.1,
                rolling_price_z: 1.0,
                max_abs_z: 3.4,
                volume_vs_mean_ratio: 1.5,
                trigger_reason: "test".into(),
            },
            AnomalyEvent {
                id: 3,
                timestamp_utc: "2026-12-05T00:02:00Z".into(),
                symbol: "ETH".into(),
                name: "Ethereum".into(),
                source: "CMC Spot".into(),
                price_usd: 3520.0,
                volume_24h_usd: 26e9,
                welford_vol_z: 3.6,
                rolling_vol_z: 3.2,
                welford_price_z: 1.2,
                rolling_price_z: 1.1,
                max_abs_z: 3.6,
                volume_vs_mean_ratio: 1.6,
                trigger_reason: "test".into(),
            },
        ];

        let bundle = build_mcp_anomaly_payload(&sample, 3.0);
        assert_eq!(bundle.anomaly_count, 2);
        assert_eq!(bundle.suggested_llm_prompt.matches("ETH").count(), 1);
        assert!(!bundle.suggested_llm_prompt.contains("BTC"));
    }

    #[test]
    fn test_jsonrpc_batch_requests_and_notifications() {
        let shared = Arc::new(RwLock::new(McpSharedState::default()));
        let batch = r#"[
            {"jsonrpc":"2.0","id":1,"method":"ping"},
            {"jsonrpc":"2.0","method":"notifications/initialized"},
            {"jsonrpc":"2.0","id":2,"method":"tools/list"}
        ]"#;
        let resp: Value = serde_json::from_str(&handle_mcp_body(batch, &shared).unwrap()).unwrap();
        let arr = resp.as_array().expect("batch answers with an array");
        assert_eq!(arr.len(), 2, "notification gets no reply");
        assert_eq!(arr[0]["id"], 1);
        assert_eq!(arr[1]["id"], 2);

        let only_notifs = r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#;
        assert!(handle_mcp_body(only_notifs, &shared).is_none());

        let empty: Value = serde_json::from_str(&handle_mcp_body("[]", &shared).unwrap()).unwrap();
        assert_eq!(empty["error"]["code"], -32600);
    }

    #[tokio::test]
    async fn test_get_on_mcp_endpoint_is_405_with_allow_header() {
        let shared = Arc::new(RwLock::new(McpSharedState::default()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let st = Arc::clone(&shared);
        tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let _ = handle_http_connection(sock, st).await;
        });
        let mut c = TcpStream::connect(addr).await.unwrap();
        c.write_all(b"GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8_lossy(&out);
        assert!(text.starts_with("HTTP/1.1 405"), "{text}");
        assert!(text.contains("Allow: POST, OPTIONS"), "{text}");
    }

    #[test]
    fn test_jsonrpc_notification_and_error_spec_compliance() {
        let shared = Arc::new(RwLock::new(McpSharedState::default()));
        // Notification without `id` -> None (202 Accepted)
        let notif = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert!(handle_mcp_jsonrpc(notif, &shared).is_none());

        // Unknown method -> top-level `error` object, no `result`
        let bad_method = r#"{"jsonrpc":"2.0","id":7,"method":"nonexistent"}"#;
        let resp: Value =
            serde_json::from_str(&handle_mcp_jsonrpc(bad_method, &shared).unwrap()).unwrap();
        assert!(resp.get("result").is_none());
        assert_eq!(resp["error"]["code"], -32601);
    }
}
