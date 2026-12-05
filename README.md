# CMC Private Quant Terminal

A Windows desktop app (Rust, `eframe`/`egui`, `egui_plot`) that watches live CoinMarketCap spot and DEX data for unusual price and volume moves, compares tokenized-gold and other RWA prices across exchanges and DEX pools, and sends the alerts you define to Telegram, Discord or WhatsApp. Every number on screen comes from a live API call; there is no simulated data.

**Who it is for:** someone holding or trading a handful of coins and tokenized assets (PAXG, XAUT, ONDO, BTC, ETH, ...) who wants to be told when something moves abnormally or when one venue's price drifts away from the rest, without watching charts all day and without running out of API credits mid-month.

![Tab 01: live anomaly watchlist and synchronized charts](docs/screenshots/01_anomaly.png)
![Tab 02: cross-venue spread, concentration and box plot](docs/screenshots/02_liquidity.png)

▶️ Watch the Demo Video: https://youtu.be/OFwaGgc__rw

## Quick start
1. Get a CoinMarketCap API key (hackathon participants get the Startup tier; the Basic free plan also works, with slower polling).
2. Windows 10/11: download the release `.exe`, or build it with a recent stable Rust toolchain (`cargo build --release`; tested with 1.98).
3. Start the app, open **03 Alerts · MCP Hub**, paste the key and press **Apply**. It is stored in Windows Credential Manager, not in a file. (Alternatively put `CMC_API_KEY=...` in a `.env` next to the exe; see `.env.example`.)
4. Data appears within one poll. The interval stretches automatically to fit your monthly credit budget (shown in the sidebar).
5. Optional: add a Telegram bot token / Discord webhook / WhatsApp settings in Tab 03 and press **Test**, then add rules with the preset buttons (`+ 1h ±5%`, `+ Price Cross`, ...).

## How to read the screen
Hover a card title in the app (Tab 01 Z-score cards, Tab 02 HHI / spread / risk cards) for the same explanations.

- **Z-score (σ)**: how unusual the latest move is compared with the asset's own recent moves. ±2.5σ (default threshold) is rare; 0σ is typical. Separate scores for price returns and for changes in 24h volume.
- **Welford / Roll(20t) / MAD**: three baselines for the same Z-score: long-run (about one day), the last 20 samples, and a median-based version that ignores spikes. When they agree, the signal is robust.
- **Spread (bps)**: how far apart the same asset trades (1 bp = 0.01 %). The headline is the **CEX spread** between the five exchange books (what you would face when executing); "all venues" adds the DEX pools after dropping outliers. DEX pools often hold wrapped tokens (WBTC paired with other BTC wrappers) and can sit far off the CEX price, so their gap is shown separately as DEX premium/discount.
- **HHI**: how concentrated trading is across the venues the app can identify (0 = spread out, 10,000 = one venue). Marked "reference only" when identified venues cover less than half of CMC's total volume.
- **Risk score (0-100)**: combines spread, concentration and outlier venues; "Low / Watch / High" labels are thresholds on it, not advice.

