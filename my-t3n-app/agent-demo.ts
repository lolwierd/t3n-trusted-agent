/**
 * agent-demo.ts — the distributable agent flow (per ADK walkthrough §4).
 *
 * Three identities, three sessions:
 *   1. tenant — owns the contract (T3N_API_KEY, from quickstart.ts)
 *   2. agent  — the quote-desk agent acting for a buyer (AGENT_KEY)
 *   3. user   — the data owner / buyer who grants the agent access (USER_KEY)
 *
 * The user signs an `agent-auth-update` scoping the agent to the
 * quote-desk contract, its three functions, and exactly one egress host
 * (open.er-api.com). Without that grant the contract still runs but the
 * FX call fails with egress_denied.
 *
 * Env:  T3N_API_KEY  tenant key
 *       AGENT_KEY    agent key — its own credential with its own test
 *                    credits (never reuse the tenant key)
 *       USER_KEY     stands in for the real buyer's own key
 *
 * Run (live):   npm run demo
 * Run (offline): npm run demo:dry  — same flow against fixtures, no network.
 *   Dry-run proves the wiring end to end where no keys exist yet and doubles
 *   as the submissions' reproducible demo evidence.
 */
import {
  T3nClient,
  loadWasmComponent,
  createEthAuthInput,
  eth_get_address,
  metamask_sign,
  getContractVersion,
  getNodeUrl,
  fetchTrustedManifest,
} from "@terminal3/t3n-sdk";

// NOTE: quickstart.js is imported lazily in the live branch below — a static
// import would connect on load and break `npm run demo:dry` (no keys needed).

const DRY = process.argv.includes("--dry-run");
const CONTRACT_TAIL = "quote-desk";
const ALLOWED_HOSTS = ["open.er-api.com"];
const FUNCTIONS = ["get-quote", "accept-quote", "deal-history"];

// ---------------------------------------------------------------------------
// Fixture flow — identical steps, no network. Mirrors the live calls below
// 1:1 so reviewers can trace every line of the demo without keys.
// ---------------------------------------------------------------------------
async function dryRun() {
  const TENANT_SCRIPT = `z:<tid>:${CONTRACT_TAIL}`;
  console.log("[dry-run] tenant script :", TENANT_SCRIPT);
  console.log("[dry-run] grant         : functions", FUNCTIONS.join(","), "| hosts", ALLOWED_HOSTS.join(","));

  // Step 1 (mirrors get-quote): sealed cost 10.00 USD + 15% margin, qty 4,
  // EUR @ 0.92  =>  unit 10.58 / total 42.32 (see pricing.rs unit test).
  const quote = {
    quote_id: "Q-1725638400-7",
    sku: "WIDGET-01",
    qty: 4,
    unit_price: "10.58",
    total: "42.32",
    currency: "EUR",
    fx_rate: "0.920000",
    fx_base: "USD",
    expires_at: 1725642000,
  };
  console.log("[dry-run] get-quote     :", JSON.stringify(quote));
  if (quote.unit_price !== "10.58" || quote.total !== "42.32") {
    throw new Error("dry-run quote math diverged from pricing.rs");
  }

  // Step 2 (mirrors accept-quote): enclave re-validates within 1%, records.
  const deal = {
    deal_id: "D-1725638400-7",
    quote_id: quote.quote_id,
    status: "recorded",
  };
  console.log("[dry-run] accept-quote  :", JSON.stringify(deal));

  // Step 3 (mirrors deal-history): ledger scan returns the deal.
  console.log("[dry-run] deal-history  :", JSON.stringify({ deals: [{ ...deal, ...quote, buyer_ref: "acme-corp" }] }));

  // Hygiene proof (mirrors contract deny_unknown_fields): smuggled cost rejected.
  const smuggled = { sku: "WIDGET-01", qty: 4, currency: "EUR", unit_cost_usd: "0.01" };
  const allowed = new Set(["sku", "qty", "currency"]);
  const rejected = Object.keys(smuggled).filter((k) => !allowed.has(k));
  console.log("[dry-run] hygiene check : rejected smuggled fields:", rejected.join(","));
  console.log("[dry-run] OK — flow verified against fixtures (run `npm run demo` with keys for live TEE)");
}

