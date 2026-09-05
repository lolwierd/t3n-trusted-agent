//! accept-quote + deal-history: trusted deal ledger in the `deals` KV map.
//!
//! accept-quote re-validates the presented quote inside the enclave (fresh
//! cost read + fresh FX rate, 1% tolerance for rate drift) and only then
//! records the deal. The agent cannot book a price the enclave disagrees
//! with. deal-history scans the ledger back.

use crate::pricing::{format_string, validate_request};
#[cfg(target_arch = "wasm32")]
use crate::pricing::{check_total, compute_quote};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptQuoteReq {
    pub quote_id: String,
    pub sku: String,
    pub qty: u32,
    pub unit_price: String,
    pub total: String,
    pub currency: String,
    pub buyer_ref: String,
}

#[derive(serde::Serialize)]
pub struct AcceptQuoteResp {
    pub deal_id: String,
    pub quote_id: String,
    pub status: String,
}

#[derive(serde::Deserialize)]
pub struct HistoryReq {
    pub limit: Option<u32>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Deal {
    pub deal_id: String,
    pub quote_id: String,
    pub sku: String,
    pub qty: u32,
    pub unit_price: String,
    pub total: String,
    pub currency: String,
    pub buyer_ref: String,
    pub recorded_at: u64,
}

#[derive(serde::Serialize)]
pub struct HistoryResp {
    pub deals: Vec<Deal>,
}

/// Entry point called from `lib.rs`.
pub fn accept_quote(input: &[u8]) -> Result<Vec<u8>, String> {
    let req: AcceptQuoteReq = serde_json::from_slice(input)
        .map_err(|e| format_string!("accept-quote: bad input: {e}"))?;
    validate_request(&req.sku, req.qty, &req.currency)?;
    validate_buyer_ref(&req.buyer_ref)?;
    if req.quote_id.is_empty() || req.quote_id.len() > 64 {
        return Err("accept-quote: bad input: quote_id must be 1-64 chars".to_string());
    }

    #[cfg(target_arch = "wasm32")]
    {
        let resp = accept_quote_wasm(req)?;
        serde_json::to_vec(&resp).map_err(|e| e.to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = req;
        Err("accept_quote is only implemented on the wasm32 target".to_string())
    }
}

/// Entry point called from `lib.rs`.
pub fn deal_history(input: &[u8]) -> Result<Vec<u8>, String> {
    let req: HistoryReq = serde_json::from_slice(input)
        .map_err(|e| format_string!("deal-history: bad input: {e}"))?;
    let limit = req.limit.unwrap_or(20).min(100);
    if limit == 0 {
        return Err("deal-history: bad input: limit must be >= 1".to_string());
    }

    #[cfg(target_arch = "wasm32")]
    {
        let resp = deal_history_wasm(limit)?;
        serde_json::to_vec(&resp).map_err(|e| e.to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = limit;
        Err("deal_history is only implemented on the wasm32 target".to_string())
    }
}

pub fn validate_buyer_ref(r: &str) -> Result<(), String> {
    if r.is_empty() || r.len() > 64 {
        return Err("bad input: buyer_ref must be 1-64 chars".to_string());
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
use crate::{
    host::{
        interfaces::{kv_store, logging},
        tenant::tenant_context,
    },
    quote::{fetch_rate_for, read_cost_for},
};

#[cfg(target_arch = "wasm32")]
fn accept_quote_wasm(req: AcceptQuoteReq) -> Result<AcceptQuoteResp, String> {
    // Fresh read: sealed cost + live FX, recompute, compare with tolerance.
    let (unit_cost, margin_bps) = read_cost_for(&req.sku)?;
    let fx_rate = fetch_rate_for(&req.currency)?;
    let line = compute_quote(unit_cost, margin_bps, req.qty, &req.currency, fx_rate)?;
    check_total(&req.total, &line.total)?;
    if req.unit_price != line.unit_price {
        return Err(alloc::format!(
            "quote mismatch: presented unit {} vs current {}",
            req.unit_price,
            line.unit_price
        ));
    }

    let tid = tenant_context::tenant_did();
    let deals_map = alloc::format!("z:{}:deals", hex::encode(&tid));
    let now = tenant_context::cluster_timestamp_secs();
    let deal_id = alloc::format!("D-{}-{}", now, tenant_context::seq_no() & 0xffffff);

    let deal = Deal {
        deal_id: deal_id.clone(),
        quote_id: req.quote_id.clone(),
        sku: req.sku.clone(),
        qty: req.qty,
        unit_price: line.unit_price,
        total: line.total,
        currency: req.currency.clone(),
        buyer_ref: req.buyer_ref.clone(),
        recorded_at: now,
    };
    let value = serde_json::to_vec(&deal).map_err(|e| e.to_string())?;
    kv_store::put(&deals_map, deal_id.as_bytes(), &value)
        .map_err(|e| alloc::format!("ledger write: {e}"))?;

    let _ = logging::info(&alloc::format!(
        "deal {} recorded: {} x{} {} for {}",
        deal_id,
        req.sku,
        req.qty,
        deal.total,
        req.buyer_ref
    ));

    Ok(AcceptQuoteResp {
        deal_id,
        quote_id: req.quote_id,
        status: "recorded".to_string(),
    })
}

#[cfg(target_arch = "wasm32")]
fn deal_history_wasm(limit: u32) -> Result<HistoryResp, String> {
    let tid = tenant_context::tenant_did();
    let deals_map = alloc::format!("z:{}:deals", hex::encode(&tid));
    let pairs = kv_store::scan(&deals_map, b"D-", b"D-~", limit)
        .map_err(|e| alloc::format!("ledger scan: {e}"))?;
    let mut deals: Vec<Deal> = Vec::new();
    for (_, v) in pairs.iter().rev() {
        if let Ok(d) = serde_json::from_slice::<Deal>(v) {
            deals.push(d);
        }
    }
    Ok(HistoryResp { deals })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accept_input() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "quote_id": "Q-1-2", "sku": "WIDGET-01", "qty": 4,
            "unit_price": "10.58", "total": "42.32",
            "currency": "EUR", "buyer_ref": "acme-corp",
        }))
        .unwrap()
    }

    #[test]
    fn non_wasm_returns_err() {
        assert!(accept_quote(&accept_input())
            .unwrap_err()
            .contains("only implemented on the wasm32 target"));
        let h = serde_json::to_vec(&serde_json::json!({"limit": 5})).unwrap();
        assert!(deal_history(&h)
            .unwrap_err()
            .contains("only implemented on the wasm32 target"));
    }

    #[test]
    fn rejects_smuggled_margin_override() {
        let input = serde_json::to_vec(&serde_json::json!({
            "quote_id": "Q-1", "sku": "WIDGET-01", "qty": 4,
            "unit_price": "10.58", "total": "42.32",
            "currency": "EUR", "buyer_ref": "acme", "margin_bps": 0,
        }))
        .unwrap();
        assert!(accept_quote(&input).unwrap_err().contains("bad input"));
    }

    #[test]
    fn history_rejects_zero_limit() {
        let h = serde_json::to_vec(&serde_json::json!({"limit": 0})).unwrap();
        assert!(deal_history(&h).unwrap_err().contains("bad input"));
    }
}
