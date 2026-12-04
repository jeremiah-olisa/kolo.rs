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

gate-all: check gate-rls gate-perf
