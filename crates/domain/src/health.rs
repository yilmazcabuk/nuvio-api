use chrono::{DateTime, Utc};

#[derive(Debug, Clone)]
pub struct HealthStatus {
    pub status: &'static str,
    pub database: &'static str,
    pub latency_ms: u64,
    pub timestamp: DateTime<Utc>,
    pub is_healthy: bool,
}
