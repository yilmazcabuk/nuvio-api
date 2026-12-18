# Nuvio API (Rust / Axum — Self-Hosted)

High-performance, single-binary rewrite of `nuvio-backend` built with **Rust + Axum + PostgreSQL 17** using strict **Clean Architecture**. Replaces the 8+ container self-hosted Supabase stack with a 2-container deployment (`nuvio-api` + `postgres:17-alpine`).

## Architecture

```text
crates/domain           Pure entities, value objects, DomainError (zero HTTP/DB/OpenAPI/serde)
     ▲
crates/application      Use cases (Auth, Profiles, Storage, Sync, Trackers, Maintenance) + outbound ports
     ▲
┌────┴──────────────────────┐
crates/infrastructure       crates/api
(sqlx Postgres repos,       (thin Axum handlers, utoipa OpenAPI DTOs,
 Argon2id, JWT, LocalFS)     security headers, request-id, composition root in main.rs)
```

## Quick Start (Self-Hosted Docker Compose)

```sh
cp .env.example .env
# Edit .env and set a strong JWT_SECRET (32+ random characters)
docker compose up -d --build
```

- Interactive OpenAPI 3.1 docs: `http://localhost:8080/docs`
- OpenAPI JSON spec: `http://localhost:8080/openapi.json`
- Discovery endpoint: `http://localhost:8080/.well-known/nuvio`
- Health check: `http://localhost:8080/v1/health`

## Local Development

```sh
cargo test --workspace
cargo run --bin nuvio-api
```
