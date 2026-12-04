default:
    just --list

fmt:
    cargo fmt --all

lint:
    cargo clippy --workspace --all-targets -- -D warnings

test:
    cargo test --workspace

arch:
    cargo test -p kolo-archtests

check:
    cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace

gate-rls:
    ./scripts/gate-rls.sh

gate-perf:
    KOLO_STRICT_PERF=1 cargo test -p kolo-store-postgres --test perf_envelope -- --test-threads=1 --nocapture

gate-openapi:
    ./scripts/check-openapi.sh

gate-schema:
    ./scripts/gate-schema-parity.sh

gate-docker:
    ./scripts/gate-docker.sh

gate-diff:
    ./scripts/gate-diff.sh

gate-explain:
    cargo test -p kolo-store-postgres --test explain_plans -- --nocapture

# Rewrite the committed R-DX-04 plans (explicit; the gate itself writes to temp).
refresh-explain:
    KOLO_EXPLAIN_EVIDENCE_DIR=docs/evidence/explain cargo test -p kolo-store-postgres --test explain_plans -- --nocapture

gate-restore:
    ./scripts/backup-restore.sh

gate-rollback:
    ./scripts/rollback-rehearsal.sh

# Release evidence pack: static gates, optional DB/perf/docker gates, artifact ingest.
release-evidence:
    ./scripts/release-evidence.sh

# Non-author runbook dry run (AC5.6). Requires KOLO_DRY_RUN_EXECUTOR,
# KOLO_DRY_RUN_EXECUTOR_EMAIL, KOLO_DRY_RUN_ATTEST_NON_AUTHOR=1 and a signing key.
dry-run:
    ./scripts/non-author-dry-run.sh

# Every gate. Requires Docker, Node, .NET 10 and a local Postgres for diff/explain.
gate-all: check arch gate-openapi gate-schema gate-rls gate-explain gate-diff gate-docker gate-perf
