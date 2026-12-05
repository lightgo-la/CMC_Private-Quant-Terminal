use crate::data::models::{AssetMarketsSnapshot, MarketTick};
use crate::stats::liquidity::{MarketQuote, MarketType};
use chrono::Utc;
use rand::Rng;

#[derive(Debug, Clone)]
struct SimAsset {
    symbol: String,
    name: String,
    source: String,
    base_price: f64,
    current_price: f64,
    base_volume: f64,
    current_volume: f64,
    vol_noise: f64,
    price_noise: f64,
    forced_spike_count: u32,
}

pub struct MarketSimulator {
    assets: Vec<SimAsset>,
    tick_counter: u64,
}

impl Default for MarketSimulator {
    fn default() -> Self {
        Self::new()
    }
}

impl MarketSimulator {
    pub fn new() -> Self {
        let assets = vec![
            SimAsset {
                symbol: "BTC".into(),
                name: "Bitcoin".into(),
                source: "CMC Spot".into(),
                base_price: 96_400.0,
                current_price: 96_400.0,
                base_volume: 38_500_000_000.0,
                current_volume: 38_500_000_000.0,
                vol_noise: 0.025,
                price_noise: 0.0025,
                forced_spike_count: 0,
            },
            SimAsset {
                symbol: "ETH".into(),
                name: "Ethereum".into(),
                source: "CMC Spot".into(),
                base_price: 3_420.0,
                current_price: 3_420.0,
                base_volume: 19_200_000_000.0,
                current_volume: 19_200_000_000.0,
                vol_noise: 0.03,
                price_noise: 0.003,
                forced_spike_count: 0,
            },
            SimAsset {
                symbol: "SOL".into(),
                name: "Solana".into(),
                source: "CMC Spot".into(),
                base_price: 215.0,
                current_price: 215.0,
                base_volume: 5_800_000_000.0,
                current_volume: 5_800_000_000.0,
                vol_noise: 0.04,
                price_noise: 0.004,
                forced_spike_count: 0,
            },
            SimAsset {
                symbol: "ONDO".into(),
                name: "Ondo Finance (RWA)".into(),
                source: "CMC Spot".into(),
                base_price: 1.48,
                current_price: 1.48,
                base_volume: 320_000_000.0,
                current_volume: 320_000_000.0,
                vol_noise: 0.045,
                price_noise: 0.0045,
                forced_spike_count: 0,
            },
            SimAsset {
                symbol: "PAXG".into(),
                name: "PAX Gold (RWA)".into(),
                source: "CMC Spot".into(),
                base_price: 2_685.0,
                current_price: 2_685.0,
                base_volume: 42_000_000.0,
                current_volume: 42_000_000.0,
                vol_noise: 0.035,
                price_noise: 0.0012,
                forced_spike_count: 0,
            },
            SimAsset {
                symbol: "WETH/USDC".into(),
                name: "Uniswap v3 Pair".into(),
                source: "CMC DEX (Uniswap v3)".into(),
                base_price: 3_421.5,
                current_price: 3_421.5,
                base_volume: 940_000_000.0,
                current_volume: 940_000_000.0,
                vol_noise: 0.05,
                price_noise: 0.0035,
                forced_spike_count: 0,
            },
            SimAsset {
                symbol: "SOL/USDC".into(),
                name: "Raydium DEX Pair".into(),
                source: "CMC DEX (Raydium)".into(),
                base_price: 215.2,
                current_price: 215.2,
                base_volume: 610_000_000.0,
                current_volume: 610_000_000.0,
                vol_noise: 0.055,
                price_noise: 0.0045,
                forced_spike_count: 0,
            },
            SimAsset {
                symbol: "PENDLE/WETH".into(),
                name: "Arbitrum DEX Pair".into(),
                source: "CMC DEX (Camelot)".into(),
                base_price: 5.42,
                current_price: 5.42,
                base_volume: 85_000_000.0,
                current_volume: 85_000_000.0,
                vol_noise: 0.05,
                price_noise: 0.005,
                forced_spike_count: 0,
            },
        ];

        Self {
            assets,
            tick_counter: 0,
        }
    }

