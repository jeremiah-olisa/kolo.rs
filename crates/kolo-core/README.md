# kolo-core

The domain and contract layer of the Kolo ledger. It owns the value types
(`Money`, `Timestamp`, `LedgerId`), the journal/account records, the pure v3
hash implementation, the read and audit arithmetic, `KoloError`,
`LedgerConfig`, the `Action`/`Handler` surface and the port traits that storage
providers implement. `kolo-service`, `kolo-store-postgres`, `kolo-server`,
`kolo-app`, `kolo-jobs`, `kolo-ffi` and `kolo-conformance` depend on it;
`kolo-archtests` checks it at source level. Its single responsibility is to be
the authoritative, I/O-free statement of ledger rules and contracts.

## What it is / what it is not

- It is the **only** place allowed to construct a ledger hash ([A9](#conventions-and-invariants)).
  `kolo-core/src/hash/` implements the exact `HMAC-SHA256-v3` preimage.
- It is the home of fixed-point money, UTC timestamps, .NET-compatible GUIDs,
  journal/account records, keyset-cursor types, balance arithmetic and pure
  chain/audit verification.
- It defines `KoloStore`, `JournalStore`, `LedgerReadStore`, `LedgerAuditStore`,
  `PeriodStore`, `Clock`, `IdSource`, `Authz`, `AuditSink` and
  `HashKeyProvider`. It does **not** implement a persistent store.
- It has no SQL, no database driver, no HTTP/axum, no filesystem access, no
  network access and no environment reads. `SystemClock` is a `Clock` adapter
  over the process clock, not a persistence or transport concern.
- It is **not** the dispatcher or module registry. That is `kolo-service`.
- It is **not** a transport, a binary, an FFI layer or a job runner.

## Getting started

From the workspace root, `cargo test -p kolo-core` is the fastest check. The
following computes a real v3 entry hash; the fields are the actual
`JournalEntryV3`/`JournalLineV3` shape.

```rust
use kolo_core::hash::{
    build_v3_preimage, compute_entry_hash_v3, GENESIS_HASH, SIGNATURE_VERSION,
};
use kolo_core::{JournalEntryV3, JournalLineV3, LedgerId, Money, Timestamp};

let id = |text: &str| text.parse::<LedgerId>().expect("canonical .NET GUID");

let entry = JournalEntryV3 {
    id: None,
    hash: None,
    sequence_number: 1,
    reference: "INV-100".into(),
    description: "Sale of goods".into(),
    previous_hash: GENESIS_HASH.into(),
    source: "API".into(),
    is_reversal: false,
    signature_version: SIGNATURE_VERSION.into(),
    organisation_id: Some(id("11111111-2222-3333-4444-555555555555")),
    book_id: id("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"),
    key_id: Some("dev-key".into()),
    created_by_user_id: "user-1".into(),
    created_by_user_name: None,
    approved_by_user_id: None,
    approved_at: None,
    reversed_entry_id: None,
    reversal_reason: None,
    correlation_id: None,
    request_ip: None,
    user_agent: None,
    entry_date: Timestamp::UNIX_EPOCH,
    created_at: Timestamp::UNIX_EPOCH,
    lines: vec![JournalLineV3 {
        id: id("00000000-0000-0000-0000-00000000000a"),
        account_id: id("00000000-0000-0000-0000-000000000001"),
        amount: "12.50".parse::<Money>().expect("decimal money"),
        is_debit: true,
        currency: "NGN".into(),
        balance_before: "0.00".parse::<Money>().expect("decimal money"),
        balance_after: "12.50".parse::<Money>().expect("decimal money"),
        description: Some("memo".into()),
        created_by_user_id: None,
        metadata_json: None,
        account_type: None,
    }],
    metadata: None,
};

let preimage = build_v3_preimage(&entry);
let hash = compute_entry_hash_v3(&entry, b"kolo-v3-test-key");
assert_eq!(preimage.split('|').count(), 22);
assert_eq!(hash.len(), 64);
```

Money and timestamps are fixed-point/UTC values with explicit .NET formatting:

```rust
let amount: Money = "123.4500".parse().expect("decimal money");
assert_eq!(amount.format_f8(), "123.45000000"); // preimage/display scale
assert_eq!(amount.round_to(2).expect("round").to_plain_string(), "123.45");

let at = Timestamp::parse_dotnet_o("2024-01-01T00:00:00.1234567Z")
    .expect("UTC .NET O timestamp");
assert_eq!(at.format_dotnet_o(), "2024-01-01T00:00:00.1234567Z");
```

`Money` serialises as a JSON string, never a number. `JournalEntryV3` is
exported at the crate root; the hash helpers live under `kolo_core::hash`.

## Architecture

`kolo-core` is a leaf among the workspace crates. It may import only `std` and
its external dependencies (`async-trait`, `base64`, `serde`, `serde_json`,
`thiserror`, `hmac`, `sha2`); it may not import `kolo-service`,
`kolo-store-*` or `kolo-server` (A6).

```text
kolo-service ────────┐
kolo-store-postgres ─┤
kolo-server ─────────┼──▶ kolo-core
kolo-app ────────────┤     domain · records · hash · ports
kolo-jobs ───────────┤     reads · audit · action · config · errors
kolo-ffi ────────────┘
```

This crate has no executable runtime loop: it supplies the traits and pure
functions, while `kolo-service` executes actions and a store crate supplies the
ports. The only concrete "runtime" pieces here are the small adapters in
`ports.rs` (`SystemClock`, `FixedClock`, `MonotonicIdSource`, `FixedIdSource`,
`StaticAuthz`, `NoopAuditSink`, `RecordingAuditSink`, `StaticHashKeyProvider`,
`MapHashKeyProvider`).

## Folder structure

```text
crates/kolo-core/
├── Cargo.toml              external dependencies only; no workspace crate deps
└── src/
    ├── lib.rs              public module tree, re-exports and MAX_PAGE_SIZE
    ├── action.rs           Action/ActionContext/Handler traits and JSON adapter
    ├── audit.rs            pure chain, hash and balance verification
    ├── config.rs           LedgerConfig and LedgerFeatures runtime flags
    ├── error.rs            KoloError variants, stable codes and redaction
    ├── ports.rs            storage/read/audit/period/clock/id/authz/key traits
    ├── reads.rs            balance modes, filters, keyset cursors, read rows
    ├── records.rs          Principal, Account, JournalEntryV3/LineV3, balance audit
    ├── domain/
    │   ├── mod.rs          domain module declarations
    │   ├── ids.rs          128-bit LedgerId with .NET Guid field ordering
    │   ├── money.rs        i128 fixed-point Money and F8 rendering
    │   └── time.rs         UTC Timestamp and .NET "O" formatting
    └── hash/
        └── mod.rs          the only v3 preimage/HMAC implementation
```

## Key types and entry points

| Type / entry point | File | Responsibility |
|---|---|---|
| `Money` | `src/domain/money.rs` | Fixed-point `i128` value with explicit scale, banker's `round_to`, half-away-from-zero `format_f8`, decimal-string serde. |
| `Timestamp` | `src/domain/time.rs` | UTC nanoseconds, .NET `"O"` parse/format, .NET tick conversion, `month_start_utc`. |
| `LedgerId` | `src/domain/ids.rs` | 16-byte GUID with .NET `Guid.CompareTo` field ordering and canonical lowercase string form. |
| `JournalEntryV3`, `JournalLineV3` | `src/records.rs` | The record shape consumed by the v3 preimage; line balances are mandatory. |
| `Principal` | `src/records.rs` | Trusted actor, organisation and permissions; never populated from a request DTO. |
| `Account`, `NewAccount`, `AccountType` | `src/records.rs` | Chart-of-accounts row/input types and the five account classes. |
| `Action`, `ActionContext`, `Handler`, `ActionHandler` | `src/action.rs` | Typed use case, explicit dependency bundle, object-safe dispatcher boundary. |
| `KoloStore`, `JournalStore`, `LedgerReadStore`, `LedgerAuditStore`, `PeriodStore` | `src/ports.rs` | Persistence, atomic journal append, read, audit and period/book contracts. |
| `Clock`, `IdSource`, `Authz`, `AuditSink`, `HashKeyProvider` | `src/ports.rs` | Time, identity, permission, audit and HMAC-key ports plus reference adapters. |
| `build_v3_preimage`, `compute_entry_hash_v3`, `compute_v3_hex`, `GENESIS_HASH` | `src/hash/mod.rs` | The single 22-part v3 preimage and HMAC-SHA256 implementation. |
| `verify_chain`, `verify_integrity`, `AuditReport`, `AuditFailureKind` | `src/audit.rs` | Pure verification of sequence, `previous_hash`, stored hash and balance drift; never repairs. |
| `BalanceQuery`, `BalanceReading`, `BalanceMode`, `JournalPageRequest`, `JournalFilter`, `JournalCursor` | `src/reads.rs` | Read contracts, keyset pagination and C#-compatible cursor shape. |
| `balance_from_snapshot`, `natural_balance` | `src/reads.rs` | Pure snapshot+delta arithmetic and debit-positive to natural-balance conversion. |
| `LedgerConfig`, `LedgerFeatures` | `src/config.rs` | Startup validation and runtime opt-out flags (all default on). |
| `KoloError` | `src/error.rs` | Stable error variants/codes and identifier redaction. |
| `MAX_PAGE_SIZE` | `src/lib.rs` | Hard list-read cap of 100; deployments may lower it, never raise it. |
| `recompute_entry_balances` | `src/records.rs` | Reports stored balance drift; does not write a repair. |

## Conventions and invariants

- **A6 — layer DAG.** `kolo-core` must not depend on `kolo-service`,
  `kolo-store-*` or `kolo-server`. The crate manifest has no such dependency,
  and A6 checks every crate manifest.
- **A8 — money boundary.** No `f64` in core code. `Money` is fixed-point, and
  its `Serialize`/`Deserialize` are string-only; never introduce a numeric
  money representation.
- **A9 — hash authority.** All preimage construction and HMAC work stays in
  `kolo-core/src/hash/`. Outside that directory, code may not import/use
  `hmac`/`sha2`/`Hmac`/`Sha256`, call `compute_v3`/`compute_v3_hex`, or contain
  the literal `HMAC-SHA256`; service/server code also may not construct
  `previous_hash`/`signature_version`. `build_v3_preimage` is public for
  verification/diagnostics, not for callers to assemble hashes elsewhere.
- **A10 — tenancy.** Tenant scope lives in `Principal`/`ActionContext`, never in
  a request command DTO. `records.rs` repeats this rule for `Account` and
  `NewAccount`.
- **A11 — no ambient identity.** Pass `ActionContext` explicitly. Do not add
  thread-locals, `static mut`, or process-wide `OnceCell`/`OnceLock` holding a
  principal, tenant or pool.
- **A13 — feature flags.** `LedgerFeatures` flags default on and may only
  disable non-invariants. `LedgerConfig::validate` refuses an empty schema, a
  zero page size, and multi-tenant permission bypass without delegated authz.
  A13 checks the `Default` values in `config.rs`.
- Rules A1–A5, A7 and A12 target the service/module layout and are not
  separately enforced against core.

Additional rules a contributor must keep:

- **One hash implementation, one writer.** Do not add a second hash path or a
  new signature version. The writer emits v3; legacy v1/v2 preimages exist only
  for verification of migrated rows (`build_legacy_preimage`,
  `compute_legacy_entry_hash`).
- **No silent repair.** `verify_chain`, `verify_integrity` and
  `recompute_entry_balances` report failures/drift; they never rewrite history.
- **Use .NET ordering.** `LedgerId::compare_dotnet` is required for GUID
  ordering; raw-byte or string ordering changes the hash. Use
  `Timestamp::parse_dotnet_o`/`format_dotnet_o` for wire timestamps.
- **Rounding is deliberate.** `Money::round_to` is banker's rounding (half to
  even), matching `Math.Round(..., ToEven)`. `Money::format_f8` rounds half
  away from zero, matching `decimal.ToString("F8")`. Do not swap them.
- **Known gap: id source.** `MonotonicIdSource` is a process-local monotonic
  scaffold, not UUIDv7; `ports.rs` says so explicitly. Hosts may supply another
  `IdSource`.
- **Known gap: digit cap.** `Money::MAX_TOTAL_DIGITS = 20` is declared and
  documented, but `Money::parse` currently enforces only `scale <= 18` and the
  `i128` range; the 20-total-digit cap is not checked there.
- **Documentation drift.** `docs/HASH-SPEC-v3.md` still names a hash-local
  `format_money_f8` and says legacy preimages are absent. The code uses
  `Money::format_f8` (half-away-from-zero) and includes legacy preimages for
  verification only. Treat `hash/mod.rs` and its tests as authoritative.

## Testing

```bash
# This crate only
cargo test -p kolo-core

# The known-answer v3 vector and the money/time rules
cargo test -p kolo-core known_answer_hmac_vector_matches_independent_python_hmac
cargo test -p kolo-core money::tests
cargo test -p kolo-core domain::time::tests

# Workspace checks that cover this crate
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p kolo-archtests

# Cross-crate hash gate (from the workspace root; corpus path is explicit)
KOLO_CORPUS_PATH="$PWD/tests/differential/corpus.jsonl" \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture
```

The core unit tests are pure; `rusty-money` is a dev-dependency used only as a
rounding cross-check. No database, network or environment is needed.

## Related crates and docs

- [`kolo-service`](../kolo-service/README.md) — registry, dispatcher and all
  operations; depends on this crate.
- [`kolo-store-postgres`](../kolo-store-postgres/README.md) — implements the
  storage/read ports with Postgres.
- [`kolo-conformance`](../kolo-conformance/README.md) — replays the C# oracle
  corpus against `kolo_core::hash`.
- [`kolo-archtests`](../kolo-archtests/README.md) — source-level A1–A13/P1
  enforcement.
- [`docs/ARCHITECTURE.md`](../../docs/ARCHITECTURE.md) — layers, action shape
  and the architecture rules.
- [`docs/HASH-SPEC-v3.md`](../../docs/HASH-SPEC-v3.md) — the 22-part preimage
  specification (see the documentation-drift note above).
- [`docs/HASH-STATUS.md`](../../docs/HASH-STATUS.md) — oracle corpus status.
- [`../../README.md`](../../README.md) — workspace quick start and crate map.
