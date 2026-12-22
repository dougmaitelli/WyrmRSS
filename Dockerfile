FROM rust:1-bookworm AS chef
RUN cargo install --locked cargo-chef
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
RUN cargo build --release -p wyrm_server

FROM debian:bookworm-slim AS runtime
LABEL org.opencontainers.image.source="https://github.com/wyrmrss/WyrmRSS"
RUN apt-get update \
  && apt-get install -y --no-install-recommends libpq5 ca-certificates \
  && rm -rf /var/lib/apt/lists/* \
  && groupadd -r wyrm && useradd -r -g wyrm wyrm \
  && install -d -o wyrm -g wyrm -m 0700 /app/data
COPY --from=builder /app/target/release/wyrm-server /usr/local/bin/wyrm-server
WORKDIR /app

USER wyrm

EXPOSE 3001

ENTRYPOINT ["wyrm-server"]
