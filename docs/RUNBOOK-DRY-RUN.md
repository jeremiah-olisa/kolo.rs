# Runbook dry run — non-author checklist

Purpose: prove that a person who did **not** write the runbook or the scripts
can execute the go-live package without private knowledge. This is the **only
human-only sign-off item** in the go-live package: an automated agent can
produce every other piece of evidence, but this checklist must be executed and
signed by a second person.

Do not ask the author for help during the dry run. Note every ambiguity; an
ambiguity is a failure of the runbook, not of the reader.

- **Dry-run executor (non-author):** ______________________
- **Date (UTC):** ______________________
- **Build SHA:** ______________________
- **Environment:** ______________________
- **Author (not present during the dry run):** ______________________

---

## 0. Before you start

- [ ] You have a clean checkout. Record `git rev-parse HEAD` in the **Build
      SHA** field above before you start, and use only that build.
- [ ] You have `git`, `python3`, Docker with Compose, and either `psql`/`pg_dump`
      or the `kolo-pg16` container (the scripts fall back to it). `cargo` is
      needed for the gate commands. `just` is optional: every `just <target>`
      has its underlying command in these documents.
- [ ] You have a Postgres URL for the staging/test source.
- [ ] You have read `docs/RUNBOOK.md` once end to end.
- [ ] You have **not** been given verbal instructions beyond this checklist.

Record any missing access here:

______________________________________________________________________

## 1. Documents exist and are complete

- [ ] `docs/RUNBOOK.md` exists and has no unresolved markers (`TODO`, `TBD`,
      `FIXME`, `XXX`).
- [ ] `docs/MIGRATION-GUIDE.md` documents both Path A and Path B.
- [ ] `docs/ERROR-CATALOGUE.md` lists 11 codes including `unauthorized` 401.
- [ ] `docs/GO-NO-GO.md` has named fields for date, build SHA, gates, evidence,
      decision and approver.
- [ ] `docs/evidence/README.md` explains all three evidence file types.
- [ ] `docs/RUNBOOK-DRY-RUN.md` is this file.

Command:

```bash
grep -rniE 'TODO|TBD|FIXME|XXX' docs/RUNBOOK.md docs/MIGRATION-GUIDE.md \
  docs/ERROR-CATALOGUE.md docs/GO-NO-GO.md docs/evidence/README.md
```

Expected: no output. Anything printed is a failure.

- [ ] No unresolved markers found.

## 2. Preconditions are checkable

Open `docs/RUNBOOK.md` §1 and verify each precondition can actually be checked:

- [ ] P1/P2 point at a command and a CI artifact.
- [ ] P3 points at a restore evidence file.
- [ ] P4 points at two rollback evidence files with elapsed < 900 s.
- [ ] P5 points at this signed dry run.
- [ ] P6–P10 each have a named artefact or owner.

- [ ] Every precondition is checkable without asking the author.

## 3. Restore drill

Run the clean-source drill. The empty `KOLO_SOURCE_URL` is what selects clean
mode; without it the script drills the default source database instead. Clean
mode rebuilds `kolo_restore_source` from migrations `0001..0004`, `0006`–`0008` plus the demo
seed, proves the source has zero violations, then dumps and restores it. Clean
mode proves this checklist is executable (the procedure gate); it is **not**
production restore evidence, because its demo hashes are synthetic. For
`GO-NO-GO.md` O1, run source mode against the real database:

```bash
KOLO_SOURCE_URL="" bash scripts/backup-restore.sh
```

To drill a real database instead (for example a staging backup), point
`KOLO_SOURCE_URL` at it. A pre-existing violation is allowed in this mode: the
restore must reproduce it exactly.

```bash
KOLO_SOURCE_URL='postgres://postgres:<password>@host:5439/staging' \
KOLO_RESTORE_DB='kolo_restore_staging' \
  bash scripts/backup-restore.sh
```

Replace `<password>` with the real password (or export `PGPASSWORD` and omit it
from the URL). Nothing in this repository contains a production credential.

Record:

| Item | Value |
|---|---|
| Exit status | |
| Printed `PASS`/`FAIL` line | |
| Evidence file path | |
| Mode (`clean` or `source`) | |
| Dump SHA-256 | |
| `timings_seconds.restore` | |
| `within_budget` | |
| `integrity.violations_total` | |
| `row_counts_match` | |
| `table_content_sha256_match` | |
| `dump_sha256_match` | |
| `integrity.all_metrics_match_source` | |

Verify the evidence file:

- [ ] It is valid JSON (`python3 -m json.tool <file>`).
- [ ] `status` is `PASS`.
- [ ] `mode` is `clean` for the gate run.
- [ ] All seven tables have `match: true`.
- [ ] `table_content_sha256_match` is `true`.
- [ ] `within_budget` is `true`.
- [ ] `dump_sha256_match` is `true` (canonical dump round-trip).
- [ ] `integrity.all_metrics_match_source` is `true`; in `clean` mode
      `integrity.violations_total` and `integrity.all_metrics_total` are `0`.
      In `source` mode, both sides must show the same (possibly non-zero) count.
