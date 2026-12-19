use std::sync::Arc;

use nuvio_application::ports::TokenService;
use nuvio_application::{
    AuthService, DiscoveryService, HealthService, PartyService, ProfileService, StorageService,
    SyncService, TrackerService, VoiceService,
};
use nuvio_infrastructure::{InMemoryPartyHub, InMemoryVoiceHub};

/// Delivery-layer state: holds application use-case services, inbound token
/// verification port, and real-time Watch Party / Voice Chat hubs.
#[derive(Clone)]
pub struct AppState {
    pub auth_service: AuthService,
    pub profile_service: ProfileService,
    pub storage_service: StorageService,
    pub sync_service: SyncService,
    pub tracker_service: TrackerService,
    pub party_service: PartyService,
    pub party_hub: InMemoryPartyHub,
    pub voice_service: VoiceService,
    pub voice_hub: InMemoryVoiceHub,
    pub health_service: HealthService,
    pub discovery_service: DiscoveryService,
    pub token_service: Arc<dyn TokenService>,
}