> **Build with CMC: API Hackathon (Round 2) — Track: Markets and Trading Tools**
> A desktop screener and alert bot: it watches spot and DEX prices for return/volume anomalies, compares tokenized-gold and other RWA quotes across CEX and DEX venues, and pushes user-defined alerts to Telegram, Discord and WhatsApp, while pacing its own polling so a monthly CMC credit quota lasts until reset.
> CMC endpoints, live-call evidence and API notes: see [CoinMarketCap API Usage](#coinmarketcap-api-usage).

## Core Workspace Architecture (3-Workspace Navigation Rail + Top Live Telemetry Ribbon)

- **Top Live Telemetry Ribbon**: Displays live feed freshness (`Ns` / `Nm`), next auto-poll countdown (`MM:SS`, click to refresh immediately), cross-market breadth badge (`▲·▼·⚡`), messenger channel readiness (`TG·DC·WA`), round-trip latency (`ms`), and local MCP bridge bind status at a glance.

### 01 Live Anomaly Studio & Multi-Comparison Workspace
- **Pre-Attentive Watchlist & Market Briefing Banner**:
  - Top briefing banner features a **Market Breadth ratio bar** and an **inline Recent Anomalies ticker strip** that jumps straight to any flagged asset on click.
  - Each watchlist row includes a **24-tick inline mini sparkline (with anomaly pins)**, `1h %`, a **directional 2-tier dual signal meter (top Return Z · bottom Volume Z)**, directional regime badges (`🔥Breakout`, `▲Surge`, `💥Selloff`, `▼Drop`, `⚡Vol Burst`, `Calm`), and a **1.4s directional tick flash** on new prints.
- **3-Pane Synchronized Charts & Intuitive Views**:
  - `Individual 3-Pane / 2-Pane` (`Live Price + ±Zσ Volatility Band + ▲/▼/◆ Anomaly Pins + Gap Reset Lines + Custom Price Alert Lines` · `4-Channel Z-Score` · `24h Volume ±Zσ Band` with 1:1 X-axis & crosshair synchronization)
  - `Heatmap Tiles` (signed Z color intensity × `|Z|` breach border × inline sparkline grid)
  - `Multi-Z Compare` (`Dominant Z` · `Return Z` · `Volume Z` · `Live MAD Z`) · `Rel. Return (%)` · `Vol Ratio (x)`
  - `Quadrant Map` (`Volume Z × Return Z` with **6-tick Comet Trails**, volume-scaled bubbles, and 4-quadrant semantic watermarks) · `Single Zoom`
  - One-click jump (`Basis ... bps · HHI ... ↗`) from the inspector header directly to the matching asset in `02 Liquidity · Box Plot`.
- **Interval-Aware Statistical Engine**:
  - Uses log-returns for the price channel and **log-changes of 24h volume** for the volume channel. Because 24h volume is a rolling sum whose level drifts over the day, log-changes react immediately when volume surges and revert near zero afterward.
  - Both channels normalize by the upstream CMC `last_updated` sample interval (`x · √(60s / Δt)`), keeping baselines consistent even when the poll interval changes.
  - **Gap Discontinuity Detection**: If a sample gap exceeds 5× the usual cadence (minimum 180s) due to pausing, minimizing, or restarting, return/change Z-scores are skipped for that sample so multi-hour moves are not misread against 1-minute volatility.
  - **Winsorized Baseline Updates (±3.8σ)** prevent one-off spikes from polluting baselines, while 5 consecutive breaches in the same direction trigger a regime re-anchoring at the new level (preventing perpetual false alarms).
  - Long-run cumulative baselines apply exponential forgetting after 1,440 samples (~1 day at 60s cadence).
- **Your own watchlist**: type extra CMC symbols in Tab 03 (`Extra watchlist symbols`, e.g. `PAXG, XAUT, ONDO`); they are polled with the top 14 by market cap and can be used in custom alert rules.
- **Inline Anomaly Alert Builder**: Trigger scope (`All` / `Volume Only` / `Price Only` / `Both Spike`), minimum `|Z|`, minimum volume ratio, symbol filter, and cooldown.

### 02 Cross-Venue Liquidity & Multi-Dimensional Box Plot
- `Basis Box+Venues` · `By-Venue Basis` · `Share Stack` · `HHI×Spread Map` · `Selected Asset USD Dist.`, multi-asset filter chips, and full-width chart expansion.
- **Execution Price Bridge & Snapshot Deltas (`Δ`)**:
  - KPI cards display `Δ HHI`, `Δ Spread (bps)`, and `Δ Risk` badges versus the prior snapshot alongside a mini spread-history sparkline.
  - Features a visual `[Low Venue] ━━[Q1..Q3]━●VWAP━━▶ [High Venue]` **Execution Price Bridge**, **CEX vs DEX on-chain basis (bps)** badge, stablecoin **`$1.00` peg deviation (bps)** badge, and a two-way one-click jump (`Series ... ↗`) back to `01 Live Anomaly Studio`.
- **Cross-Venue CEX & On-Chain DEX Reconciliation**: Fetches CMC reference quotes, 5 global CEXs (Binance · Bybit · OKX · Kraken · Bitfinex), and multi-chain DEX pools concurrently via `tokio::join!`.
  - USDT-quoted books (Binance · Bybit · OKX) are **converted via live USDT/USD** before comparison (CMC USDT reference → median of Kraken/Bitfinex USD books → 1.00 par fallback), preventing USDT peg deviations from contaminating cross-venue spreads.
  - Quotes deviating from the reference price by more than 10% (CEX), 5% (deep DEX pools), or 3% (thin pools) are rejected as stale/bad ticks.
  - Unattributed CMC volume is displayed as an **Aggregate Estimate** (`Other Global CEXs`, etc.) in total volume, **but excluded from HHI, spread, and Box Plot math** because counting a residual bucket as a single exchange would artificially inflate concentration (e.g. misclassifying ETH around HHI≈3,000). HHI is a lower bound over identified venues; when identified coverage is below 50%, it is marked reference-only and excluded from alert triggers.
- **Inline Liquidity Alert Builder**: Combine `Outlier-Free Spread (bps) ≥`, `HHI ≥`, `Outlier Pools ≥`, and `Risk Score ≥` with `OR` / `AND` logic.

### 03 Alerts · MCP Hub
- **Custom Condition Alerts**: Define asset, metric, and threshold rules delivered to Telegram, Discord, and WhatsApp.
  - Metrics: `1h Change`, `24h Change`, `Tick-to-Tick Change`, `Change vs Ref Price` (e.g. vs entry price), `Last Price`, `Volume vs Avg (%)`, `24h Volume`, `Anomaly Z-Score`
  - Comparators: `At Least (≥)`, `At Most (≤)`, `Abs At Least (±)` — e.g. `BTC · 1h Change |val| ≥ 5%`, `ETH · Last Price ≤ $2,500`, `PAXG · Change vs Ref Price ≥ +10%`
  - Trigger modes: `Once on Cross` (re-arms only after leaving the condition) or `Repeat While Active` (every cooldown period)
  - Quick presets (`+ 1h ±5%` · `+ 24h ±10%` · `+ Vol 2x Avg` · `+ Price Cross`), live match preview, and **threshold proximity progress bar (`%` + remaining gap)** per rule (price and reference-price rules automatically overlay horizontal guide lines on Tab `01` price charts).
- **Messenger Integrations**: Telegram Bot (`sendMessage` HTML), Discord Webhook (Rich Embed), WhatsApp (`Meta Cloud API` template messages / `CallMeBot · Custom Webhook`).
  - Meta only delivers business-initiated messages outside the 24h customer-service window via **approved templates**. Provide a template name with one `{{1}}` body variable.
  - Retries once only on transient failures (network errors, 5xx, 429) while honoring `retry_after` on 429; permanent 4xx errors (bad token or `chat_id`) fail immediately.
  - Strips request URLs and redacts tokens/webhook secrets from delivery error messages before writing to memory or SQLite, and scrubs legacy log entries on startup.
- **CMC Credit Budget**: Uses the user-configured interval (60s–1h) as a floor and **automatically stretches polling intervals** using `/v1/key/info` remaining credits and reset timestamp so monthly quota lasts until reset. Tracks actual credit burn via `status.credit_count` (~3 credits per anomaly poll, ~6 credits per liquidity refresh) and pauses automatic polling once credits reach the reserve floor (1% of monthly limit, min 50).
  - Reference: On the Basic plan (15,000 credits/month), a fixed 15s interval would exhaust the entire month in ~20 hours.
- **Local MCP Bridge** `127.0.0.1:8787`: `GET /mcp/anomalies`, `GET /mcp/liquidity`, `POST /mcp` (JSON-RPC 2.0 with batch support; `GET /mcp` returns 405), `symbol` and `min_abs_z` filters, and strict local `Host` validation.

## CoinMarketCap API Usage

All CMC calls go through `CmcApiClient` in [`src/data/cmc_client.rs`](src/data/cmc_client.rs), which sends `X-CMC_PRO_API_KEY`, retries only network errors / 5xx / 429, and sums `status.credit_count` from every response so the credit budget uses what CMC actually charged.

| Endpoint | Used for | Where | Credits seen |
|---|---|---|---|
| `GET /v1/key/info` | Monthly credit limit, credits left, reset time → polling interval stretch and reserve stop ([`credit_budget.rs`](src/data/credit_budget.rs)) | `fetch_key_info` | 0 |
| `GET /v1/cryptocurrency/listings/latest?limit=N&convert=USD` | Watchlist spot prices, 24h volume and 1h/24h change for the anomaly engine (Tab 01) | `fetch_latest_ticks_with_diagnostics` | 1 |
| `GET /v1/cryptocurrency/quotes/latest?symbol=<your list>&convert=USD&skip_invalid=true` | Extra watchlist symbols you type in Tab 03 (e.g. `PAXG, XAUT, ONDO`), tracked in Tab 01 next to the top 14; unknown symbols are skipped and reported | `fetch_latest_ticks_with_extras` | 1 per 100 symbols |
| `GET /v1/cryptocurrency/quotes/latest?symbol=PAXG,XAUT,ONDO,USDY,ETH,BTC,SOL,USDC,USDT&convert=USD` | Reference price and total volume per asset for the liquidity tab; USDT row is the USDT→USD conversion rate | `fetch_live_liquidity_with_diagnostics` | 1 |
| `GET /v1/global-metrics/quotes/latest?convert=USD` | Whole-market context in the Tab 01 banner: total market cap and its 24h change, BTC/ETH dominance, stablecoin market cap | `fetch_global_metrics` (hourly) | 1 |
| `GET /v4/dex/spot-pairs/latest?dex_slug=…&network_slug=…` | DEX pools on Uniswap v3 (Ethereum, Arbitrum) and Raydium (Solana): DEX anomaly rows and on-chain venues | `fetch_dex_pools` | 1 per call |
| `GET /v4/dex/spot-pairs/latest?dex_slug=uniswap-v3&network_slug=ethereum&base_asset_symbol=PAXG` (and `ONDO`) | Targeted RWA pools for the cross-venue comparison | `fetch_targeted_asset_dex_pools` | 1 per call |

One anomaly poll costs about 3 credits (listings + 2 DEX calls; 4 with a watchlist) and one liquidity refresh about 6 (quotes + 5 DEX calls). CEX books from Binance, Bybit, OKX, Kraken and Bitfinex come from their own public APIs (no CMC credits) and are compared against the CMC reference price.

### Live-call evidence
Captured on 2026-12-05 with a real key (the key itself is not in the repository or in these files):
- [`docs/api-evidence/qa_04_live_run.txt`](docs/api-evidence/qa_04_live_run.txt) — output of `cargo test --test qc_qa_suite -- --ignored qa_04 --nocapture`: key info, spot + DEX poll (18 tickers), ingestion into the Z-score engine, and a cross-venue liquidity report for 8 assets with every venue quote.
- [`docs/api-evidence/cmc_quotes_latest_PAXG.json`](docs/api-evidence/cmc_quotes_latest_PAXG.json) — trimmed `/v1/cryptocurrency/quotes/latest` response.
- [`docs/api-evidence/cmc_dex_spot_pairs_PAXG.json`](docs/api-evidence/cmc_dex_spot_pairs_PAXG.json) — trimmed `/v4/dex/spot-pairs/latest` response with the observations below.
- [`docs/api-evidence/cmc_dex_spot_pairs_without_dex_slug_400.json`](docs/api-evidence/cmc_dex_spot_pairs_without_dex_slug_400.json) — the 400 returned without `dex_slug`.

### What the API made possible
- One key covers both centralized spot data and on-chain DEX pools, so a CEX-vs-DEX basis for tokenized gold (PAXG, XAUT) and other RWAs comes from a single provider plus free exchange tickers.
- `status.credit_count` on every response and `/v1/key/info` (free) let the app measure its real burn and stretch the polling interval so a 15,000-credit month does not run out early. A fixed 15 s interval would use the whole month in about 20 hours.
- `last_updated` on each quote lets the anomaly engine normalize returns by the real sample interval instead of the poll timer.

### Where the API got in the way
- **Targeted DEX queries need `dex_slug`.** `base_asset_symbol=PAXG` with only `network_slug` returns `400 "Please provide either a dex id or dex slug."` The first version swallowed that error, so the RWA DEX lookups never returned anything until the slug was added.
- **Percent units differ between endpoints.** `/v4/dex/spot-pairs/latest` `percent_change_price_*` are fractions (median `0.0238` across liquid PAXG pools) while `/v1/cryptocurrency/quotes/latest` `percent_change_24h` was `2.68` (already percent) in the same minute. The client multiplies DEX values by 100.
- **`limit` is not applied to the targeted DEX query.** `limit=2` with `base_asset_symbol=PAXG` returned 57 pools, 13 of them with no price; the client filters out pools without price or volume.
- **Venue coverage is thin.** The exchanges the app can identify (5 CEX books + the DEX pools it queries) explain only about 12–21% of the CMC 24h volume for most assets (6% for USDC in the run above). The remainder is shown as an aggregate estimate and excluded from HHI, so concentration is marked "reference only" when coverage is below 50%. A per-exchange volume breakdown would close this gap, but `/v2/cryptocurrency/market-pairs/latest` answers `1006 "Your API Key subscription plan doesn't support this endpoint."` on the Basic plan (checked 2026-12-05), so the app does not use it.
- **Near-simultaneous identical DEX requests are cached.** A second identical DEX call sent right after the first comes back from cache with `credit_count: 0`, so credit accounting has to read `status.credit_count` instead of counting requests.

## Security & Persistence
- Messenger tokens/webhooks and the CMC API key are stored in **Windows Credential Manager** and never written to `terminal_settings.json`.
- On first launch, `CMC_API_KEY` in `.env` is migrated to Credential Manager. **Because `.env` is plaintext and this folder may sync via OneDrive**, removing the key line from `.env` afterward is recommended (the app displays a notice on startup and never deletes user files).
- Streaming statistics, anomaly events, liquidity snapshots, and delivery logs are persisted asynchronously to `%LOCALAPPDATA%\CMCPrivateQuantTerminal\quant_terminal.db` (SQLite WAL) for instant warm-start on relaunch. Trackers unseen for over 6 hours are pruned, capped at 64 active trackers.

## Responsive Window Layout
- Every workspace fits cleanly within the viewport from the minimum window size (1140×720) up to 2560px ultra-wide and portrait monitors. Narrow rows wrap chips, buttons, and sliders automatically, segmented controls collapse into dropdowns when space is tight, two-column cards stack vertically, and short windows scroll vertically.
- `ui::layout_tests` in `cargo test` renders all three tabs across multiple widths in both themes to verify zero horizontal overflow.
- Unhandled panics or eframe startup errors are logged to `%LOCALAPPDATA%\CMCPrivateQuantTerminal\crash.log` (release builds run without a console window).

## Keyboard Shortcuts
- `1` / `2` / `3`: Switch workspace
- `Space`: Pause / resume live stream
- `R`: Refresh current workspace immediately (consumes credits)
- `T`: Toggle Ice-Azure Light ↔ Deep Sapphire Dark theme
- `↑` / `↓`: Step through watchlist assets (following active filter/sort) or liquidity assets

## Build & Test
```powershell
# Release build (target\release\cmc_private_quant_terminal.exe)
cargo build --release
Copy-Item target\release\cmc_private_quant_terminal.exe "target\release\CMC Private Quant Terminal.exe"

# Run test suite (live network CMC test excluded by default)
cargo test

# Live CMC integration test (requires CMC_API_KEY, uses ~9 credits)
cargo test --test qc_qa_suite -- --ignored qa_04
```

## Data, privacy and messengers
- The app talks to `pro-api.coinmarketcap.com`, the public ticker APIs of Binance, Bybit, OKX, Kraken and Bitfinex, and only the messenger services you configure (Telegram, Discord, Meta WhatsApp Cloud API or CallMeBot). It sends no analytics or telemetry.
- Alert texts, chat IDs, webhook URLs and phone numbers you enter are sent to those messenger providers, which may process them outside your country. CallMeBot receives the phone number and its API key in the request URL.
- The local MCP bridge listens on `127.0.0.1:8787` only. Do not expose it to other machines: it would redistribute CoinMarketCap data, which the CMC API terms restrict.

## Disclaimer
This software shows market data for information only. It is not investment, legal or tax advice and does not recommend buying or selling any asset. Data comes from CoinMarketCap and exchange APIs and may be delayed, incomplete or wrong; anomaly scores, spreads and risk labels are statistical indicators, not predictions. "CMC" and "CoinMarketCap" are trademarks of their owner; this project is an independent hackathon entry and is not affiliated with, endorsed by or sponsored by CoinMarketCap or any exchange. Exchange names are used only to label their public price data.

## License
Apache License 2.0, see [LICENSE](LICENSE). The release executable includes third-party crates and the egui default fonts; their licenses are listed in [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt) (regenerate with `python tools/gen_third_party_licenses.py`). Ship that file next to the `.exe`.
