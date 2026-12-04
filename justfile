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
