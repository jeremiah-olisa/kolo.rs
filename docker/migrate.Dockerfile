# syntax=docker/dockerfile:1
#
# One-shot migration image. The official Postgres image already ships the
# matching `psql` client; the SQL files are applied with `psql -f` because they
# contain their own transaction control (so `sqlx migrate` must not be used).

FROM postgres:16-alpine

WORKDIR /kolo

COPY crates/kolo-store-postgres/migrations /migrations/postgres
COPY scripts/docker-migrate.sh /usr/local/bin/docker-migrate
COPY scripts/seed-demo.sql /seed/seed-demo.sql

RUN chmod +x /usr/local/bin/docker-migrate

ENTRYPOINT ["/usr/local/bin/docker-migrate"]
