use nuvio_application::ports::MaintenanceRepository;
use nuvio_infrastructure::{run_migrations, PgAuthRepository};
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection};

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn cleanup_only_purges_old_refresh_sessions() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("NUVIO_TEST_DATABASE_URL")?;
    // Keep the temporary table and all cleanup calls on one connection.
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await?;
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        name, "nuvio_sync_test",
        "Use a dedicated disposable database"
    );
    run_migrations(&pool).await?;
    sqlx::query(
        "CREATE TEMP TABLE refresh_sessions AS SELECT * FROM refresh_sessions WITH NO DATA",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        r#"
        INSERT INTO refresh_sessions (client_name, expires_at, revoked_at)
        VALUES ('expired', NOW() - INTERVAL '8 days', NULL),
               ('revoked', NOW() + INTERVAL '1 day', NOW() - INTERVAL '8 days'),
               ('recent expiry', NOW() - INTERVAL '6 days', NULL),
               ('recent revocation', NOW() + INTERVAL '1 day', NOW() - INTERVAL '6 days'),
               ('active', NOW() + INTERVAL '1 day', NULL)
        "#,
    )
    .execute(&pool)
    .await?;

    let repo = PgAuthRepository::new(pool.clone());
    let mut other = PgConnection::connect(&url).await?;
    let mut lock = other.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('nuvio_maintenance_cleanup'))")
        .execute(&mut *lock)
        .await?;
    assert_eq!(repo.purge_refresh_sessions().await?, 0);
    lock.commit().await?;

    assert_eq!(repo.purge_refresh_sessions().await?, 2);
    assert_eq!(repo.purge_refresh_sessions().await?, 0);
    let remaining: Vec<String> =
        sqlx::query_scalar("SELECT client_name FROM refresh_sessions ORDER BY client_name")
            .fetch_all(&pool)
            .await?;
    assert_eq!(remaining, ["active", "recent expiry", "recent revocation"]);
    Ok(())
}
