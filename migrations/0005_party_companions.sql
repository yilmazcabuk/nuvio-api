-- A second device can chat for a profile without taking another playback seat.
CREATE TABLE watch_party_companions (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    device_id TEXT NOT NULL,
    member_id UUID NOT NULL REFERENCES watch_party_members(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, device_id)
);
