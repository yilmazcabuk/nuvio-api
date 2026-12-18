use std::sync::Arc;

use nuvio_application::ports::TokenService;
use nuvio_application::{
    AuthService, DiscoveryService, HealthService, ProfileService, StorageService, SyncService,
    TrackerService,
};

/// Delivery-layer state: holds only application use-case services and inbound
/// token verification port. Never exposes raw DB pools or concrete adapters.
#[derive(Clone)]
pub struct AppState {
    pub auth_service: AuthService,
    pub profile_service: ProfileService,
    pub storage_service: StorageService,
    pub sync_service: SyncService,
    pub tracker_service: TrackerService,
    pub health_service: HealthService,
    pub discovery_service: DiscoveryService,
    pub token_service: Arc<dyn TokenService>,
}
