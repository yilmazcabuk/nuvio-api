use std::collections::HashMap;
use std::sync::Arc;

use futures_core::stream::BoxStream;
use nuvio_domain::party::PartyRealtimeEvent;
use nuvio_domain::voice::{VoicePacket, VoiceParticipant, VoiceStateUpdate};
use uuid::Uuid;

/// A shared event per broadcast. A closed or lagging subscription ends the stream.
pub type Subscription<T> = BoxStream<'static, Arc<T>>;

pub trait PartyHub: Send + Sync {
    fn subscribe(&self, party_id: Uuid) -> Subscription<PartyRealtimeEvent>;
    fn publish(&self, party_id: Uuid, event: PartyRealtimeEvent);
    fn presence(&self, party_id: Uuid) -> HashMap<Uuid, String>;
    fn track_presence(&self, party_id: Uuid, member_id: Uuid, connection: u64, state_json: String);
    /// A disconnect clears only its own state. Seat expiration clears any connection.
    fn untrack_presence(&self, party_id: Uuid, member_id: Uuid, connection: Option<u64>);
}

pub trait VoiceHub: Send + Sync {
    fn subscribe(&self, party_id: Uuid) -> Subscription<VoicePacket>;
    fn publish(&self, party_id: Uuid, packet: VoicePacket);
    fn join(&self, party_id: Uuid, participant: VoiceParticipant) -> bool;
    fn leave(&self, party_id: Uuid, member_id: Uuid);
    fn update_state(
        &self,
        party_id: Uuid,
        member_id: Uuid,
        update: VoiceStateUpdate,
    ) -> Option<VoiceParticipant>;
    fn participant_state(&self, party_id: Uuid, member_id: Uuid) -> Option<VoiceStateUpdate>;
    fn list_participants(&self, party_id: Uuid) -> Vec<VoiceParticipant>;
}
