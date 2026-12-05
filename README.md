# CMC Private Quant Terminal

Rust + `eframe`/`egui` + `egui_extras` + `egui_plot` 기반의 **순수 실시간 CMC Live 전용(시뮬레이션 없음)** 프라이빗 뱅킹급 **사파이어 아이스 블루(Sapphire Ice-Azure Blue)** 다중 비교 퀀트 분석 및 멀티채널 알림 터미널입니다.

## 핵심 워크스페이스 구성 (좌측 3-워크스페이스 네비게이션)

### 01 실시간 이상치 탐지 & 한 차트 다중 비교 스튜디오
- **단일 차트 내 다중 종목·지표 비교**: `개별 듀얼` · `다중 Z-Score 비교(지배/수익률/거래량/MAD)` · `상대 수익률(%) 비교` · `거래량 배수(x) 비교` · `전 종목 4분면 맵(거래량Z × 수익률Z)` · `단일 확대` 모드를 지원하며, 프리셋(`이상치 Top 4`, `메이저 Top 4`, `Spot vs DEX`) 및 개별 종목 칩 클릭으로 한 차트 안에서 자유롭게 비교할 수 있습니다.
- **추세 중립 로그수익률 & 윈저라이징($\pm 3.8\sigma$) 분산 보호**: 가격 채널은 원시 가격 대신 로그수익률($\ln(P_t/P_{t-1})$ bps)을, 거래량 채널은 $\ln(\text{Volume})$을 적용하며 극단 스파이크 유입 시 기준선 오염(Variance Masking)을 차단합니다.
- **인라인 멀티채널 조건부 알림 빌더**: 발동 범위(`전체` / `거래량만` / `가격만` / `동시 급변`), 최소 `|Z|`, 최소 거래량 배수, 종목 필터, 중복 방지 쿨다운(전송 실패 시 자동 재시도 및 쿨다운 해제)을 지원합니다.

### 02 실시간 유동성 · 다차원 비교 Box Plot
- **단일 차트 내 5종 유동성·거래소 비교 모드**: `괴리 Box + 개별 거래소 점 오버레이` · `거래소별 괴리 막대 비교(Binance·Bybit·OKX·Kraken·Bitfinex·DEX)` · `자산별 점유율 구조 스택 비교` · `HHI × 스프레드 리스크 맵` · `선택 자산 USD 체결가 비교` 및 자산 필터(`전체`/`RWA만`/`메이저·페그만`)·차트 전체폭 확대를 지원합니다.
- **실시간 개별 거래소·온체인 DEX 병렬 교차 검증**: CMC 기준 시세와 5대 글로벌 CEX 및 멀티체인·종목별 DEX 풀을 `tokio::join!`으로 동시 수집하고, 미매칭 잔여 CEX/DEX 거래량을 무손실 보정합니다.
- **인라인 유동성 알림 빌더**: `스프레드(bps) ≥`, `HHI 집중도 ≥`, `Box Plot 이상치 거래소 수 ≥`, `종합 리스크 점수 ≥` 조건을 `OR` / `AND` 논리로 조합해 **Telegram · Discord · WhatsApp**으로 실시간 감시합니다.

### 03 알림 · MCP 센터 & 보안/영속성 (OS 암호화 금고 + SQLite 웜스타트)
- **OS 암호화 시크릿 보관 & 로컬 SQLite WAL 영속화**: API 키·메신저 토큰/웹훅은 평문 JSON 저장을 차단하고 **Windows 자격 증명 관리자**에 암호화 보관하며, 시계열 통계·이상치·유동성 리포트·발송 로그는 `%LOCALAPPDATA%\CMCPrivateQuantTerminal\quant_terminal.db`에 비블로킹 저장되어 재실행 시 즉시 **웜스타트(Zero Cold-Start)**됩니다.
- **메신저 알림 연동**: Telegram Bot(`sendMessage` HTML), Discord Webhook(리치 Embed 카드), WhatsApp(`Meta Cloud API` 및 `CallMeBot / 커스텀 웹훅`) 1클릭 단독 테스트 및 실시간 발송 로그를 제공합니다.
- **로컬 MCP 브릿지 & CMC API 관리**: `127.0.0.1:8787` REST/JSON-RPC 2.0 엔드포인트(`symbol`, `min_abs_z` 파라미터 필터링 및 로컬 `Host` 보안 검증 포함), 크레딧 3분 쓰로틀링 및 폴링 보호 가드.

## 키보드 단축키
- `1` / `2` / `3`: 워크스페이스 전환
- `Space`: 실시간 스트림 일시정지 / 재개
- `R`: 현재 화면 즉시 새로고침
- `↑` / `↓`: 정렬·필터 순서 기준 종목 또는 비교 자산 이동

## 실행 및 테스트
```powershell
# 최적화된 릴리즈 실행 파일
.\target\release\"CMC Private Quant Terminal.exe"

# 전체 테스트 (단위 25 + QC 10,000 + QA 1,000)
cargo test -- --nocapture
```
