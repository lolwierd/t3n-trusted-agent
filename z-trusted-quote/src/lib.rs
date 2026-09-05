//! z-trusted-quote v0.1.0 — confidential B2B quote desk.
//!
//! An enterprise tenant seals its private cost basis + margin rules in the
//! `secrets` KV map. An AI agent sends only `{ sku, qty, currency }`; the
//! contract reads the sealed cost, fetches a live FX rate inside the TEE,
//! and returns a client price. The cost basis never crosses the WIT
//! boundary back to the caller.
//!
//! Accepted deals are re-validated in-enclave (fresh cost + fresh FX, 1%
//! tolerance) and appended to the `deals` KV map as an audit ledger.
//!
//! # Setup (tenant SDK, before first use)
//!
//! ```text
//! await tenant.maps.create({ tail: "secrets", visibility: "private",
//!   writers: { only: [contractId] }, readers: { only: [contractId] } });
//! await tenant.maps.create({ tail: "deals", visibility: "private",
//!   writers: { only: [contractId] }, readers: { only: [contractId] } });
//! await tenant.executeControl("map-entry-set", {
//!   map_name: tenant.canonicalName("secrets"),
//!   key: "cost:WIDGET-01",
//!   value: JSON.stringify({ unit_cost_usd: "10.00", margin_bps: 1500 }),
//! });
//! ```
//!
//! # Host-capability requirements
//!
//! ```json
//! {
//!   "host_capabilities": [
//!     "kv_store", "logging", "tenant_context", "http"
//!   ]
//! }
//! ```
#![warn(clippy::style, missing_debug_implementations)]
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

extern crate alloc;

pub const CONTRACT_VERSION: &str = "0.1.0";

wit_bindgen::generate!({
    world: "trusted-quote",
    path: "wit",
    additional_derives: [
        serde::Deserialize,
        serde::Serialize,
    ],
    generate_all,
});

mod deals;
mod pricing;
mod quote;

struct Component;

#[cfg(target_arch = "wasm32")]
impl exports::z::trusted_quote::contracts::Guest for Component {
    fn get_quote(
        req: exports::z::trusted_quote::contracts::GenericInput,
    ) -> Result<alloc::vec::Vec<u8>, alloc::string::String> {
        let input = req.input.ok_or("get-quote: missing input")?;
        quote::get_quote(&input)
    }

    fn accept_quote(
        req: exports::z::trusted_quote::contracts::GenericInput,
    ) -> Result<alloc::vec::Vec<u8>, alloc::string::String> {
        let input = req.input.ok_or("accept-quote: missing input")?;
        deals::accept_quote(&input)
    }

    fn deal_history(
        req: exports::z::trusted_quote::contracts::GenericInput,
    ) -> Result<alloc::vec::Vec<u8>, alloc::string::String> {
        let input = req.input.ok_or("deal-history: missing input")?;
        deals::deal_history(&input)
    }
}

#[cfg(target_arch = "wasm32")]
export!(Component);

#[cfg(test)]
mod tests {
    use super::CONTRACT_VERSION;

    #[test]
    fn contract_version_is_semver() {
        let parts: Vec<&str> = CONTRACT_VERSION.split('.').collect();
        assert_eq!(parts.len(), 3, "CONTRACT_VERSION must be MAJOR.MINOR.PATCH");
        for part in parts {
            assert!(part.parse::<u32>().is_ok(), "each part must be a number");
        }
    }
}
