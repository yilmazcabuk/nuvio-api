use std::sync::Arc;

use nuvio_application::PartyService;
use nuvio_domain::party::PartyIdentity;
use nuvio_infrastructure::{run_migrations, InMemoryPartyHub, JwtTokenService, PgPartyRepository};
use sqlx::PgPool;
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub async fn fixture() -> Result<(PgPool, PartyService)> {
    let pool = PgPool::connect(&std::env::var("NUVIO_TEST_DATABASE_URL")?).await?;
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        name, "nuvio_sync_test",
        "Use a dedicated disposable database"
    );
    run_migrations(&pool).await?;
    let service = PartyService::new(
        Arc::new(PgPartyRepository::new(pool.clone())),
        Arc::new(InMemoryPartyHub::new()),
        Arc::new(JwtTokenService::new(
            &Uuid::new_v4().simple().to_string(),
            "fixture".into(),
            900,
        )?),
    );
    Ok((pool, service))
}

pub async fn user(pool: &PgPool) -> Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id,email,password_hash) VALUES ($1,$2,'fixture')")
        .bind(id)
        .bind(format!("{id}@example.invalid"))
        .execute(pool)
        .await?;
    Ok(id)
}

pub fn identity(device: &str) -> PartyIdentity {
    PartyIdentity {
        device_id: device.into(),
        display_name: device.into(),
        profile_index: Some(1),
        avatar_url: None,
        avatar_color: None,
    }
}
