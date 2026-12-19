-- Watch Party schema for nuvio-api (Option A, Self-Hosted).
-- Stores active rooms, members, and persistent chat history without
-- requiring Supabase Realtime (Elixir) — WebSocket fan-out and presence
-- run natively inside nuvio-api via Tokio broadcast channels.

CREATE TABLE watch_parties (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    code            TEXT NOT NULL UNIQUE,
    host_user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    host_member_id  UUID,
    host_only       BOOLEAN NOT NULL DEFAULT FALSE,
    max_members     INTEGER NOT NULL DEFAULT 6 CHECK (max_members BETWEEN 2 AND 16),
    media_json      JSONB NOT NULL DEFAULT '{}'::jsonb,
    playback_json   JSONB,
    status          TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'ended')),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    ended_at        TIMESTAMPTZ
);

CREATE INDEX idx_watch_parties_active_code
    ON watch_parties (code) WHERE status = 'active';

CREATE INDEX idx_watch_parties_updated_at
    ON watch_parties (updated_at) WHERE status = 'active';

CREATE TABLE watch_party_members (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    party_id        UUID NOT NULL REFERENCES watch_parties(id) ON DELETE CASCADE,
    user_id         UUID REFERENCES users(id) ON DELETE SET NULL,
    device_id       TEXT NOT NULL,
    profile_index   INTEGER CHECK (profile_index IS NULL OR profile_index BETWEEN 1 AND 6),
    display_name    TEXT NOT NULL DEFAULT '',
    avatar_url      TEXT,
    avatar_color    TEXT,
    is_host         BOOLEAN NOT NULL DEFAULT FALSE,
    status          TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'left', 'removed')),
    joined_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    left_at         TIMESTAMPTZ,
    CONSTRAINT watch_party_members_unique_device UNIQUE (party_id, device_id)
);

CREATE INDEX idx_watch_party_members_party_active
    ON watch_party_members (party_id) WHERE status = 'active';

CREATE INDEX idx_watch_party_members_device
    ON watch_party_members (device_id) WHERE status = 'active';

CREATE TABLE watch_party_messages (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    party_id        UUID NOT NULL REFERENCES watch_parties(id) ON DELETE CASCADE,
    member_id       UUID NOT NULL REFERENCES watch_party_members(id) ON DELETE CASCADE,
    display_name    TEXT NOT NULL DEFAULT '',
    avatar_url      TEXT,
    avatar_color    TEXT,
    body            TEXT NOT NULL CHECK (char_length(body) BETWEEN 1 AND 500),
    client_id       TEXT,
    sent_at_ms      BIGINT NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT watch_party_messages_client_id_unique UNIQUE (party_id, member_id, client_id)
);

CREATE INDEX idx_watch_party_messages_party_id
    ON watch_party_messages (party_id, id ASC);