    pub fn next_ticks(&mut self, force_spike_symbol: Option<&str>) -> Vec<MarketTick> {
        self.tick_counter += 1;
        let now = Utc::now().to_rfc3339();
        let mut rng = rand::thread_rng();
        let mut ticks = Vec::with_capacity(self.assets.len());

        for asset in &mut self.assets {
            let is_forced = force_spike_symbol
                .is_some_and(|s| s.eq_ignore_ascii_case(&asset.symbol));

            let organic_spike = self.tick_counter > 10 && rng.gen_bool(0.025);

            let p_rand: f64 = rng.gen_range(-1.0..1.0);
            let v_rand: f64 = rng.gen_range(-1.0..1.0);
            let revert_p = (asset.base_price - asset.current_price) * 0.14;
            let revert_v = (asset.base_volume - asset.current_volume) * 0.28;

            let mut next_price =
                asset.current_price + revert_p + asset.base_price * asset.price_noise * p_rand;
            let mut next_vol =
                asset.current_volume + revert_v + asset.base_volume * asset.vol_noise * v_rand;

            if is_forced {
                // Escalates amplitude across consecutive forced spikes so variance expansion
                // never masks interactive spike tests even at higher sigma thresholds.
                asset.forced_spike_count = asset.forced_spike_count.saturating_add(1);
                let escalation = 1.0 + (asset.forced_spike_count.min(8) as f64) * 0.32;
                let vol_mult = rng.gen_range(1.45..1.75) * escalation;
                let sign = if asset.forced_spike_count % 2 == 1 {
                    1.0
                } else {
                    -1.0
                };
                let price_shock = sign * rng.gen_range(0.026..0.048) * escalation.sqrt();
                next_vol = asset.base_volume * vol_mult;
                next_price = asset.base_price * (1.0 + price_shock);
            } else if organic_spike {
                let vol_mult = rng.gen_range(1.18..1.32);
                let price_dir = if rng.gen_bool(0.5) { 1.0 } else { -1.0 };
                next_vol = asset.base_volume * vol_mult;
                next_price = asset.current_price * (1.0 + price_dir * rng.gen_range(0.012..0.025));
            }

            asset.current_price = next_price.max(0.0001);
            asset.current_volume = next_vol.max(10_000.0);

            let pct_1h = ((asset.current_price - asset.base_price) / asset.base_price) * 100.0;
            let pct_24h = pct_1h * 1.8 + rng.gen_range(-0.6..0.6);

            ticks.push(MarketTick {
                symbol: asset.symbol.clone(),
                name: asset.name.clone(),
                source: asset.source.clone(),
                price_usd: asset.current_price,
                volume_24h_usd: asset.current_volume,
                percent_change_1h: pct_1h,
                percent_change_24h: pct_24h,
                timestamp_utc: now.clone(),
                upstream_updated_at: None,
            });
        }

        ticks
    }

