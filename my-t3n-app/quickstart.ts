/**
 * quickstart.ts — connect + authenticate to T3N (per ADK Quickstart).
 *
 * Env:  T3N_API_KEY  (shown once on the claim page — keep it in the
 *                     environment, never in a file)
 *
 * Run:  npm run quickstart
 */
import {
  T3nClient,
  setEnvironment,
  loadWasmComponent,
  eth_get_address,
  metamask_sign,
  createEthAuthInput,
  fetchTrustedManifest,
} from "@terminal3/t3n-sdk";

setEnvironment("testnet"); // public SDK default is testnet — explicit so the target cluster is unambiguous

const T3N_API_KEY = process.env.T3N_API_KEY;
if (!T3N_API_KEY) {
  console.error("Missing T3N_API_KEY. Claim one at https://go.terminal3.io/adk-community, then:");
  console.error('  export T3N_API_KEY="<the key you copied from the claim page>"');
  process.exit(1);
}

const wasmComponent = await loadWasmComponent(); // all crypto runs inside this component
const address = eth_get_address(T3N_API_KEY);

export const t3n = new T3nClient({
  trustAnchor: await fetchTrustedManifest("testnet"), // pins the node's attestation
  wasmComponent,
  handlers: {
    EthSign: metamask_sign(address, undefined, T3N_API_KEY),
  },
});

await t3n.handshake();
const did = await t3n.authenticate(createEthAuthInput(address));
// Never hardcode or derive this — it is assigned on first sign-in.
export const tenantDid = did.value; // did:t3n:... — reused by setup.ts / register.ts

console.log("Connected as:", tenantDid);
