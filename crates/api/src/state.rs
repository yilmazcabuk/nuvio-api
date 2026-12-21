use std::sync::Arc;

use nuvio_application::{
    AuthService, DiscoveryService, HealthService, PartyService, ProfileService, StorageService,
    SyncService, TrackerService, VoiceService,
};

/// Axum clones one shared handle per request, including for WebSocket upgrades.
pub type AppState = Arc<Services>;

pub struct Services {
    pub auth_service: AuthService,
    pub profile_service: ProfileService,
    pub storage_service: StorageService,
    pub sync_service: SyncService,
    pub tracker_service: TrackerService,
    pub party_service: PartyService,
    pub voice_service: VoiceService,
    pub health_service: HealthService,
    pub discovery_service: DiscoveryService,
}
