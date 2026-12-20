ALTER TABLE library_items ADD COLUMN status text, ADD COLUMN status_updated_at bigint NOT NULL DEFAULT 0;
ALTER TABLE library_item_events ADD COLUMN status text, ADD COLUMN status_updated_at bigint NOT NULL DEFAULT 0;

-- Older imports may have repeated marks. Keep the newest per movie or episode.
WITH ranked AS (
    SELECT id, row_number() OVER (
        PARTITION BY user_id, profile_id, content_type, content_id, season, episode
        ORDER BY watched_at DESC, created_at DESC, id DESC
    ) AS n FROM watched_items
)
DELETE FROM watched_items USING ranked WHERE watched_items.id = ranked.id AND ranked.n > 1;

CREATE UNIQUE INDEX watched_items_identity ON watched_items
    (user_id, profile_id, content_type, content_id, season, episode) NULLS NOT DISTINCT;
