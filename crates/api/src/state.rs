use std::sync::Arc;

use nuvio_application::ports::TokenService;
use nuvio_application::{
    AuthService, DiscoveryService, HealthService, PartyService, ProfileService, StorageService,
    SyncService, TrackerService, VoiceService,
};

/// Delivery state holds only application services and the token verification port.
#[derive(Clone)]
pub struct AppState {
    pub auth_service: AuthService,
    pub profile_service: ProfileService,
    pub storage_service: StorageService,
    pub sync_service: SyncService,
    pub tracker_service: TrackerService,
    pub party_service: PartyService,
    pub voice_service: VoiceService,
    pub health_service: HealthService,
    pub discovery_service: DiscoveryService,
    pub token_service: Arc<dyn TokenService>,
}
