use std::sync::Arc;
use std::time::Instant;

use chrono::Utc;
use nuvio_domain::health::HealthStatus;

use crate::ports::HealthChecker;

const SLOW_LATENCY_THRESHOLD_MS: u64 = 3000;

#[derive(Clone)]
pub struct HealthService {
    checker: Arc<dyn HealthChecker>,
}

impl HealthService {
    pub fn new(checker: Arc<dyn HealthChecker>) -> Self {
        Self { checker }
    }

    pub async fn check(&self) -> HealthStatus {
        let start = Instant::now();
        let ping = self.checker.ping().await;
        let latency_ms = start.elapsed().as_millis() as u64;
        let timestamp = Utc::now();

        match ping {
            Ok(()) => HealthStatus {
                status: if latency_ms < SLOW_LATENCY_THRESHOLD_MS {
                    "healthy"
                } else {
                    "slow"
                },
                database: "connected",
                latency_ms,
                timestamp,
                is_healthy: true,
            },
            Err(_) => HealthStatus {
                status: "degraded",
                database: "error",
                latency_ms,
                timestamp,
                is_healthy: false,
            },
        }
    }
}
