# syntax=docker/dockerfile:1
#
# kolo-server runtime image.
#
# `rust-toolchain.toml` pins the `stable` channel, so the builder tracks the
# same channel (`rust:bookworm`, the stable Debian bookworm image) instead of a
# hard-coded version.
#
# The runtime base is distroless: no shell, no package manager, no libc
# development files. Only the release binary is copied out of the builder, so
# the final image contains no source tree and no toolchain.

FROM rust:bookworm AS builder

WORKDIR /src

# Copy the workspace manifests and sources. `.dockerignore` keeps `target`,
# `.git`, `graphify-out` and `docs/evidence` out of the build context.
COPY Cargo.toml Cargo.lock rust-toolchain.toml rustfmt.toml clippy.toml ./
COPY crates ./crates

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/rustup \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p kolo-app \
    && cp /src/target/release/kolo-server /usr/local/bin/kolo-server

FROM gcr.io/distroless/cc-debian12:nonroot

# Distroless `nonroot` runs as uid/gid 65532 and has no shell. The binary links
# only glibc/libgcc, both present in the `cc` variant.
COPY --from=builder /usr/local/bin/kolo-server /usr/local/bin/kolo-server

# Documentation only: the address the binary listens on is `KOLO_BIND`
# (default 127.0.0.1:8080). Compose sets it to 0.0.0.0:8080.
EXPOSE 8080

# There is intentionally no HEALTHCHECK: distroless has no shell, curl or wget,
# and `kolo-server` has no `--health` sub-command. Readiness is the HTTP
# `/health` route, polled by `scripts/gate-docker.sh` and by any orchestrator
# that runs an external prober. See docker-compose.yml.
USER nonroot:nonroot

ENTRYPOINT ["/usr/local/bin/kolo-server"]
