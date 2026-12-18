use std::sync::Arc;

use nuvio_domain::tracker::MaintenanceReport;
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

    pub async fn run_once(&self) -> Result<MaintenanceReport, DomainError> {
        self.repo.run_cleanup_cycle().await
    }
}
