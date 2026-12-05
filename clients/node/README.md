# kolo-ledger

Native Node.js binding for the [Kolo ledger](https://github.com/jeremiah-olisa/kolo.rs).
It runs the same Rust dispatcher, Postgres store, hash chain, authorization and
money rules as the server — **in-process, with no HTTP hop**.

```bash
npm install kolo-ledger
```

No Rust toolchain, `cargo` or source checkout is needed: the prebuilt
`kolo-node.<platform>-<arch>.node` ships in the package.

## Quick start

```js
const { KoloLedger } = require('kolo-ledger');

const ledger = await KoloLedger.open({
  databaseUrl: 'postgres://postgres:postgres@127.0.0.1:5432/kolo',
  schema: 'finance',
  organisationId: '00000000-0000-0000-0000-000000000001',
  hmacKeyBase64: process.env.KOLO_HMAC_KEY,
  keyId: 'primary',
});

try {
  const account = await ledger.call('accounts.create_account', {
    code: '1000',
    name: 'Cash',
    account_type: 'Asset',
  });

  const entry = await ledger.call('journal.record_entry', {
    bookId: '<book-guid>',
    reference: 'INV-001',
    description: 'Opening balance',
    lines: [
      { accountId: account.id, amount: '100.00', entryType: 'Debit' },
      { accountId: '<liability-account-guid>', amount: '100.00', entryType: 'Credit' },
    ],
  });

  const balance = await ledger.call('accounts.get_balance', {
    accountId: account.id,
    mode: 'authoritative',
  });

  const integrity = await ledger.call('audit.verify_integrity', {});
} finally {
  ledger.close();
}
```

## API

| Member | Description |
|---|---|
| `KoloLedger.open(config): Promise<KoloLedger>` | Connect and build the same ledger the server uses. |
| `ledger.call(operation, request): Promise<unknown>` | Dispatch one registered operation; returns the operation's JSON result. |
| `ledger.health(): Promise<object>` | Status, feature profile, policy and registered operation names. |
| `ledger.operations(): string[]` | Registered operation names, sorted. |
| `ledger.close(): void` | Drop the binding's ledger handle and release the Postgres pool. |

### `KoloConfig`

| Field | Type | Notes |
|---|---|---|
| `databaseUrl` | `string` | Postgres DSN. |
| `schema` | `string` | Defaults to `finance` when empty. |
| `organisationId` | `string` | Trusted tenant GUID (never read from a request body). |
| `hmacKeyBase64` | `string` | Base64 HMAC key, at least 32 bytes decoded. |
| `keyId` | `string` | Key identifier recorded on each entry. Empty means none. |
| `rlsEnabled` | `boolean?` | Verify/use row-level security mode. Default `false`. |
| `bookScopedBalanceChecks` | `boolean?` | Per-book debit sufficiency. Default `true`. |

### Errors

Failures reject with a normal JavaScript `Error` carrying the stable ledger
`code`, for example `validation_failed`, `not_found`, `permission_denied`,
`conflict`, `period_locked`, `integrity_violation`, `configuration_invalid`,
`store_error`, `timeout` or `serialization_error`.

```js
try {
  await ledger.call('journal.record_entry', unbalanced);
} catch (error) {
  console.log(error.code);    // "validation_failed"
  console.log(error.message);
}
```

`isKoloError(error)` is exported for narrowing.

## The event loop is never blocked

`open`, `call` and `health` are native `async` functions backed by napi-rs'
Tokio runtime. Rust work runs on a background thread pool and resolves the JS
promise, so the Node event loop keeps ticking. The test suite starts a
`setInterval` sampler and asserts the tick p99 stays below 20 ms while 100
calls are in flight.

Do not wrap the ledger in a synchronous loop that `await`s one call at a time
when you need throughput — `Promise.all` 100 calls is safe and is tested.

## Platforms

Prebuilds ship for:

- `darwin-arm64`
- `darwin-x64`
- `linux-x64-gnu`
- `linux-arm64-gnu`

An unsupported host fails with `KOLO_NATIVE_BINDING_NOT_FOUND` and names the
platforms that are available.

## HTTP is the fallback, not the primary door

This native binding is the primary door for Node.js and Bun. The HTTP server
(`POST /ops/{operation}`) remains for non-Node languages and for hosts that
cannot load a native addon. The TypeScript HTTP client lives at
`clients/typescript` (`@jeremiah-olisa/kolo-client`).

## License

MIT
