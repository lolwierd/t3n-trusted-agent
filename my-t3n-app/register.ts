/**
 * register.ts — upload the compiled WASM component (per ADK walkthrough §3).
 *
 * Env:  T3N_API_KEY  (tenant key)
 * Requires: ../z-trusted-quote/target/wasm32-wasip2/release/z_trusted_quote.wasm
 *           (build with `cargo build --target wasm32-wasip2 --release`
 *            from ../z-trusted-quote)
 *
 * Run:  npm run register
 * Note the printed contract id — setup.ts needs it as CONTRACT_ID.
 */
import { readFile } from "fs/promises";
import { TenantClient, getNodeUrl } from "@terminal3/t3n-sdk";
import { t3n, tenantDid } from "./quickstart.js";

const WASM_PATH =
  "../z-trusted-quote/target/wasm32-wasip2/release/z_trusted_quote.wasm";
const CONTRACT_TAIL = "quote-desk"; // short tail — the full z:<tid>:<tail> name is reused in grants
const CONTRACT_VERSION = "0.1.0"; // bump on every re-register (the host rejects non-increasing versions)

const tenant = new TenantClient({
  t3n,
  baseUrl: getNodeUrl(),
  tenantDid,
});
await tenant.tenant.me();

const wasmBytes = await readFile(WASM_PATH);
const result = await tenant.contracts.register({
  tail: CONTRACT_TAIL,
  version: CONTRACT_VERSION,
  wasm: wasmBytes,
});

// Numeric id — required for map ACLs in setup.ts. Re-registering a tail
// allocates a NEW id, so re-run setup.ts after every re-register.
const contractId = result.contract_id;
const tenantId = tenantDid.slice("did:t3n:".length);
const scriptName = `z:${tenantId}:${CONTRACT_TAIL}`;

console.log(`registered ${scriptName} as contract id ${contractId}`);
// @ts-ignore contract_version field name follows the SDK's register response
console.log(`version: ${result.contract_version ?? CONTRACT_VERSION}`);
console.log(`next: CONTRACT_ID=${contractId} npm run setup`);
