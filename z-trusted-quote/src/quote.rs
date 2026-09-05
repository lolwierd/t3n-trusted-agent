//! get-quote: sealed cost + live FX -> client price, cost never leaves.
//!
//! Flow: parse agent input -> read `cost:<SKU>` from `z:<tid>:secrets`
//! -> GET live rates from open.er-api.com -> compute -> return quote.

use crate::pricing::{format_string, validate_request};
#[cfg(target_arch = "wasm32")]
use crate::pricing::{compute_quote, parse_cost};

/// `deny_unknown_fields` is the hygiene rule: any payload smuggling extra
/// fields (e.g. a caller-supplied `unit_cost_usd`) fails at parse time.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GetQuoteReq {
    pub sku: String,
    pub qty: u32,
    pub currency: String,
}

#[derive(serde::Serialize)]
pub struct GetQuoteResp {
    pub quote_id: String,
    pub sku: String,
    pub qty: u32,
    pub unit_price: String,
    pub total: String,
    pub currency: String,
    pub fx_rate: String,
    pub fx_base: String,
    pub expires_at: u64,
}

/// Egress host the buyer's grant must allow (see agent-demo.ts ALLOWED_HOSTS).
pub const FX_URL: &str = "https://open.er-api.com/v6/latest/USD";
pub const QUOTE_TTL_SECS: u64 = 3600;

/// Entry point called from `lib.rs`. `input` is the raw JSON bytes from the
/// node's `generic-input.input` field.
pub fn get_quote(input: &[u8]) -> Result<Vec<u8>, String> {
    let req: GetQuoteReq = serde_json::from_slice(input)
        .map_err(|e| format_string!("get-quote: bad input: {e}"))?;
    validate_request(&req.sku, req.qty, &req.currency)?;

    #[cfg(target_arch = "wasm32")]
    {
        let resp = get_quote_wasm(req)?;
        serde_json::to_vec(&resp).map_err(|e| e.to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = req;
        Err("get_quote is only implemented on the wasm32 target".to_string())
    }
}

#[cfg(target_arch = "wasm32")]
use crate::host::{
    interfaces::{http as http_iface, kv_store, logging},
    tenant::tenant_context,
};

#[cfg(target_arch = "wasm32")]
fn get_quote_wasm(req: GetQuoteReq) -> Result<GetQuoteResp, String> {
    let (unit_cost, margin_bps) = read_cost_basis(&req.sku)?;
    let fx_rate = fetch_rate(&req.currency)?;

    let line = compute_quote(unit_cost, margin_bps, req.qty, &req.currency, fx_rate)?;
    let now = tenant_context::cluster_timestamp_secs();
    let quote_id = alloc::format!("Q-{}-{}", now, tenant_context::seq_no() & 0xffff);

    let _ = logging::info(&alloc::format!(
        "quote {} sku={} qty={} {} {}",
        quote_id,
        req.sku,
        req.qty,
        line.total,
        line.currency
    ));

    Ok(GetQuoteResp {
        quote_id,
        sku: req.sku,
        qty: req.qty,
        unit_price: line.unit_price,
        total: line.total,
        currency: line.currency,
        fx_rate: line.fx_rate,
        fx_base: "USD".to_string(),
        expires_at: now + QUOTE_TTL_SECS,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn read_cost_for(sku: &str) -> Result<(f64, u32), String> {
    read_cost_basis(sku)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn fetch_rate_for(currency: &str) -> Result<f64, String> {
    fetch_rate(currency)
}

#[cfg(target_arch = "wasm32")]
fn read_cost_basis(sku: &str) -> Result<(f64, u32), String> {
    let tid = tenant_context::tenant_did();
    let map_name = alloc::format!("z:{}:secrets", hex::encode(&tid));
    let mut key = alloc::vec::Vec::from(b"cost:".as_slice());
    key.extend_from_slice(sku.as_bytes());
    let bytes = kv_store::get(&map_name, &key)
        .map_err(|e| alloc::format!("kv read: {e}"))?
        .ok_or_else(|| {
            alloc::format!("unknown sku — no cost basis sealed for '{sku}'")
        })?;
    parse_cost(&bytes)
}

#[cfg(target_arch = "wasm32")]
fn fetch_rate(currency: &str) -> Result<f64, String> {
    if currency == "USD" {
        return Ok(1.0);
    }
    let resp = http_iface::call(&http_iface::Request {
        method: http_iface::Verb::Get,
        url: FX_URL.to_string(),
        headers: Some(alloc::vec![(
            "Accept".to_string(),
            "application/json".to_string(),
        )]),
        payload: None,
    })
    .map_err(|e| alloc::format!("fx fetch: {e}"))?;
    if resp.code != 200 {
        return Err(alloc::format!("fx fetch failed: HTTP {}", resp.code));
    }
    const MAX_FX_BYTES: usize = 65_536;
    if resp.payload.len() > MAX_FX_BYTES {
        return Err(alloc::format!(
            "fx response too large ({} bytes)",
            resp.payload.len()
        ));
    }
    let json: serde_json::Value =
        serde_json::from_slice(&resp.payload).map_err(|e| e.to_string())?;
    json["rates"][currency]
        .as_f64()
        .ok_or_else(|| alloc::format!("fx: no rate for {currency}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_wasm_returns_err() {
        let input = serde_json::to_vec(&serde_json::json!({
            "sku": "WIDGET-01", "qty": 4, "currency": "EUR",
        }))
        .unwrap();
        let err = get_quote(&input).unwrap_err();
        assert!(err.contains("only implemented on the wasm32 target"));
    }

    #[test]
    fn rejects_non_json() {
        assert!(get_quote(b"not json").unwrap_err().contains("bad input"));
    }

    #[test]
    fn rejects_smuggled_cost_fields() {
        // A caller trying to override the sealed cost basis fails at parse.
        let input = serde_json::to_vec(&serde_json::json!({
            "sku": "WIDGET-01", "qty": 4, "currency": "EUR",
            "unit_cost_usd": "0.01",
        }))
        .unwrap();
        assert!(get_quote(&input).unwrap_err().contains("bad input"));
    }

    #[test]
    fn rejects_bad_sku_qty_currency() {
        for bad in [
            serde_json::json!({"sku": "", "qty": 1, "currency": "USD"}),
            serde_json::json!({"sku": "WIDGET-01", "qty": 0, "currency": "USD"}),
            serde_json::json!({"sku": "WIDGET-01", "qty": 1, "currency": "usd"}),
        ] {
            let input = serde_json::to_vec(&bad).unwrap();
            assert!(get_quote(&input).unwrap_err().contains("bad input"));
        }
    }
}