- [ ] The source password is redacted in `source_url`.
- [ ] The `dump_sha256` in the JSON matches the printed value.

- [ ] Restore drill passed.
- [ ] If it failed, the failure is written down and the run is a **NO-GO**.

## 4. Rollback rehearsal

Run the rehearsal against the clean source created by §3 (or against the same
`KOLO_SOURCE_URL` you used there):

```bash
KOLO_SOURCE_URL='postgres://postgres:<password>@127.0.0.1:5439/kolo_restore_source' \
  bash scripts/rollback-rehearsal.sh
```

The local container trusts loopback, so `postgres:postgres` also works; any
password-enforcing host needs `<password>` replaced with the real value. If you
ran §3 in source mode, use the **same** source URL here in the editable form:

```bash
KOLO_SOURCE_URL='postgres://postgres:<password>@<host>:5439/<database>' \
  bash scripts/rollback-rehearsal.sh
```

If you prefer, `scripts/non-author-dry-run.sh` executes §3 and §4 for you,
validates both evidence files, and writes `dry-run-<UTC>.json`, signed when
`KOLO_DRY_RUN_SSH_KEY` or `KOLO_DRY_RUN_GPG_KEY` is set. Untracked files under
`docs/evidence/` do not block it, so you may run it before or after the manual
steps. Any other uncommitted change aborts the run; use
`KOLO_DRY_RUN_ALLOW_DIRTY=1` only for a non-release rehearsal, and note that the
artifact then records `build_dirty: true`. It does not answer §5–§9: you still
have to read the runbook and complete the tabletop sections, and only a human
can provide the signature.

Record:

| Item | Value |
|---|---|
| Exit status | |
| Printed `PASS`/`FAIL` line | |
| Evidence file path | |
| `elapsed_seconds` | |
| `within_budget` | |
| `sentinel.present_after_write` | |
| `sentinel.present_after_restore` | |
| `timings_seconds.restore` | |
| `integrity.violations_total` | |
| `integrity.journal_chain_matches_baseline` | |
| `integrity.audit_chain_matches_baseline` | |

Verify:

- [ ] It is valid JSON.
- [ ] `status` is `PASS`.
- [ ] `elapsed_seconds` ≤ 900.
- [ ] `sentinel.present_after_write` is `1` and `present_after_restore` is `0`.
- [ ] All seven row counts match.
- [ ] `integrity.violations_total` is `0` (no new hard failures).
- [ ] `integrity.journal_chain_matches_baseline` is `true`.
- [ ] `integrity.audit_chain_matches_baseline` is `true`.

- [ ] Rollback rehearsal passed.

## 5. Tabletop: walk the cutover table

Without executing anything destructive, read `docs/RUNBOOK.md` §2 and answer:

| Question | Answer |
|---|---|
| What exactly happens at T-60m? | |
| What is the abort criterion at T-30m? | |
| Which check gates T-15m? | |
| What are the T+15m thresholds? | |
| Who declares rollback? | |
| What is the rollback time budget? | |

- [ ] You can answer all six from the runbook alone.

## 6. Tabletop: rollback

Read `docs/RUNBOOK.md` §3 and state, in your own words:

- [ ] The first action after deciding to roll back.
- [ ] Why the restore uses `--single-transaction`.
- [ ] What is **never** done to a hash.
- [ ] What evidence is captured before cleanup.

## 7. Tabletop: error handling

Open `docs/ERROR-CATALOGUE.md` and answer:

| Code | Retry? | Action |
|---|---|---|
| `timeout` | | |
| `integrity_violation` | | |
| `unauthorized` | | |
| `period_locked` | | |

- [ ] You can answer without guessing.
- [ ] You know which single code forbids automatic retry.

## 8. Deviations and ambiguities

List everything that was unclear, missing, wrong, or required private knowledge.
Use extra pages if needed.

| # | Where | Problem | Suggested fix |
|---|---|---|---|
| 1 | | | |
| 2 | | | |
| 3 | | | |

- [ ] No open ambiguity remains, **or** the author has fixed it and you re-ran
      the affected step.

## 9. Verdict

- [ ] **PASS** — a non-author can execute the package as written; both scripts
      pass; no unresolved ambiguity; timings within budget.
- [ ] **FAIL** — at least one step failed, an ambiguity remains, or a timing is
      over budget.

Notes:

______________________________________________________________________

______________________________________________________________________

## 10. Signature

By signing, I confirm I performed this dry run as a non-author, used only the
written package, and recorded the result truthfully.

| Field | Value |
|---|---|
| Name | |
| Role | |
| Date/time (UTC) | |
| Signature | |

Sign `docs/evidence/dry-run-<UTC>.json` with your own key (the runner does this
when `KOLO_DRY_RUN_SSH_KEY` or `KOLO_DRY_RUN_GPG_KEY` is set), record the scheme
and fingerprint below, and attach this page plus the artifact to
`docs/GO-NO-GO.md` §5. A missing signature is an automatic **NO-GO**.
