pub mod anomaly_tab;
pub mod app;
pub mod custom_alerts;
pub mod liquidity_tab;
pub mod mcp_settings_tab;
pub mod theme;

use chrono::{DateTime, Utc};

/// Formats large USD values cleanly (e.g. $38.50B, $420.1M, $620.0K, $1,234.56).
pub fn format_usd_compact(val: f64) -> String {
    if !val.is_finite() {
        return "$0.00".into();
    }
    let abs = val.abs();
    if abs >= 1_000_000_000_000.0 {
        format!("${:.2}T", val / 1_000_000_000_000.0)
    } else if abs >= 1_000_000_000.0 {
        format!("${:.2}B", val / 1_000_000_000.0)
    } else if abs >= 1_000_000.0 {
        format!("${:.2}M", val / 1_000_000.0)
    } else if abs >= 1_000.0 {
        format!("${:.1}K", val / 1_000.0)
    } else {
        format!("${:.2}", val)
    }
}

/// Formats price with adaptive decimal places depending on magnitude.
pub fn format_price(price: f64) -> String {
    if !price.is_finite() {
        return "$0.00".into();
    }
    let abs = price.abs();
    if abs >= 1000.0 {
        format!("${:.2}", price)
    } else if abs >= 10.0 {
        format!("${:.3}", price)
    } else if abs >= 0.1 {
        format!("${:.4}", price)
    } else {
        format!("${:.6}", price)
    }
}

/// Extracts a concise `HH:MM:SS` UTC timestamp from an RFC3339 string for charts & timelines.
pub fn format_timestamp_hms(rfc3339: &str) -> String {
    if let Ok(dt) = DateTime::parse_from_rfc3339(rfc3339) {
        return dt.with_timezone(&Utc).format("%H:%M:%S").to_string();
    }
    if let Some((_date, time_part)) = rfc3339.split_once('T') {
        let hms: String = time_part.chars().take(8).collect();
        if hms.len() == 8 {
            return hms;
        }
    }
    rfc3339.chars().take(8).collect()
}

/// Middle-ellipsis venue label formatter that preserves trailing pool disambiguators
/// such as `"uniswap-v3 (12ab)"` -> `"unisw…(12ab)"` instead of colliding as `"uniswap-v…"`.
pub fn abbreviate_venue_label(name: &str, max_chars: usize) -> String {
    let short = short_dex_name(name);
    let name = short.as_str();
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars || max_chars < 5 {
        return name.to_string();
    }

    // Preserve parenthesized pool suffix like "(12ab)" when present
    if name.ends_with(')') {
        if let Some(open_char_idx) = chars.iter().rposition(|&c| c == '(') {
            let suffix_len = chars.len() - open_char_idx;
            if suffix_len + 2 <= max_chars {
                let prefix_len = max_chars - suffix_len - 1;
                let prefix: String = chars[..prefix_len].iter().collect();
                let suffix: String = chars[open_char_idx..].iter().collect();
                return format!("{}…{}", prefix.trim_end(), suffix);
            }
        }
    }

    let head_len = (max_chars - 1).div_ceil(2);
    let tail_len = (max_chars - 1) - head_len;
    let head: String = chars[..head_len].iter().collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!("{}…{}", head.trim_end(), tail.trim_start())
}

/// Shorter display names for the DEX slugs the client queries (`uniswap-v3-arbitrum (0503)`
/// -> `UniV3·Arb (0503)`), so labels keep the pool suffix instead of collapsing to `uni…`.
fn short_dex_name(name: &str) -> String {
    const SHORT: [(&str, &str); 4] = [
        ("uniswap-v3-arbitrum", "UniV3·Arb"),
        ("uniswap-v3", "UniV3"),
        ("raydium", "Raydium"),
        ("pancakeswap-v3", "PancakeV3"),
    ];
    for (slug, short) in SHORT {
        if let Some(rest) = name.strip_prefix(slug) {
            return format!("{short}{rest}");
        }
    }
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dex_slugs_are_shortened_before_truncation() {
        assert_eq!(abbreviate_venue_label("uniswap-v3 (f337)", 12), "UniV3 (f337)");
        assert_eq!(abbreviate_venue_label("uniswap-v3-arbitrum (0503)", 16), "UniV3·Arb (0503)");
        assert_eq!(abbreviate_venue_label("raydium (YQo2)", 14), "Raydium (YQo2)");
        assert_eq!(abbreviate_venue_label("Binance", 12), "Binance");
    }

    #[test]
    fn test_abbreviate_venue_preserves_pool_suffix() {
        let a = abbreviate_venue_label("uniswap-v3 (12ab)", 12);
        let b = abbreviate_venue_label("uniswap-v3 (9f04)", 12);
        assert_ne!(a, b);
        assert!(a.ends_with("(12ab)"));
        assert!(b.ends_with("(9f04)"));
        assert!(a.chars().count() <= 12);
    }

    #[test]
    fn test_format_timestamp_hms_parses_rfc3339() {
        assert_eq!(format_timestamp_hms("2026-12-04T20:50:13.456Z"), "20:50:13");
        assert_eq!(format_timestamp_hms("2026-12-05T05:54:48+09:00"), "20:54:48");
    }
}

#[cfg(test)]
mod layout_tests;
