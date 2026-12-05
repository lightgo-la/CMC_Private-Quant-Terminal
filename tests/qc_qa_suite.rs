use cmc_private_quant_terminal::data::cmc_client::{load_api_key_from_env_or_dotenv, CmcApiClient};
use cmc_private_quant_terminal::data::models::{AnomalyEvent, AssetMarketsSnapshot, MarketTick};
use cmc_private_quant_terminal::mcp::{
    build_mcp_anomaly_payload, run_local_mcp_bridge, McpSharedState,
};
use cmc_private_quant_terminal::stats::liquidity::{
    analyze_asset_liquidity, compute_percentiles, ConcentrationGrade, MarketQuote, MarketType,
};
use cmc_private_quant_terminal::stats::online::{AssetAnomalyTracker, RollingStats, WelfordStats};
use cmc_private_quant_terminal::ui::{format_price, format_usd_compact};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::Value;
use std::sync::{Arc, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

// ============================================================================
// QC SUITE: 10,000 Quality Control Stress, Numerical Stability & Property Tests
// ============================================================================

#[test]
fn qc_01_welford_online_2500_cases() {
    let mut rng = StdRng::seed_from_u64(202_601);
    let mut passed = 0usize;

    for case in 0..2500 {
        let mut w = WelfordStats::new();
        let n = rng.gen_range(2..=120);
        // Test wide magnitude scales including huge base offsets (catastrophic cancellation stress)
        let base_scale = match case % 5 {
            0 => 1e-4,
            1 => 1.0,
            2 => 1e5,
            3 => 1e9,
            _ => 1e11,
        };
        let noise_scale = base_scale * rng.gen_range(1e-5..0.15);

        let mut raw = Vec::with_capacity(n);
        for step in 0..n {
            // Periodically inject NaN / +Inf / -Inf to verify resilience
            if case % 17 == 0 && step == n / 2 {
                let z_nan = w.update_and_zscore(f64::NAN, 5);
                let z_inf = w.update_and_zscore(f64::INFINITY, 5);
                let z_ninf = w.update_and_zscore(f64::NEG_INFINITY, 5);
                assert_eq!(z_nan, 0.0);
                assert_eq!(z_inf, 0.0);
                assert_eq!(z_ninf, 0.0);
            }
            let val = base_scale + rng.gen_range(-noise_scale..noise_scale);
            let z = w.update_and_zscore(val, 5);
            assert!(z.is_finite(), "case {}: non-finite z={}", case, z);
            raw.push(val);
        }

        // Exact two-pass reference check
        let ref_mean = raw.iter().sum::<f64>() / raw.len() as f64;
        let ref_var = raw
            .iter()
            .map(|&x| {
                let d = x - ref_mean;
                d * d
            })
            .sum::<f64>()
            / (raw.len() - 1) as f64;
        let ref_std = ref_var.sqrt();

        assert_eq!(w.count(), raw.len() as u64);
        let mean_rel_err = (w.mean() - ref_mean).abs() / ref_mean.abs().max(1.0);
        assert!(
            mean_rel_err < 1e-9,
            "case {}: mean drift {} vs {}",
            case,
            w.mean(),
            ref_mean
        );

        let std_rel_err = (w.std_dev() - ref_std).abs() / ref_std.abs().max(1e-9);
        assert!(
            std_rel_err < 1e-5,
            "case {}: std drift {} vs {} (rel={})",
            case,
            w.std_dev(),
            ref_std,
            std_rel_err
        );

        assert!(w.variance() >= 0.0 && w.variance().is_finite());
        assert!(w.min().unwrap() <= w.mean() + 1e-6);
        assert!(w.max().unwrap() >= w.mean() - 1e-6);
        // Verify O(1) memory footprint invariant of WelfordStats: fixed fields plus the
        // regime-shift ring buffer, which never holds more than REGIME_SHIFT_STREAK values.
        assert!(std::mem::size_of::<WelfordStats>() <= 128);

        passed += 1;
    }

    assert_eq!(passed, 2500);
    println!("[QC-01] Welford Online Algorithm: {}/2500 PASSED", passed);
}

#[test]
fn qc_02_rolling_window_zscore_2500_cases() {
    let mut rng = StdRng::seed_from_u64(202_602);
    let mut passed = 0usize;

    for case in 0..2500 {
        let win = rng.gen_range(5..=60);
        let mut r = RollingStats::new(win);
        let n = win + rng.gen_range(5..=50);
        let base = rng.gen_range(10.0..1e7);
        let spread = base * rng.gen_range(0.005..0.05);

        let mut history = Vec::with_capacity(n);
        for i in 0..n {
            if case % 23 == 0 && i == n / 3 {
                assert_eq!(r.update_and_zscore(f64::NAN, 5), 0.0);
            }
            let val = base + rng.gen_range(-spread..spread);
            let z = r.update_and_zscore(val, 5);
            assert!(z.is_finite());
            if i < 5 {
                assert_eq!(z, 0.0, "Warmup tick {} must yield z=0", i);
            }
            history.push(val);
            assert!(r.len() <= win);
        }

        // Verify rolling mean/std matches exact tail slice
        let tail = &history[history.len().saturating_sub(win)..];
        let ref_mean = tail.iter().sum::<f64>() / tail.len() as f64;
        let ref_std = (tail.iter().map(|&x| (x - ref_mean).powi(2)).sum::<f64>()
            / (tail.len() - 1) as f64)
            .sqrt();

        assert!((r.mean() - ref_mean).abs() / ref_mean.abs().max(1.0) < 1e-10);
        assert!((r.std_dev() - ref_std).abs() / ref_std.abs().max(1e-9) < 1e-9);

        // Inject guaranteed +5 sigma anomaly spike and confirm detection > 2.5
        if r.std_dev() > 1e-9 {
            let spike_val = r.mean() + 5.0 * r.std_dev();
            let spike_z = r.update_and_zscore(spike_val, 5);
            assert!(
                spike_z > 4.5,
                "case {}: expected spike_z > 4.5, got {}",
                case,
                spike_z
            );
        }

        // Dynamic resize test
        let new_win = rng.gen_range(3..=25);
        r.set_window_size(new_win);
        assert!(r.len() <= new_win);

        passed += 1;
    }

    assert_eq!(passed, 2500);
    println!("[QC-02] Rolling Window & Z-Score: {}/2500 PASSED", passed);
}

#[test]
fn qc_03_hhi_and_spread_2500_cases() {
    let mut rng = StdRng::seed_from_u64(202_603);
    let mut passed = 0usize;

    for case in 0..2500 {
        let num_markets = match case % 10 {
            0 => 1,  // Monopoly
            1 => 2,  // Duopoly
            _ => rng.gen_range(3..=35),
        };
        let base_price = 10f64.powf(rng.gen_range(-2.0..5.0));
        let mut quotes = Vec::with_capacity(num_markets + 2);

        for m in 0..num_markets {
            let dev = rng.gen_range(-0.04..0.04);
            let vol = if case % 13 == 0 {
                // Extreme whale concentration
                if m == 0 {
                    100_000_000.0
                } else {
                    rng.gen_range(1_000.0..50_000.0)
                }
            } else {
                rng.gen_range(50_000.0..20_000_000.0)
            };
            quotes.push(MarketQuote {
                exchange: format!("Venue-{}", m),
                chain: if m % 2 == 0 { "Ethereum".into() } else { "CEX".into() },
                pair: "ASSET/USDC".into(),
                market_type: match m % 3 {
                    0 => MarketType::Cex,
                    1 => MarketType::Dex,
                    _ => MarketType::RwaPrimary,
                },
                price_usd: (base_price * (1.0 + dev)).max(1e-6),
                volume_24h_usd: vol,
                aggregate: false,
            });
        }

        // Inject malformed quotes periodically to confirm defensive filtering
        if case % 19 == 0 {
            quotes.push(MarketQuote {
                exchange: "BadNaN".into(),
                chain: "X".into(),
                pair: "BAD".into(),
                market_type: MarketType::Dex,
                price_usd: f64::NAN,
                volume_24h_usd: 1_000.0,
                aggregate: false,
            });
            quotes.push(MarketQuote {
                exchange: "BadInf".into(),
                chain: "X".into(),
                pair: "BAD".into(),
                market_type: MarketType::Dex,
                price_usd: 100.0,
                volume_24h_usd: f64::INFINITY,
                aggregate: false,
            });
            quotes.push(MarketQuote {
                exchange: "NegPrice".into(),
                chain: "X".into(),
                pair: "BAD".into(),
                market_type: MarketType::Dex,
                price_usd: -5.0,
                volume_24h_usd: 5_000.0,
                aggregate: false,
            });
        }

        let report = analyze_asset_liquidity(
            format!("SYM{}", case),
            "Test RWA".into(),
            "RWA".into(),
            &quotes,
        );

        assert_eq!(report.market_count, num_markets);
        let min_possible_hhi = 10_000.0 / num_markets as f64;
        assert!(
            report.hhi.hhi_10000 >= min_possible_hhi - 1e-4
                && report.hhi.hhi_10000 <= 10_000.0 + 1e-4,
            "case {}: HHI out of bounds: {}",
            case,
            report.hhi.hhi_10000
        );
        assert!((report.hhi.hhi_unit * 10_000.0 - report.hhi.hhi_10000).abs() < 1e-6);

        let sum_shares: f64 = report.market_rows.iter().map(|r| r.share_pct).sum();
        assert!((sum_shares - 100.0).abs() < 1e-5);

        let sum_hhi: f64 = report.market_rows.iter().map(|r| r.hhi_contrib_10000).sum();
        assert!((sum_hhi - report.hhi.hhi_10000).abs() < 1e-5);

        // Regulatory grade consistency
        let expected_grade = if report.hhi.hhi_10000 < 1500.0 {
            ConcentrationGrade::Competitive
        } else if report.hhi.hhi_10000 <= 2500.0 {
            ConcentrationGrade::Moderate
        } else {
            ConcentrationGrade::HighlyConcentrated
        };
        assert_eq!(report.hhi.grade, expected_grade);

        // Spread & VWAP bounds
        assert!(report.spread.min_price <= report.spread.vwap + 1e-9);
        assert!(report.spread.vwap <= report.spread.max_price + 1e-9);
        assert!(report.spread.max_min_spread_pct >= 0.0);
        assert!(
            (report.spread.spread_bps - report.spread.max_min_spread_pct * 100.0).abs() < 1e-7
        );
        assert!(report.risk_score >= 0.0 && report.risk_score <= 100.0);

        passed += 1;
    }

    assert_eq!(passed, 2500);
    println!("[QC-03] HHI & Cross-Exchange Spread: {}/2500 PASSED", passed);
}

#[test]
fn qc_04_percentiles_and_boxplot_2500_cases() {
    let mut rng = StdRng::seed_from_u64(202_604);
    let mut passed = 0usize;

    for case in 0..2500 {
        let values: Vec<f64> = match case % 12 {
            0 => vec![],                                    // empty
            1 => vec![f64::NAN, f64::INFINITY],             // all non-finite
            2 => vec![42.0],                                // singleton
            3 => vec![100.0; 10],                           // degenerate zero-IQR
            _ => {
                let n = rng.gen_range(2..=80);
                let mut v: Vec<f64> = (0..n).map(|_| rng.gen_range(-500.0..500.0)).collect();
                if case % 4 == 0 {
                    v.push(5000.0); // deliberate upper outlier
                    v.push(-4500.0); // deliberate lower outlier
                }
                if case % 9 == 0 {
                    v.push(f64::NAN);
                }
                v
            }
        };

        let p = compute_percentiles(&values);
        assert!(p.min.is_finite() && p.max.is_finite() && p.median.is_finite());
        assert!(p.min <= p.p5 + 1e-12);
        assert!(p.p5 <= p.q1 + 1e-12);
        assert!(p.q1 <= p.median + 1e-12);
        assert!(p.median <= p.q3 + 1e-12);
        assert!(p.q3 <= p.p95 + 1e-12);
        assert!(p.p95 <= p.max + 1e-12);
        assert!(p.iqr >= 0.0);
        assert!(p.min <= p.whisker_low + 1e-12);
        assert!(p.whisker_low <= p.q1 + 1e-12);
        assert!(p.q3 <= p.whisker_high + 1e-12);
        assert!(p.whisker_high <= p.max + 1e-12);

        let lo_fence = p.q1 - 1.5 * p.iqr;
        let hi_fence = p.q3 + 1.5 * p.iqr;
        for &o in &p.outliers {
            assert!(o < lo_fence || o > hi_fence);
        }

        passed += 1;
    }

    assert_eq!(passed, 2500);
    println!(
        "[QC-04] Percentiles & Tukey Box Plot Invariants: {}/2500 PASSED",
        passed
    );
}

// ============================================================================
// QA SUITE: 1,000 End-to-End Quality Assurance & Live Integration Tests
// ============================================================================

#[test]
fn qa_01_streaming_anomaly_mcp_pipeline_500_scenarios() {
    let mut passed = 0usize;

    for scenario in 0..500 {
        let mut sim = MarketSimulator::new();
        let threshold = 2.5;
        let mut trackers: Vec<AssetAnomalyTracker> = Vec::new();
        let mut events: Vec<AnomalyEvent> = Vec::new();

        // 12 warmup + baseline ticks
        for tick_idx in 1..=12u64 {
            let ticks = sim.next_ticks(None);
            for tick in ticks {
                let tr = if let Some(t) = trackers.iter_mut().find(|t| t.symbol == tick.symbol) {
                    t
                } else {
                    trackers.push(AssetAnomalyTracker::new(
                        tick.symbol.clone(),
                        tick.name.clone(),
                        tick.source.clone(),
                        15,
                    ));
                    trackers.last_mut().unwrap()
                };
                tr.ingest(
                    tick_idx,
                    tick.timestamp_utc,
                    tick.price_usd,
                    tick.volume_24h_usd,
                    threshold,
                );
            }
        }

        // Inject forced anomaly on rotating target symbol
        let target_sym = trackers[scenario % trackers.len()].symbol.clone();
        let spike_ticks = sim.next_ticks(Some(&target_sym));
        let mut detected_target = false;

        for tick in spike_ticks {
            let tr = trackers
                .iter_mut()
                .find(|t| t.symbol == tick.symbol)
                .unwrap();
            let prior_mean = tr.volume_welford.mean();
            let pt = tr.ingest(
                13,
                tick.timestamp_utc.clone(),
                tick.price_usd,
                tick.volume_24h_usd,
                threshold,
            );
            assert!(tr.plot_history.len() <= 120);
            if pt.max_abs_z >= threshold {
                if tick.symbol == target_sym {
                    detected_target = true;
                }
                events.push(AnomalyEvent {
                    id: events.len() as u64 + 1,
                    timestamp_utc: tick.timestamp_utc,
                    symbol: tick.symbol,
                    name: tick.name,
                    source: tick.source,
                    price_usd: tick.price_usd,
                    volume_24h_usd: tick.volume_24h_usd,
                    welford_vol_z: pt.welford_vol_z,
                    rolling_vol_z: pt.rolling_vol_z,
                    welford_price_z: pt.welford_price_z,
                    rolling_price_z: pt.rolling_price_z,
                    max_abs_z: pt.max_abs_z,
                    volume_vs_mean_ratio: tick.volume_24h_usd / prior_mean.max(1.0),
                    trigger_reason: "Abnormal volume surge".into(),
                });
            }
        }

        assert!(
            detected_target,
            "QA scenario {}: forced spike on {} was not detected!",
            scenario, target_sym
        );

        // Verify MCP context payload serialization round-trip
        let bundle = build_mcp_anomaly_payload(&events, threshold);
        assert_eq!(bundle.anomaly_count, events.len());
        assert!(bundle.suggested_llm_prompt.contains(&target_sym));
        let json = serde_json::to_string(&bundle).expect("MCP JSON serialize failed");
        let parsed: Value = serde_json::from_str(&json).expect("MCP JSON parse failed");
        assert_eq!(parsed["anomaly_count"].as_u64().unwrap() as usize, events.len());

        passed += 1;
    }

    assert_eq!(passed, 500);
    println!(
        "[QA-01] End-to-End Streaming Anomaly + MCP Payload: {}/500 PASSED",
        passed
    );
}

#[test]
fn qa_02_rwa_liquidity_boxplot_and_ui_formatters_400_scenarios() {
    let sim = MarketSimulator::new();
    let mut passed = 0usize;

    for scenario in 0..400 {
        let snaps = sim.generate_rwa_snapshots();
        assert_eq!(snaps.len(), 6);

        for snap in snaps {
            let report = analyze_asset_liquidity(snap.symbol, snap.name, snap.category, &snap.quotes);
            // BoxPlot spread validity
            let dp = &report.deviation_bps_percentiles;
            assert!(dp.whisker_low <= dp.q1 + 1e-9);
            assert!(dp.q1 <= dp.median + 1e-9);
            assert!(dp.median <= dp.q3 + 1e-9);
            assert!(dp.q3 <= dp.whisker_high + 1e-9);

            // UI formatter safety
            let p_str = format_price(report.spread.vwap);
            let v_str = format_usd_compact(report.total_volume_24h);
            assert!(p_str.starts_with('$'));
            assert!(v_str.starts_with('$'));
        }

        // Edge-case UI formatting checks
        if scenario % 10 == 0 {
            assert_eq!(format_usd_compact(f64::NAN), "$0.00");
            assert_eq!(format_price(f64::INFINITY), "$0.00");
            assert!(format_usd_compact(2.5e12).ends_with('T'));
            assert!(format_price(0.000123).starts_with('$'));
        }

        passed += 1;
    }

    assert_eq!(passed, 400);
    println!(
        "[QA-02] RWA Liquidity Box Plot & UI Formatters: {}/400 PASSED",
        passed
    );
}

#[tokio::test]
async fn qa_03_mcp_http_and_jsonrpc_bridge_95_scenarios() {
    let port = 18787u16;
    let sim = MarketSimulator::new();
    let reports: Vec<_> = sim
        .generate_rwa_snapshots()
        .into_iter()
        .map(|s| analyze_asset_liquidity(s.symbol, s.name, s.category, &s.quotes))
        .collect();

    let shared = Arc::new(RwLock::new(McpSharedState {
        z_threshold: 2.5,
        anomalies: vec![AnomalyEvent {
            id: 1,
            timestamp_utc: "2026-12-04T16:00:00Z".into(),
            symbol: "ONDO".into(),
            name: "Ondo Finance".into(),
            source: "CMC Spot".into(),
            price_usd: 1.52,
            volume_24h_usd: 520_000_000.0,
            welford_vol_z: 3.85,
            rolling_vol_z: 4.12,
            welford_price_z: 2.1,
            rolling_price_z: 2.4,
            max_abs_z: 4.12,
            volume_vs_mean_ratio: 1.62,
            trigger_reason: "Abnormal volume surge".into(),
        }],
        liquidity_reports: reports,
        ..Default::default()
    }));

    let server_state = Arc::clone(&shared);
    let server_handle = tokio::spawn(async move {
        let _ = run_local_mcp_bridge(port, server_state).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    let mut passed = 0usize;
    for i in 0..95 {
        let mut stream = TcpStream::connect(format!("127.0.0.1:{}", port))
            .await
            .expect("Failed to connect to local MCP bridge");

        let req = match i % 5 {
            0 => "GET /mcp/anomalies HTTP/1.1\r\nHost: localhost\r\n\r\n".to_string(),
            1 => "GET /mcp/liquidity HTTP/1.1\r\nHost: localhost\r\n\r\n".to_string(),
            2 => {
                let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
                format!(
                    "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                )
            }
            3 => {
                let body = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
                format!(
                    "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                )
            }
            _ => {
                let tool = if i % 2 == 0 {
                    "get_realtime_anomalies"
                } else {
                    "get_rwa_liquidity_risk"
                };
                let body = format!(
                    r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"{}"}}}}"#,
                    tool
                );
                format!(
                    "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                )
            }
        };

        stream.write_all(req.as_bytes()).await.unwrap();
        let mut resp_buf = Vec::new();
        stream.read_to_end(&mut resp_buf).await.unwrap();
        let resp_str = String::from_utf8_lossy(&resp_buf);
        assert!(resp_str.starts_with("HTTP/1.1 200 OK"));
        let body = resp_str.split("\r\n\r\n").nth(1).unwrap_or("");
        let parsed: Value = serde_json::from_str(body)
            .unwrap_or_else(|e| panic!("Scenario {} invalid JSON ({}): {}", i, e, body));

        match i % 5 {
            0 => assert_eq!(parsed["anomaly_count"].as_u64(), Some(1)),
            1 => assert!(parsed.as_array().map(|a| a.len() == 6).unwrap_or(false)),
            2 => assert_eq!(
                parsed["result"]["serverInfo"]["name"],
                "CMC Private Quant Terminal"
            ),
            3 => assert_eq!(parsed["result"]["tools"].as_array().unwrap().len(), 2),
            _ => assert!(parsed["result"]["content"][0]["text"].is_string()),
        }

        passed += 1;
    }

    server_handle.abort();
    assert_eq!(passed, 95);
    println!(
        "[QA-03] MCP HTTP & JSON-RPC 2.0 Bridge: {}/95 PASSED",
        passed
    );
}

/// Hits the real CMC Pro API with the key from `.env` / the environment and spends credits
/// (about 3 + 6 per run), so it is excluded from the default `cargo test`.
/// Run explicitly with: `cargo test --test qc_qa_suite -- --ignored qa_04`
#[tokio::test]
#[ignore = "live CMC API: needs CMC_API_KEY and network, consumes ~9 credits"]
async fn qa_04_live_cmc_api_5_scenarios() {
    let api_key = load_api_key_from_env_or_dotenv();
    assert!(
        !api_key.is_empty(),
        "CMC_API_KEY must be configured in .env or environment for Live QA test"
    );
    let client = CmcApiClient::new(api_key);

    // Scenario 1: Key Info & Quota
    let (key_info, ms_key) = client
        .fetch_key_info()
        .await
        .expect("Live CMC /v1/key/info failed");
    assert!(key_info.credit_limit_monthly > 0);
    assert!(key_info.rate_limit_minute > 0);
    println!(
        "[QA-04.1] Live CMC Key Info OK ({}ms): {}/{} monthly credits left",
        ms_key, key_info.credits_left_month, key_info.credit_limit_monthly
    );

    // Scenario 2: Live Spot + Multi-Chain v4 DEX ticks
    let (ticks, ms_ticks) = client
        .fetch_latest_ticks(12)
        .await
        .expect("Live CMC fetch_latest_ticks failed");
    assert!(ticks.len() >= 12, "Expected >=12 ticks, got {}", ticks.len());
    let has_spot = ticks.iter().any(|t| t.source == "CMC Spot");
    let has_dex = ticks.iter().any(|t| t.source.starts_with("DEX "));
    assert!(has_spot, "Missing live CMC Spot ticks");
    assert!(has_dex, "Missing live CMC v4 DEX ticks");
    println!(
        "[QA-04.2] Live CMC Spot+DEX Poll OK ({}ms): {} tickers received",
        ms_ticks,
        ticks.len()
    );

    // Scenario 3: Live CMC ticks ingested into Welford + Rolling Engine
    let mut trackers = Vec::new();
    for tick in &ticks {
        let mut tr = AssetAnomalyTracker::new(
            tick.symbol.clone(),
            tick.name.clone(),
            tick.source.clone(),
            20,
        );
        let pt = tr.ingest(
            1,
            tick.timestamp_utc.clone(),
            tick.price_usd,
            tick.volume_24h_usd,
            2.5,
        );
        assert!(pt.price_usd > 0.0 && pt.volume_24h_usd > 0.0 && pt.max_abs_z.is_finite());
        trackers.push(tr);
    }
    assert_eq!(trackers.len(), ticks.len());
    println!(
        "[QA-04.3] Live CMC -> Welford/Rolling Ingestion OK ({} trackers)",
        trackers.len()
    );

    // Scenario 4: Live Multi-Chain RWA + Cross-Chain Liquidity & Spread Box Plot
    let (snapshots, ms_liq) = client
        .fetch_live_liquidity_snapshots()
        .await
        .expect("Live CMC fetch_live_liquidity_snapshots failed");
    assert!(snapshots.len() >= 4, "Expected >=4 live RWA/benchmark assets");
    let mut reports = Vec::new();
    for s in snapshots {
        let rep = analyze_asset_liquidity(s.symbol, s.name, s.category, &s.quotes);
        assert!(rep.total_volume_24h > 0.0);
        if rep.market_count == 0 {
            // Only CMC residual/aggregate volume: concentration is not measurable.
            assert_eq!(rep.hhi.hhi_10000, 0.0);
            assert_eq!(rep.hhi.coverage_pct, 0.0);
        } else {
            assert!(rep.hhi.hhi_10000 > 0.0 && rep.hhi.hhi_10000 <= 10_000.0 + 1e-4);
            assert!(rep.hhi.coverage_pct > 0.0 && rep.hhi.coverage_pct <= 100.0 + 1e-9);
        }
        assert!(rep.spread.spread_bps >= 0.0 && rep.spread.spread_bps.is_finite());
        println!(
            "    -> LIVE {} ({} venues + {} residual): Vol={}, HHI={:.0} (coverage {:.0}%), Spread={:.1}bps, Risk={:.1}",
            rep.symbol,
            rep.market_count,
            rep.market_rows.iter().filter(|r| r.aggregate).count(),
            format_usd_compact(rep.total_volume_24h),
            rep.hhi.hhi_10000,
            rep.hhi.coverage_pct,
            rep.spread.spread_bps,
            rep.risk_score
        );
        for row in rep.market_rows.iter().filter(|r| !r.aggregate) {
            println!(
                "         {:<22} {:<16} {:>14} {:>+8.1} bps",
                row.exchange,
                row.pair,
                format_price(row.price_usd),
                row.vwap_dev_bps
            );
        }
        reports.push(rep);
    }
    println!(
        "[QA-04.4] Live CMC RWA/Cross-Chain Liquidity OK ({}ms, {} assets)",
        ms_liq,
        reports.len()
    );

    // Scenario 5: Live Liquidity Reports -> JSON Export Integrity
    let json = serde_json::to_string_pretty(&reports).expect("Serialize live reports failed");
    let parsed: Value = serde_json::from_str(&json).expect("Parse live reports failed");
    assert_eq!(parsed.as_array().unwrap().len(), reports.len());
    println!("[QA-04.5] Live CMC MCP/JSON Export Integrity OK (5/5 Live QA PASSED)");
}

struct MarketSimulator {
    tick_counter: u64,
}

impl MarketSimulator {
    fn new() -> Self {
        Self { tick_counter: 0 }
    }

    fn next_ticks(&mut self, force_spike_symbol: Option<&str>) -> Vec<MarketTick> {
        self.tick_counter += 1;
        let mut rng = rand::thread_rng();
        let specs = [
            ("BTC", "Bitcoin", "CMC Spot", 96_400.0, 38_500_000_000.0),
            ("ETH", "Ethereum", "CMC Spot", 3_420.0, 19_200_000_000.0),
            ("SOL", "Solana", "CMC Spot", 215.0, 5_800_000_000.0),
            ("ONDO", "Ondo Finance", "CMC Spot", 1.48, 320_000_000.0),
            ("PAXG", "PAX Gold", "CMC Spot", 2_685.0, 42_000_000.0),
            ("WETH/USDC", "Uniswap v3", "DEX uniswap-v3", 3_421.5, 940_000_000.0),
        ];
        specs
            .into_iter()
            .map(|(sym, name, src, bp, bv)| {
                let is_spike = force_spike_symbol.is_some_and(|s| s == sym);
                let price = if is_spike {
                    bp * 1.045
                } else {
                    bp * (1.0 + rng.gen_range(-0.002..0.002))
                };
                let vol = if is_spike {
                    bv * 1.75
                } else {
                    bv * (1.0 + rng.gen_range(-0.02..0.02))
                };
                MarketTick {
                    symbol: sym.into(),
                    name: name.into(),
                    source: src.into(),
                    price_usd: price,
                    volume_24h_usd: vol,
                    percent_change_1h: 0.2,
                    percent_change_24h: 1.1,
                    timestamp_utc: "2026-12-05T00:00:00Z".into(),
                    upstream_updated_at: None,
                }
            })
            .collect()
    }

    fn generate_rwa_snapshots(&self) -> Vec<AssetMarketsSnapshot> {
        let mut rng = rand::thread_rng();
        ["PAXG", "XAUT", "USDY", "OUSG", "BUIDL", "ONDO"]
            .into_iter()
            .map(|sym| {
                let base = if sym == "PAXG" || sym == "XAUT" {
                    2685.0
                } else {
                    1.05
                };
                let quotes: Vec<MarketQuote> = [
                    ("Binance", MarketType::Cex, 15_000_000.0),
                    ("Bybit", MarketType::Cex, 8_500_000.0),
                    ("OKX", MarketType::Cex, 6_200_000.0),
                    ("Kraken", MarketType::Cex, 4_100_000.0),
                    ("Uniswap v3", MarketType::Dex, 2_400_000.0),
                ]
                .into_iter()
                .map(|(ex, mt, vol)| MarketQuote {
                    exchange: ex.into(),
                    chain: if mt == MarketType::Dex { "Ethereum" } else { "CEX" }.into(),
                    pair: format!("{sym}/USDT"),
                    market_type: mt,
                    price_usd: base * (1.0 + rng.gen_range(-0.0015..0.0015)),
                    volume_24h_usd: vol * rng.gen_range(0.9..1.1),
                    aggregate: false,
                })
                .collect();
                AssetMarketsSnapshot {
                    symbol: sym.into(),
                    name: sym.into(),
                    category: "RWA".into(),
                    quotes,
                    timestamp_utc: "2026-12-05T00:00:00Z".into(),
                }
            })
            .collect()
    }
}
