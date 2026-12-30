mod config;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use nuvio_application::{
    AuthPolicy, AuthService, DiscoveryService, HealthService, MaintenanceService, PartyService,
    ProfileService, StorageService, SyncService, TrackerService, VoiceService,
};
use nuvio_http::{build_router, state::Services};
use nuvio_infrastructure::{
    connect_pool, run_migrations, Argon2PasswordHasher, InMemoryPartyHub, InMemoryVoiceHub,
    JwtTokenService, LocalFsStorage, PgAuthRepository, PgPartyRepository, PgProfileRepository,
    PgSyncRepository, PgTrackerRepository,
};
use sqlx::PgPool;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

use config::AppConfig;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,nuvio_api=debug")),
        )
        .init();

    let config = AppConfig::from_env().map_err(|e| format!("configuration error: {e}"))?;

    tracing::info!("connecting to PostgreSQL...");
    let pool = connect_pool(&config.database).await?;

    tracing::info!("running database migrations...");
    run_migrations(&pool).await?;

    let (app, maintenance_service, party_service) = compose(&config, pool)?;
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    // Room leases need more frequent attention than the ten-minute account cleanup.
    let maintenance_handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(600));
        let mut party_interval = tokio::time::interval(Duration::from_secs(5));
        party_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = party_interval.tick() => {
                    if let Err(err) = party_service.expire_idle_members().await {
                        tracing::warn!(error = %err, "watch party cleanup failed");
                    }
                }
                _ = interval.tick() => {
                    match maintenance_service.run_once().await {
                        Ok(report) => {
                            if report.expired_tv_sessions > 0
                                || report.purged_refresh_sessions > 0
                                || report.purged_code_attempts > 0
                            {
                                tracing::info!(
                                    expired_tv = report.expired_tv_sessions,
                                    purged_refresh = report.purged_refresh_sessions,
                                    purged_attempts = report.purged_code_attempts,
                                    "maintenance cleanup completed"
                                );
                            }
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "maintenance cleanup cycle failed");
                        }
                    }
                }
                _ = shutdown_rx.changed() => {
                    break;
                }
            }
        }
    });

    let bind_addr = config.bind_addr;

    let listener = TcpListener::bind(bind_addr).await?;
    tracing::info!(%bind_addr, "nuvio-api listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    let _ = shutdown_tx.send(true);
    let _ = maintenance_handle.await;

    tracing::info!("nuvio-api shut down cleanly");
    Ok(())
}

fn compose(
    config: &AppConfig,
    pool: PgPool,
) -> Result<(Router, MaintenanceService, PartyService), Box<dyn std::error::Error>> {
    // Composition root: wire concrete infrastructure adapters into application use cases.
    let auth_repo = Arc::new(PgAuthRepository::new(pool.clone()));
    let profile_repo = Arc::new(PgProfileRepository::new(pool.clone()));
    let sync_repo = Arc::new(PgSyncRepository::new(pool.clone()));
    let tracker_repo = Arc::new(PgTrackerRepository::new(pool.clone()));
    let party_repo = Arc::new(PgPartyRepository::new(pool));
    let password_hasher = Arc::new(Argon2PasswordHasher);
    let token_service = Arc::new(JwtTokenService::new(
        &config.jwt_secret,
        config.public_url.clone(),
        config.access_token_ttl_secs,
    )?);
    let object_storage = Arc::new(LocalFsStorage::new(config.storage_dir.clone()));

    let maintenance_service = MaintenanceService::new(tracker_repo.clone());

    let services = Services {
        auth_service: AuthService::new(
            auth_repo.clone(),
            password_hasher.clone(),
            token_service.clone(),
            AuthPolicy {
                signup_enabled: !config.disable_signup,
                refresh_token_ttl_days: config.refresh_token_ttl_days,
                tv_login_ttl_minutes: 2,
            },
        ),
        profile_service: ProfileService::new(
            profile_repo.clone(),
            auth_repo.clone(),
            password_hasher,
        ),
        storage_service: StorageService::new(
            object_storage,
            profile_repo.clone(),
            config.public_url.clone(),
        ),
        sync_service: SyncService::new(sync_repo, profile_repo),
        tracker_service: TrackerService::new(tracker_repo),
        party_service: PartyService::new(
            party_repo,
            Arc::new(InMemoryPartyHub::new()),
            token_service,
        ),
        voice_service: VoiceService::new(Arc::new(InMemoryVoiceHub::new())),
        health_service: HealthService::new(auth_repo),
        discovery_service: DiscoveryService::new(config.public_url.clone(), !config.disable_signup),
    };

    let party_service = services.party_service.clone();
    Ok((
        build_router(Arc::new(services)),
        maintenance_service,
        party_service,
    ))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
