# AC5.6 owner waiver

| Field | Value |
|---|---|
| Date (UTC) | 2026-12-05 |
| Build under test | `97370f0` (evidence), `9a85d4d` (release tree) |
| Owner | Jeremiah Olisa — repository author and release owner |

## Decision

The owner directed that AC5.6 be satisfied by an independent **agent-executed**
dry run for this release, because no eligible non-author human is available.
This is an explicit **owner waiver** of the non-author human signature
requirement. It is **not** a signature, and it would not satisfy the original
AC5.6 text without this waiver.

## What was executed

- `scripts/non-author-dry-run.sh` with `KOLO_DRY_RUN_REVIEWER_KIND=agent` at
  build `97370f0`: `docs/evidence/dry-run-20261205T063809Z.json`.
  Restore PASS 17 s, rollback PASS 36 s, `build_dirty: false`, unsigned.
- Four independent agent reviews of `docs/RUNBOOK-DRY-RUN.md`, each executed
  cold. The final review returned **PASS** after the maintenance-probe fixes:
  read-only probe fails as documented, self-excluded writer count is 0, the
  `PGOPTIONS` reset succeeds, and the post-reset probe succeeds.
- The author's own run under `jeremiaholisa453+non@gmail.com` is **not** used.
  Self-signing under a mailbox alias is rejected by the runner
  (`normalise_email` strips `+tag`) and would defeat the control.

## Residual risk

The runbook has been executed cold by independent agents and by its author, but
not by a disinterested human. If a second person becomes available, run the
one command in `docs/RUNBOOK-DRY-RUN.md` and replace this waiver with their
signed artifact.

## Authority

Owner instruction in-session, 2026-12-05: proceed without a second human.
This waiver applies to this release record only; it does not change the
default rule for future releases.
