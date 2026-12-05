# @jeremiah-olisa/kolo-client

Zero-dependency TypeScript client for the **Kolo ledger API**. Every operation
is a `POST /ops/{operation}`; `GET /health` reports readiness. ESM, Node 18+,
ships its own types.

- 28 typed operations generated from `openapi.json`
- 11 typed error codes from `docs/ERROR-CATALOGUE.md`
- Money is always a `string`, never a `number`
- `AbortSignal` and timeout support
- No runtime dependencies; uses the global `fetch`

## Install

The package is published to **GitHub Packages**. Add a project `.npmrc`:

```ini
@jeremiah-olisa:registry=https://npm.pkg.github.com
//npm.pkg.github.com/:_authToken=${NODE_AUTH_TOKEN}
```

Then authenticate with a GitHub token that has `read:packages` and install:

```sh
export NODE_AUTH_TOKEN="$(gh auth token)"
npm install @jeremiah-olisa/kolo-client
```

The same lines are in [`.npmrc.example`](./.npmrc.example). Never commit a real
token: keep `NODE_AUTH_TOKEN` in the environment (or a CI secret).

## Usage

```ts
import { KoloClient, KoloApiError } from "@jeremiah-olisa/kolo-client";

const kolo = new KoloClient({
  baseUrl: "http://localhost:8080",
  token: process.env.KOLO_TOKEN, // JWT with sub, org, permissions, exp
});

const health = await kolo.health();
if (health.status === "degraded") {
  console.warn("disabled features:", health.features.disabled);
}

const balance = await kolo.call<{ balance: string }>(
  "accounts.get_account_balance",
  { code: "1000", currency: "NGN" },
);
console.log(balance.balance); // "1234.56000000" — a string, never a number
```

### Local server

Run the gateway locally (it listens on `http://localhost:8080` by default) and
point the client at it:

```sh
cargo run -p kolo-server
```

```ts
const kolo = new KoloClient({
  baseUrl: "http://localhost:8080",
  token: process.env.KOLO_TOKEN,
});
await kolo.call("accounts.list_accounts", {});
```

`GET /health` needs no token; every `/ops/*` call does.

## API

```ts
class KoloClient {
  constructor(options: {
    baseUrl: string;
    token?: string;
    fetch?: KoloFetch;
    headers?: Record<string, string>;
    signal?: AbortSignal;
    timeoutMs?: number;
  });

  call<T = unknown>(
    operation: KoloOperation,
    body?: unknown,
    options?: { signal?: AbortSignal; timeoutMs?: number },
  ): Promise<T>;

  health(options?: { signal?: AbortSignal; timeoutMs?: number }): Promise<KoloHealth>;
}
```

`KoloOperation` is a closed union of all 28 operation names. `KOLO_OPERATIONS`
is the runtime tuple, and `KOLO_OPERATION_KINDS` maps each name to `"read"` or
`"write"`.

### Errors

Failures throw `KoloApiError`, which extends `Error` and carries the parsed
envelope:

```ts
try {
  await kolo.call("journal.record_entry", entry);
} catch (error) {
  if (error instanceof KoloApiError) {
    error.code;        // KoloErrorCode, e.g. "period_locked"
    error.status;      // HTTP status, e.g. 422
    error.body;        // { code, message } envelope (or raw body)
    error.retryPolicy; // "no" | "conditional" | "yes"
  }
}
```

Branch on `code`, never on message text:

`validation_failed` (400), `permission_denied` (403),
`configuration_invalid` (500), `not_found` (404), `conflict` (409),
`period_locked` (422), `integrity_violation` (500), `store_error` (500),
`timeout` (503), `serialization_error` (400), `unauthorized` (401).

A response that is not a valid Kolo envelope (or a code this client does not
know) uses `code: "unknown_error"` and keeps the raw payload in `body`.

### Timeouts and cancellation

```ts
const controller = new AbortController();
const pending = kolo.call("reporting.trial_balance", { as_of: "2026-11-30" }, {
  signal: controller.signal,
  timeoutMs: 5_000,
});

// later
controller.abort();
```

A client-side timeout throws `KoloApiError` with `code: "timeout"`,
`status: 0` (no response was received). Aborting the supplied signal surfaces
the abort reason as an `Error` (its `name` is `"AbortError"`); a bare string is
never thrown.

## Wire conventions

| Type | Meaning |
|---|---|
| `Money` | Decimal string with exactly 8 fractional digits, e.g. `"10.00000000"`. Never a float. |
| `Cursor` | Opaque pagination cursor; pass back unchanged. |
| `Timestamp` | UTC ISO 8601 instant with fractional seconds. |

Operation request and response bodies are operation-specific JSON objects, so
`call` is generic: pass the result type you expect from the OpenAPI document.
`Money` fields in those types must be `string`.

## Development

```sh
npm install
npm run build   # tsc -> dist/index.js, dist/index.d.ts, source maps
npm test        # builds, type-checks the 28-member union check, runs node:test
npm run generate # regenerate src/operations.ts from ../../openapi.json
```

Tests use an injected `fetch` stub and never touch the network.

## License

MIT
