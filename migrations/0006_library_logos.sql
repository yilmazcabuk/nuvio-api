-- Existing items and historical events remain readable without artwork.
ALTER TABLE library_items ADD COLUMN logo TEXT;
ALTER TABLE library_item_events ADD COLUMN logo TEXT;
