/**
 * setup.ts — TenantClient + KV maps + sealed cost basis (per ADK walkthrough).
 *
 * Creates the two maps the z-trusted-quote contract needs and seals the
 * private cost basis. Control-plane writes bypass the map ACLs, so the key
 * lands even though the maps are restricted to the contract alone — and no
 * external observer (agent included) can read it back out.
 *
 * Env:  T3N_API_KEY   (tenant key — owns the deployment)
 * Requires: ../z-trusted-quote already registered once (for contractId),
 *           OR pass CONTRACT_ID=<id from register.ts output>.
 *           Re-runs are safe: maps.create is idempotent.
 *
 * Run:  npm run setup
 */
import { TenantClient, getNodeUrl } from "@terminal3/t3n-sdk";
import { t3n, tenantDid } from "./quickstart.js";

const CONTRACT_ID = Number(process.env.CONTRACT_ID ?? "0");
if (!CONTRACT_ID) {
  console.error("Missing CONTRACT_ID. Register first (npm run register) and re-run as:");
  console.error("  CONTRACT_ID=<id from register output> npm run setup");
  process.exit(1);
}

const tenant = new TenantClient({
  t3n, // the authenticated T3nClient from quickstart.ts
  baseUrl: getNodeUrl(), // the active node from setEnvironment()
  tenantDid, // did.value from Quickstart — never hardcode
});

await tenant.tenant.me(); // throws if something's wrong
console.log("TenantClient ready.");

// One map for the sealed cost basis, one for the deal ledger. readers must
// be set explicitly — the KV governor defaults to deny.
for (const tail of ["secrets", "deals"]) {
  await tenant.maps.create({
    tail,
    visibility: "private",
    writers: { only: [CONTRACT_ID] },
    readers: { only: [CONTRACT_ID] }, // REQUIRED — omitted readers => AccessDenied on the contract's own reads
  });
  console.log(`map z:<tid>:${tail} ready (contract-only access)`);
}

// Seal the private cost basis. Edit SKUs/costs here — never in the contract.
const COSTS: Record<string, { unit_cost_usd: string; margin_bps: number }> = {
  "WIDGET-01": { unit_cost_usd: "10.00", margin_bps: 1500 }, // 15% margin
  "GADGET-02": { unit_cost_usd: "25.00", margin_bps: 2000 }, // 20% margin
};

for (const [sku, record] of Object.entries(COSTS)) {
  await tenant.executeControl("map-entry-set", {
    map_name: tenant.canonicalName("secrets"),
    key: `cost:${sku}`,
    value: JSON.stringify(record),
  });
  console.log(`sealed cost:${sku} in z:<tid>:secrets — not visible outside the TEE`);
}
