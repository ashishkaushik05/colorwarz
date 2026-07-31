FROM rust:1.91-bookworm AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock* ./
COPY src ./src
COPY "Chain Reaction.dc.html" ./
RUN cargo build --release

FROM debian:bookworm-slim
WORKDIR /app
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/colorwarz-backend /usr/local/bin/colorwarz-backend
ENV HOST=0.0.0.0
ENV PORT=3000
EXPOSE 3000
CMD ["colorwarz-backend"]
