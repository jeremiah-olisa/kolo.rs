# Go / no-go sign-off

One sheet per cutover attempt. This sheet is the only authority to start the
window. An unsigned or partially completed sheet is a **NO-GO**.

> **No self-approval.** The approver must not be the author of the change or the
> person executing the cutover. The non-author dry run in §5 is a **human-only**
> item: an agent can generate evidence, but a second person must execute and
> sign it.

## 1. Identification

| Field | Value |
|---|---|
| Cutover date (UTC) | |
| Window start (T-0, UTC) | |
| Target environment | staging / production (circle one) |
| Release build SHA | |
| Release tag / image digest | |
| Database target (host:port/db) | |
| Service base URL | |
| Cutover owner | |
| Rollback owner | |
| Observer | |
| Approver (not author) | |
| Ticket / change record | |

## 2. Build and test gates

Every row must be checked with a link to the run, not a verbal claim.

Generate the reproducible part in one pass: `bash scripts/release-evidence.sh`
(static gates, DB gates when `KOLO_TEST_DATABASE_URL` is set, and ingestion of
the committed restore/rollback/differential/explain artifacts). It writes
`docs/evidence/release-<sha12>-<UTC>.json`, which is the evidence link for
G1–G11. Add `--with-perf` on a quiet host and `--with-docker` for the packaging
gate.

| # | Gate | Command / source | Evidence link | Pass |
|---|---|---|---|---|
| G1 | Format | `cargo fmt --all -- --check` | | [ ] |
| G2 | Lint | `cargo clippy --workspace --all-targets -- -D warnings` | | [ ] |
| G3 | Unit + arch + integration | `cargo test --workspace` | | [ ] |
| G4 | Architecture rules A1–A19 | `cargo test -p kolo-archtests` | | [ ] |
| G5 | Hash corpus 10,240/10,240 | conformance run | | [ ] |
| G6 | Golden fixtures 200/200 | `golden_200` run | | [ ] |
| G7 | Differential replay 100% row equality | replay run | | [ ] |
| G8 | RLS / append-only from `psql` | `scripts/gate-rls.sh` | | [ ] |
| G9 | Performance p95 `record_entry` < 25 ms | `just gate-perf` | | [ ] |
| G10 | 28/28 operations registered | `GET /health` | | [ ] |
| G11 | Error catalogue matches code | `docs/ERROR-CATALOGUE.md` review | | [ ] |
| G12 | C ABI: versioned ABI, no panic across the boundary, header drift clean | `cargo test -p kolo-ffi`; `scripts/check-ffi-header.sh` | | [ ] |
| G13 | Fuzz: 10k malformed inputs, 0 panics/aborts | `scripts/ffi-fuzz.sh` | | [ ] |
| G14 | Behavioural parity `P >= 0.90`, every mandatory family 1.00 | `scripts/check-parity.py` | | [ ] |
| G15 | NuGet package with the native asset; package-only consumer smoke | `kolo.net/tools/pack-nuget.sh`; `Kolo.Rust.Client.PackageSmoke` | | [ ] |
| G16 | Million-row EXPLAIN: index scans, no seq scan on the large tables | `explain_plans t_exp_001` | | [ ] |
| G17 | Account policies/paths schema applied and verified | migrations `0007`, `0008` | | [ ] |

## 3. Operational evidence