    pub fn generate_rwa_snapshots(&self) -> Vec<AssetMarketsSnapshot> {
        let now = Utc::now().to_rfc3339();
        let mut rng = rand::thread_rng();

        let jitter = |base: f64, bps: f64, rng: &mut rand::rngs::ThreadRng| -> f64 {
            let delta = rng.gen_range(-bps..bps) / 10_000.0;
            base * (1.0 + delta)
        };
        let vol_jitter = |base: f64, rng: &mut rand::rngs::ThreadRng| -> f64 {
            base * rng.gen_range(0.88..1.14)
        };

        vec![
            AssetMarketsSnapshot {
                symbol: "PAXG".into(),
                name: "PAX Gold (토큰화 금)".into(),
                category: "RWA · Tokenized Gold".into(),
                timestamp_utc: now.clone(),
                quotes: vec![
                    MarketQuote {
                        exchange: "Binance".into(),
                        chain: "CEX".into(),
                        pair: "PAXG/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2685.20, 4.0, &mut rng),
                        volume_24h_usd: vol_jitter(16_500_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Coinbase".into(),
                        chain: "CEX".into(),
                        pair: "PAXG/USD".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2685.90, 5.0, &mut rng),
                        volume_24h_usd: vol_jitter(8_900_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Kraken".into(),
                        chain: "CEX".into(),
                        pair: "PAXG/USD".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2684.60, 6.0, &mut rng),
                        volume_24h_usd: vol_jitter(6_400_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Bybit".into(),
                        chain: "CEX".into(),
                        pair: "PAXG/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2686.10, 6.0, &mut rng),
                        volume_24h_usd: vol_jitter(5_300_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Uniswap v3".into(),
                        chain: "Ethereum".into(),
                        pair: "PAXG/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(2687.40, 8.0, &mut rng),
                        volume_24h_usd: vol_jitter(4_100_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Curve Finance".into(),
                        chain: "Ethereum".into(),
                        pair: "PAXG/WETH".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(2683.80, 9.0, &mut rng),
                        volume_24h_usd: vol_jitter(2_750_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "OKX".into(),
                        chain: "CEX".into(),
                        pair: "PAXG/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2685.50, 5.0, &mut rng),
                        volume_24h_usd: vol_jitter(3_800_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Camelot DEX".into(),
                        chain: "Arbitrum".into(),
                        pair: "PAXG/USDC.e".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(2697.80, 12.0, &mut rng),
                        volume_24h_usd: vol_jitter(620_000.0, &mut rng),
                    },
                ],
            },
            AssetMarketsSnapshot {
                symbol: "XAUT".into(),
                name: "Tether Gold (토큰화 금)".into(),
                category: "RWA · Tokenized Gold".into(),
                timestamp_utc: now.clone(),
                quotes: vec![
                    MarketQuote {
                        exchange: "OKX".into(),
                        chain: "CEX".into(),
                        pair: "XAUT/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2684.80, 5.0, &mut rng),
                        volume_24h_usd: vol_jitter(11_800_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Bitfinex".into(),
                        chain: "CEX".into(),
                        pair: "XAUT/USD".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2685.40, 6.0, &mut rng),
                        volume_24h_usd: vol_jitter(9_200_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Bybit".into(),
                        chain: "CEX".into(),
                        pair: "XAUT/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2687.20, 8.0, &mut rng),
                        volume_24h_usd: vol_jitter(4_500_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Uniswap v3".into(),
                        chain: "Ethereum".into(),
                        pair: "XAUT/USDT".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(2681.90, 10.0, &mut rng),
                        volume_24h_usd: vol_jitter(2_100_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Gate.io".into(),
                        chain: "CEX".into(),
                        pair: "XAUT/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(2691.50, 12.0, &mut rng),
                        volume_24h_usd: vol_jitter(1_450_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "QuickSwap".into(),
                        chain: "Polygon".into(),
                        pair: "XAUT/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(2670.40, 15.0, &mut rng),
                        volume_24h_usd: vol_jitter(390_000.0, &mut rng),
                    },
                ],
            },
            AssetMarketsSnapshot {
                symbol: "USDY".into(),
                name: "Ondo US Dollar Yield (토큰화 국채)".into(),
                category: "RWA · Tokenized Treasury".into(),
                timestamp_utc: now.clone(),
                quotes: vec![
                    MarketQuote {
                        exchange: "Bybit".into(),
                        chain: "CEX".into(),
                        pair: "USDY/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(1.0685, 6.0, &mut rng),
                        volume_24h_usd: vol_jitter(8_400_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Orca Whirlpool".into(),
                        chain: "Solana".into(),
                        pair: "USDY/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.0692, 9.0, &mut rng),
                        volume_24h_usd: vol_jitter(5_100_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Uniswap v3".into(),
                        chain: "Ethereum".into(),
                        pair: "USDY/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.0678, 8.0, &mut rng),
                        volume_24h_usd: vol_jitter(3_200_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Merchant Moe".into(),
                        chain: "Mantle".into(),
                        pair: "USDY/USDT".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.0715, 14.0, &mut rng),
                        volume_24h_usd: vol_jitter(1_950_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Cetus DEX".into(),
                        chain: "Sui".into(),
                        pair: "USDY/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.0654, 15.0, &mut rng),
                        volume_24h_usd: vol_jitter(1_100_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Ondo Primary".into(),
                        chain: "Ethereum".into(),
                        pair: "USDY/USD (Mint/Redeem)".into(),
                        market_type: MarketType::RwaPrimary,
                        price_usd: jitter(1.0684, 2.0, &mut rng),
                        volume_24h_usd: vol_jitter(2_600_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Raydium".into(),
                        chain: "Solana".into(),
                        pair: "USDY/USDT".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.0758, 12.0, &mut rng),
                        volume_24h_usd: vol_jitter(340_000.0, &mut rng),
                    },
                ],
            },
            AssetMarketsSnapshot {
                symbol: "OUSG".into(),
                name: "Ondo Short-Term US Gov (토큰화 단기채)".into(),
                category: "RWA · Tokenized Treasury".into(),
                timestamp_utc: now.clone(),
                quotes: vec![
                    MarketQuote {
                        exchange: "Ondo Instant Mint".into(),
                        chain: "Ethereum".into(),
                        pair: "OUSG/USDC".into(),
                        market_type: MarketType::RwaPrimary,
                        price_usd: jitter(108.42, 3.0, &mut rng),
                        volume_24h_usd: vol_jitter(14_200_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Curve RWA Pool".into(),
                        chain: "Ethereum".into(),
                        pair: "OUSG/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(108.68, 14.0, &mut rng),
                        volume_24h_usd: vol_jitter(2_100_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Flux Finance OTC".into(),
                        chain: "Ethereum".into(),
                        pair: "OUSG/DAI".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(107.95, 18.0, &mut rng),
                        volume_24h_usd: vol_jitter(980_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Uniswap v3".into(),
                        chain: "Polygon".into(),
                        pair: "OUSG/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(109.35, 22.0, &mut rng),
                        volume_24h_usd: vol_jitter(410_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Orca".into(),
                        chain: "Solana".into(),
                        pair: "OUSG/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(107.48, 25.0, &mut rng),
                        volume_24h_usd: vol_jitter(260_000.0, &mut rng),
                    },
                ],
            },
            AssetMarketsSnapshot {
                symbol: "BUIDL".into(),
                name: "BlackRock BUIDL (토큰화 머니마켓)".into(),
                category: "RWA · Tokenized Treasury".into(),
                timestamp_utc: now.clone(),
                quotes: vec![
                    MarketQuote {
                        exchange: "Securitize / Circle".into(),
                        chain: "Ethereum".into(),
                        pair: "BUIDL/USDC".into(),
                        market_type: MarketType::RwaPrimary,
                        price_usd: jitter(1.0000, 1.0, &mut rng),
                        volume_24h_usd: vol_jitter(24_500_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Securitize Bridge".into(),
                        chain: "Arbitrum".into(),
                        pair: "BUIDL/USDC".into(),
                        market_type: MarketType::RwaPrimary,
                        price_usd: jitter(1.0004, 4.0, &mut rng),
                        volume_24h_usd: vol_jitter(3_400_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Securitize Bridge".into(),
                        chain: "Avalanche".into(),
                        pair: "BUIDL/USDC".into(),
                        market_type: MarketType::RwaPrimary,
                        price_usd: jitter(0.9994, 5.0, &mut rng),
                        volume_24h_usd: vol_jitter(1_800_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Curve Institutional".into(),
                        chain: "Optimism".into(),
                        pair: "BUIDL/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.0038, 12.0, &mut rng),
                        volume_24h_usd: vol_jitter(650_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Uniswap v3".into(),
                        chain: "Polygon".into(),
                        pair: "BUIDL/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(0.9962, 14.0, &mut rng),
                        volume_24h_usd: vol_jitter(420_000.0, &mut rng),
                    },
                ],
            },
            AssetMarketsSnapshot {
                symbol: "ONDO".into(),
                name: "Ondo Governance Token".into(),
                category: "RWA · Governance".into(),
                timestamp_utc: now,
                quotes: vec![
                    MarketQuote {
                        exchange: "Bybit".into(),
                        chain: "CEX".into(),
                        pair: "ONDO/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(1.482, 7.0, &mut rng),
                        volume_24h_usd: vol_jitter(68_000_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Coinbase".into(),
                        chain: "CEX".into(),
                        pair: "ONDO/USD".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(1.484, 7.0, &mut rng),
                        volume_24h_usd: vol_jitter(59_000_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Upbit".into(),
                        chain: "CEX".into(),
                        pair: "ONDO/KRW".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(1.498, 10.0, &mut rng),
                        volume_24h_usd: vol_jitter(54_000_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "OKX".into(),
                        chain: "CEX".into(),
                        pair: "ONDO/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(1.481, 6.0, &mut rng),
                        volume_24h_usd: vol_jitter(45_000_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Gate.io".into(),
                        chain: "CEX".into(),
                        pair: "ONDO/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(1.480, 8.0, &mut rng),
                        volume_24h_usd: vol_jitter(32_000_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Uniswap v3".into(),
                        chain: "Ethereum".into(),
                        pair: "ONDO/WETH".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.479, 10.0, &mut rng),
                        volume_24h_usd: vol_jitter(24_000_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "KuCoin".into(),
                        chain: "CEX".into(),
                        pair: "ONDO/USDT".into(),
                        market_type: MarketType::Cex,
                        price_usd: jitter(1.483, 8.0, &mut rng),
                        volume_24h_usd: vol_jitter(21_000_000.0, &mut rng),
                    },
                    MarketQuote {
                        exchange: "Aerodrome".into(),
                        chain: "Base".into(),
                        pair: "ONDO/USDC".into(),
                        market_type: MarketType::Dex,
                        price_usd: jitter(1.476, 12.0, &mut rng),
                        volume_24h_usd: vol_jitter(11_500_000.0, &mut rng),
                    },
                ],
            },
        ]
    }
}
