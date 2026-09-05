//! Pure pricing logic — no host calls, unit-testable on any target.
//!
//! The sealed cost basis (unit cost + margin) is combined with a live FX
//! rate inside the enclave. Only the resulting client price leaves.

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;

macro_rules! format_string {
    ($($t:tt)*) => {
        alloc::format!($($t)*)
    };
}
pub(crate) use format_string;

/// Sealed per-SKU record stored by the tenant in `z:<tid>:secrets`
/// under `cost:<SKU>`. Never returned to any caller.
#[derive(serde::Deserialize)]
pub struct CostBasis {
    pub unit_cost_usd: String,
    pub margin_bps: u32,
}

/// Client-facing quote line. Contains no cost information.
#[derive(serde::Serialize, Debug, PartialEq)]
pub struct QuoteLine {
    pub unit_price: String,
    pub total: String,
    pub currency: String,
    pub fx_rate: String,
}

/// Parse + validate the sealed cost record.
pub fn parse_cost(raw: &[u8]) -> Result<(f64, u32), String> {
    let cost: CostBasis =
        serde_json::from_slice(raw).map_err(|e| format_string!("cost basis corrupt: {e}"))?;
    let unit: f64 = cost
        .unit_cost_usd
        .parse()
        .map_err(|_| "cost basis corrupt: unit_cost_usd not numeric".to_string())?;
    if !(unit > 0.0) {
        return Err("cost basis corrupt: unit_cost_usd must be positive".to_string());
    }
    if cost.margin_bps > 100_000 {
        return Err("cost basis corrupt: margin_bps unreasonable".to_string());
    }
    Ok((unit, cost.margin_bps))
}

/// Validate agent-supplied quote request fields.
pub fn validate_request(sku: &str, qty: u32, currency: &str) -> Result<(), String> {
    if sku.is_empty() || sku.len() > 64 {
        return Err("bad input: sku must be 1-64 chars".to_string());
    }
    if !sku
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    {
        return Err("bad input: sku has illegal characters".to_string());
    }
    if qty == 0 || qty > 10_000 {
        return Err("bad input: qty must be 1-10000".to_string());
    }
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("bad input: currency must be a 3-letter uppercase code".to_string());
    }
    Ok(())
}

/// Core math: sealed unit cost + margin + qty + FX rate -> client price.
/// All rounding to 2dp happens here so every caller agrees.
pub fn compute_quote(
    unit_cost_usd: f64,
    margin_bps: u32,
    qty: u32,
    currency: &str,
    fx_rate: f64,
) -> Result<QuoteLine, String> {
    if !fx_rate.is_finite() || fx_rate <= 0.0 {
        return Err("fx: invalid rate".to_string());
    }
    let unit_usd = unit_cost_usd * (1.0 + f64::from(margin_bps) / 10_000.0);
    let total_usd = unit_usd * f64::from(qty);
    Ok(QuoteLine {
        unit_price: format_money(unit_usd * fx_rate),
        total: format_money(total_usd * fx_rate),
        currency: currency.into(),
        fx_rate: format_rate(fx_rate),
    })
}

/// Re-validation tolerance for accept-quote (FX may drift between calls).
pub const RETOTAL_TOLERANCE: f64 = 0.01;

/// Check a presented total against a fresh recompute. Returns the expected
/// total string on success so the caller stores canonical values.
pub fn check_total(presented: &str, expected: &str) -> Result<(), String> {
    let p: f64 = presented
        .parse()
        .map_err(|_| "bad input: total not numeric".to_string())?;
    let e: f64 = expected
        .parse()
        .map_err(|_| "bad input: total not numeric".to_string())?;
    if e <= 0.0 {
        return Err("bad input: total must be positive".to_string());
    }
    if (p - e).abs() / e > RETOTAL_TOLERANCE {
        return Err(format_string!(
            "quote mismatch: presented {presented} vs current {expected} (tolerance 1%)"
        ));
    }
    Ok(())
}

fn format_money(v: f64) -> String {
    format_string!("{:.2}", (v * 100.0).round() / 100.0)
}

fn format_rate(v: f64) -> String {
    format_string!("{:.6}", v)
}

/// Split `validate_request` errors for the empty-helper test surface.
#[allow(dead_code)]
pub fn sku_list_key(sku: &str) -> Vec<u8> {
    let mut k = Vec::from(b"cost:".as_slice());
    k.extend_from_slice(sku.as_bytes());
    k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_matches_hand_computation() {
        // cost 10.00 USD, margin 1500bps (15%), qty 4, EUR @ 0.92
        // unit_usd = 11.50 -> 10.58; total_usd = 46.00 -> 42.32
        let q = compute_quote(10.0, 1500, 4, "EUR", 0.92).unwrap();
        assert_eq!(q.unit_price, "10.58");
        assert_eq!(q.total, "42.32");
        assert_eq!(q.currency, "EUR");
    }

    #[test]
    fn usd_rate_is_identity() {
        let q = compute_quote(20.0, 0, 1, "USD", 1.0).unwrap();
        assert_eq!(q.unit_price, "20.00");
        assert_eq!(q.total, "20.00");
    }

    #[test]
    fn rejects_bad_requests() {
        assert!(validate_request("", 1, "USD").is_err());
        assert!(validate_request("SKU-1", 0, "USD").is_err());
        assert!(validate_request("SKU-1", 1, "usd").is_err());
        assert!(validate_request("SKU-1", 1, "USDD").is_err());
        assert!(validate_request("rm -rf /", 1, "USD").is_err());
        assert!(validate_request("SKU-1", 1, "USD").is_ok());
    }

    #[test]
    fn rejects_corrupt_cost_basis() {
        assert!(parse_cost(b"not json").is_err());
        assert!(parse_cost(br#"{"unit_cost_usd":"-5","margin_bps":100}"#).is_err());
        assert!(parse_cost(br#"{"unit_cost_usd":"abc","margin_bps":100}"#).is_err());
        let (u, m) = parse_cost(br#"{"unit_cost_usd":"12.50","margin_bps":1500}"#).unwrap();
        assert_eq!((u, m), (12.5, 1500));
    }

    #[test]
    fn retotal_tolerance_behaviour() {
        assert!(check_total("42.32", "42.32").is_ok());
        assert!(check_total("42.50", "42.32").is_ok()); // drift < 1%
        assert!(check_total("39.00", "42.32").is_err()); // tampered
    }
}