| # | Item | Required value | Evidence file | Pass |
|---|---|---|---|---|
| O1 | Backup + restore drill | `status: PASS`, row counts match, integrity 0 | `docs/evidence/restore-<timestamp>.json` | [ ] |
| O2 | Rollback rehearsal #1 | `status: PASS`, `elapsed_seconds < 900` | `docs/evidence/rollback-<timestamp>.json` | [ ] |
| O3 | Rollback rehearsal #2 (T-24h) | `status: PASS`, `elapsed_seconds < 900` | `docs/evidence/rollback-<timestamp>.json` | [ ] |
| O4 | Integrity of cutover DB | `audit.verify_integrity` → `failures: []` | operation output | [ ] |
| O5 | Key ring matches data | `KOLO_HMAC_KEY_RING` / `KOLO_HMAC_KEY_ID` recorded | startup/health log | [ ] |
| O6 | Dev key refused under production | startup refuses `KOLO_ENV=production` + dev key | startup log | [ ] |
| O7 | Smoke suite rehearsed | 12/12 checks on staging | smoke log | [ ] |
| O8 | Dual-writer topology confirmed | C# → DB-A; Rust → DB-B, no shared schema | topology diagram / config | [ ] |
| O9 | Maintenance mode tested | a write is refused while read-only (role procedure in `docs/RUNBOOK.md` §2) | maintenance log | [ ] |
| O10 | On-call and escalation | names and numbers in the ticket | ticket | [ ] |

## 4. Documentation gates

| # | Item | File | Pass |
|---|---|---|---|
| D1 | Runbook complete, no unresolved markers | `docs/RUNBOOK.md` | [ ] |
| D2 | Migration guide (Path A + B) | `docs/MIGRATION-GUIDE.md` | [ ] |
| D3 | Error catalogue (11 codes) | `docs/ERROR-CATALOGUE.md` | [ ] |
| D4 | Evidence guide | `docs/evidence/README.md` | [ ] |
| D5 | Dry-run checklist available | `docs/RUNBOOK-DRY-RUN.md` | [ ] |

## 5. Non-author dry run (human sign-off)

The dry run must be performed by someone who did not write the runbook or the
scripts. It is the **only** item that cannot be completed by an automated agent.

| Field | Value |
|---|---|
| Dry-run date (UTC) | |
| Dry-run executor (non-author) | |
| Build SHA used | |
| `scripts/backup-restore.sh` status | |
| Restore elapsed (s) | |
| `scripts/rollback-rehearsal.sh` status | |
| Rollback elapsed (s) | |
| Evidence files produced | |
| Deviations found | |
| Verdict (pass / fail) | |
| Signature | |
| Owner waiver (this release only) | `docs/evidence/AC5.6-OWNER-WAIVER.md` — agent-executed dry run, no human signature |

Dry-run checklist: `docs/RUNBOOK-DRY-RUN.md`.

Accepted signature: `docs/evidence/dry-run-<UTC>.json` signed with the
executor's key (`ssh-keygen -Y sign` or `gpg --detach-sign`). Record the scheme
and fingerprint in the Signature row and attach the `.sig`/`.asc` file. A typed
name alone is not a signature.

An **agent review** (`executor.kind: agent`) may be attached as supporting
evidence that the package is executable, but it is not this signature and does
not close AC5.6. The dry-run runner refuses an author as executor in both cases.

## 6. Decision

Circle one. Conditions may attach to a GO; an unresolved integrity or
dual-writer issue forces NO-GO.

| Field | Value |
|---|---|
| Decision | **GO** / **NO-GO** |
| Conditions (if any) | |
| Decision date/time (UTC) | |
| Approver name | |
| Approver signature | |
| Cutover owner acknowledgement | |
| Next review | |

### Automatic NO-GO triggers

- Any hash/row difference in the final differential.
- Any non-empty `audit.verify_integrity` failure.
- Restore or rollback rehearsal ≥ 900 s.
- Missing non-author dry-run signature, unless a signed owner waiver is recorded in `docs/evidence/AC5.6-OWNER-WAIVER.md`.
- Any dual-writer path (both implementations writing one schema).
- Any unsigned gate in §2–§4.
- No named rollback owner.

## 7. Post-cutover sign-off (T+60m)

| Field | Value |
|---|---|
| `audit.verify_integrity` at T+15m | |
| Error rate at T+15m | |
| p95 `record_entry` at T+15m | |
| Incidents opened | |
| Evidence links | |
| Final verdict (stay / rollback) | |
| Approver signature | |