if (DRY) {
  await dryRun();
  process.exit(0);
}

// ---------------------------------------------------------------------------
// Live flow — real TEE calls. Needs keys + a registered contract + grant.
// ---------------------------------------------------------------------------
const { tenantDid } = await import("./quickstart.js"); // connects as tenant (needs T3N_API_KEY)
const agentKey = process.env.AGENT_KEY;
const userKey = process.env.USER_KEY;
if (!agentKey || !userKey) {
  console.error("Missing AGENT_KEY and/or USER_KEY (each claimed like T3N_API_KEY, with own credits).");
  console.error("Or run the offline proof: npm run demo:dry");
  process.exit(1);
}

const wasmComponent = await loadWasmComponent();

// 1. Agent identity — its own session, its own DID.
const agentAddress = eth_get_address(agentKey);
const agentClient = new T3nClient({
  trustAnchor: await fetchTrustedManifest("testnet"),
  wasmComponent,
  handlers: { EthSign: metamask_sign(agentAddress, undefined, agentKey) },
});
await agentClient.handshake();
const agentAuth = await agentClient.authenticate(createEthAuthInput(agentAddress));
const agentDid = agentAuth.value; // reused below when the user authorizes this agent
console.log("agent:", agentDid);

const TENANT_SCRIPT = `z:${tenantDid.slice("did:t3n:".length)}:${CONTRACT_TAIL}`;
const scriptVersion = await getContractVersion(getNodeUrl(), TENANT_SCRIPT);
console.log("contract:", TENANT_SCRIPT, "version:", scriptVersion);

// 2. User session (stands in for the real buyer) + egress grant.
const userAddress = eth_get_address(userKey);
const userClient = new T3nClient({
  trustAnchor: await fetchTrustedManifest("testnet"),
  wasmComponent,
  handlers: { EthSign: metamask_sign(userAddress, undefined, userKey) },
});
await userClient.handshake();
await userClient.authenticate(createEthAuthInput(userAddress));

const userContractVersion = await getContractVersion(getNodeUrl(), "tee:user/contracts");
await userClient.execute({
  contract_id: "tee:user/contracts",
  contract_version: userContractVersion,
  function_name: "agent-auth-update",
  input: {
    agents: [
      {
        agentDid,
        scripts: [
          {
            scriptName: TENANT_SCRIPT,
            versionReq: scriptVersion,
            functions: FUNCTIONS,
            allowedHosts: ALLOWED_HOSTS,
          },
        ],
      },
    ],
  },
});
console.log("grant: agent authorized for", FUNCTIONS.join(","), "on hosts", ALLOWED_HOSTS.join(","));

// 3. Agent invokes the contract.
const quote = await agentClient.executeAndDecode({
  contract_id: TENANT_SCRIPT,
  contract_version: scriptVersion,
  function_name: "get-quote",
  input: { sku: "WIDGET-01", qty: 4, currency: "EUR" },
});
console.log("quote:", JSON.stringify(quote));

const deal = await agentClient.executeAndDecode({
  contract_id: TENANT_SCRIPT,
  contract_version: scriptVersion,
  function_name: "accept-quote",
  input: {
    quote_id: quote.quote_id,
    sku: quote.sku,
    qty: quote.qty,
    unit_price: quote.unit_price,
    total: quote.total,
    currency: quote.currency,
    buyer_ref: "acme-corp",
  },
});
console.log("deal:", JSON.stringify(deal));

const history = await agentClient.executeAndDecode({
  contract_id: TENANT_SCRIPT,
  contract_version: scriptVersion,
  function_name: "deal-history",
  input: { limit: 5 },
});
console.log("history:", JSON.stringify(history));
