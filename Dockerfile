# Multi-stage build with cargo-chef for fast cached builds and tiny runtime image
FROM lukemathwalker/cargo-chef:latest-rust-1 AS chef
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
RUN cargo build --release --bin nuvio-api

FROM gcr.io/distroless/cc-debian12:nonroot AS runtime
WORKDIR /app
COPY --from=builder /app/target/release/nuvio-api /usr/local/bin/nuvio-api
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/nuvio-api"]
