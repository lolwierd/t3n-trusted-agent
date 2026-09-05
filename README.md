# Trusted Quote Desk — a confidential B2B quoting agent on T3N

An enterprise agent built with the [T3N Agent Developer Kit](https://docs.terminal3.io/developers/adk/get-started/quickstart)
for the [Superteam x T3N agent build challenge](https://superteam.fun/earn/listing/t3n-agent-build-challenge).

**Problem.** Sales agents need live client pricing, but the cost basis and
margins behind a price are the business's crown jewels. Give an AI agent a
spreadsheet and it can leak it; give it nothing and it can't quote.

**Solution.** The tenant seals per-SKU costs + margin rules in a private T3N
KV map. The agent sends only `{ sku, qty, currency }`. Inside the TEE, the
contract reads the sealed cost, fetches a live FX rate, and returns a client
price — the cost basis never crosses the trust boundary. Accepted deals are
re-validated in-enclave and appended to a ledger map.

## Layout

| Path | What |
| ---- | ---- |
| `z-trusted-quote/` | Rust TEE contract → WASM component (`get-quote`, `accept-quote`, `deal-history`) |
| `my-t3n-app/` | Tenant + agent TypeScript app (connect, setup, register, demo) |
| `demo-evidence/` | Build/test/demo logs |

## Prerequisites

- Node 20+, Rust stable + `wasm32-wasip2` target (`rustup target add wasm32-wasip2`)
- Three keys from https://go.terminal3.io/adk-community (SSO, instant, free test credits):
  `T3N_API_KEY` (tenant), `AGENT_KEY` (agent), `USER_KEY` (stands in for the buyer).
  Each needs its own credits — agent/user balances start at zero.

## Run (5 min with keys)

```bash
# 1. contract
cd z-trusted-quote
cargo test                                        # native unit tests
cargo build --target wasm32-wasip2 --release      # -> target/wasm32-wasip2/release/z_trusted_quote.wasm

# 2. app
cd ../my-t3n-app && npm install
npm run quickstart                                # connect -> did:t3n:...
npm run register                                  # upload WASM -> contract id (note it)
CONTRACT_ID=<id> npm run setup                    # create secrets+deals maps, seal costs
npm run demo                                      # grant + get-quote -> accept-quote -> deal-history
```

No keys yet? `npm run demo:dry` runs the identical flow against fixtures —
no network, exit 0 — and is the reproducible demo in `demo-evidence/`.

## Trust design (why T3N)

- **Sealed costs.** `cost:<SKU>` lives in `z:<tid>:secrets`, contract-only
  ACLs, written via control-plane `map-entry-set`. No observer — not the
  agent, not the developer — can read it back out.
- **Input hygiene.** All inputs use `deny_unknown_fields`: a payload smuggling
  `unit_cost_usd` / `margin_bps` fails at parse time (covered by tests).
- **Re-validation.** `accept-quote` recomputes from fresh cost + fresh FX and
  rejects totals drifting > 1% — the agent can't book a price the enclave
  disagrees with.
- **Least capability.** `world.wit` imports only
  `tenant-context + logging + kv-store + http`. No placeholder interface:
  the contract never touches PII, so it doesn't opt into it.
- **User-scoped egress.** The FX host (`open.er-api.com`) comes from the
  buyer's `agent-auth-update` grant, not the contract — revoke the grant,
  kill the agent's network.

## Docs bugs found while building

1. `tsx` version in Quickstart drifted: docs-era `^1.x` no longer exists on
   npm (current `^4.x`). Used `^4.23.13` — works unchanged.
2. Listing Details tab content is API-driven and renders empty without auth
   context; the brief was recovered from page `__NEXT_DATA__` instead.
3. `register.ts` response shape: `contract_version` field name unconfirmed
   from docs alone — code reads `contract_id` (documented) and treats the
   rest defensively.

## Handover

Prefer to hand over: MIT-licensed, no secrets in repo, one-command builds,
fixture demo needs no keys. To take over: claim keys → run the 5 commands
above → transfer the GitHub repo. Happy to keep running it under the T3N
startup program instead — either way, no code changes needed.
