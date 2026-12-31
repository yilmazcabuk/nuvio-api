use std::sync::Arc;

use nuvio_domain::DomainError;

use crate::ports::MaintenanceRepository;

#[derive(Clone)]
pub struct MaintenanceService {
    repo: Arc<dyn MaintenanceRepository>,
}

impl MaintenanceService {
    pub fn new(repo: Arc<dyn MaintenanceRepository>) -> Self {
        Self { repo }
    }

    pub async fn run_once(&self) -> Result<u64, DomainError> {
        self.repo.purge_refresh_sessions().await
    }
}
