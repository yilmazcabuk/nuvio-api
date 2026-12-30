# Nuvio API (Rust / Axum — Self-Hosted)

High-performance, single-binary rewrite of `nuvio-backend` built with **Rust + Axum + PostgreSQL 17** using strict **Clean Architecture**. Replaces the 8+ container self-hosted Supabase stack with a 2-container deployment (`nuvio-api` + `postgres:17-alpine`).

## Architecture

| Crate | Responsibility |
| --- | --- |
| `crates/domain` | Entities, value objects, validation, playback permissions and room events |
| `crates/application` | Use cases, access checks and outbound interfaces for repositories, storage, authentication and real-time streams |
| `crates/infrastructure` | PostgreSQL, Argon2id, JWT, local files and in-memory broadcast channels |
| `crates/api` (`nuvio-http`) | Axum routes, OpenAPI, request extraction, HTTP responses and WebSocket frames |
| `crates/server` (`nuvio-api`) | Configuration, dependency wiring, migrations, maintenance and server lifetime |

The HTTP and infrastructure crates depend independently on the application and domain.
Only the server brings both adapters together. Its `compose` function builds the same
router for production and HTTP tests. Requests share the services through one `Arc`.

Party and voice streams carry typed events. The HTTP layer encodes them for clients.
The in-memory hubs share one event across subscribers and release the channel when the
last listener disconnects. A lagging socket disconnects because it may have missed
a membership change.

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
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo run --bin nuvio-api
```

Run `cargo test -p nuvio-http --locked` to test the HTTP adapter without building
the PostgreSQL adapter. The workspace tests use a lazy connection pool and run
without a live PostgreSQL instance.

### Watch party invitations

`GET /v1/party/preview/{code}` lets someone with the code see the host, the media
and the active roster before choosing a source. Reading the preview does not join
the room. The numeric `members` count remains available to older clients. Each
`participants` entry includes the room seat ID, display name and a validated
`#RRGGBB` color when available. The preview omits avatar URLs, account IDs, device
identifiers and chat. Treat the invitation code as private.

### Watch party playback

Send each playback change once through `PUT /v1/party/{party_id}` or the authenticated
party socket as a `state` broadcast. Both paths check the active seat and host controls
under the room lock. The server assigns `seq` and `member_id` to each accepted change.
For the current title, apply the highest sequence received, even when messages arrive
out of order. The HTTP response and the socket broadcast carry the same committed
playback state. A socket writer receives its own committed broadcast as confirmation.

Playback contains `paused`, `position_ms` and `at` (server clock in milliseconds).
Optional fields include `rate` (0.25–4), `waiting` and `media_key`. When a playback-only
update and the current state name different media keys, the server returns the
current snapshot with `ok: false` and skips the broadcast. After reconnecting, refresh
the room with a heartbeat to recover missed changes.

### Watch party heartbeats

Post the original `device_id` to `/v1/party/{party_id}/heartbeat` regularly, including
while connected to the room socket. Reconnect within 60 seconds of the last heartbeat
to retain the seat. Clients can report `ready`, `buffering` or `companion` using the
socket's `track` frame with a `status` field in its payload.

After 60 seconds without a heartbeat, the server releases the seat. The longest
present active member inherits hosting and the existing control policy. The room ends
if nobody remains. A five-second background sweep handles abandoned rooms. Preview,
join and authenticated room commands also check for expired seats. Returning after
expiry requires joining again, subject to capacity and removal rules.

### PostgreSQL sync and watch party tests

The [sync](crates/infrastructure/tests/sync_postgres.rs),
[room lifecycle](crates/infrastructure/tests/party_lifecycle_postgres.rs) and
[playback](crates/infrastructure/tests/party_playback_postgres.rs) tests use a separate
database named `nuvio_sync_test`. Create it on a disposable PostgreSQL 17 instance and
set `NUVIO_TEST_DATABASE_URL` to its connection URL. The tests apply migrations and
insert synthetic users. Discard the instance after testing.

```sh
cargo test --workspace --locked -- --include-ignored
```

### Syncing a reusable profile slot

When queuing edits, keep both `profile_index` and the profile's `id` from
`GET /v1/profiles`. Send the original UUID as `X-Nuvio-Profile-Id` on writes to
`/v1/sync/profiles/{profile_index}/…`. For inherited add-ons and plugins use the
UUID of the profile in the request path. A missing profile returns HTTP 404 and a
reassigned slot returns HTTP 409. Reload the directory and keep queued edits
separate from the replacement profile. Clients omitting this optional header
can write to existing slots, but cannot detect a replacement by index alone.

A progress batch accepts at most 500 input rows. The newest `last_watched` wins
per logical key, including backward seeks. Older checkpoints and exact retries
do not emit events. Snapshot rows and cursors share a database snapshot.
Library items and events preserve `logo` when an older client omits it.

### Updating profile settings across devices

Read `GET /v1/sync/profiles/{profile_index}/settings/{platform}` before editing.
The response still contains `{"settings": {...}}`. Keep the full `ETag` header,
including its quotes, and return it as `If-Match` on the PUT to the same URL.
Send `X-Nuvio-Profile-Id` as well to guard against a reassigned profile slot.

The strong tag has the form `"nuvio-settings-<64 lowercase hex digits>"`.
It covers the entire stored JSONB document, including fields unknown to the
client. A missing document starts as `{}`. The server checks the tag while
holding the profile lock, so concurrent first writes are protected too.

- HTTP 204 confirms the replacement.
- HTTP 412 (`settings_changed`) leaves the document unchanged. Read the latest
  version, merge pending edits and submit the new tag.
- HTTP 400 rejects weak, malformed, wildcard, duplicate or multiple tags.
- HTTP 404 and 409 signal a missing or reassigned profile respectively.

Clients omitting `If-Match` retain unconditional replacement behavior. Upgrade all
API replicas before enabling conditional writes, and configure reverse proxies
to pass both headers unchanged. No database migration is required.
