//! Conexión a PostgreSQL y migraciones.

use std::time::Duration;

use sqlx::postgres::{PgPool, PgPoolOptions};

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();

/// Conecta y aplica las migraciones pendientes.
pub async fn connect(database_url: &str) -> Result<PgPool, sqlx::Error> {
    let pool = PgPoolOptions::new()
        // Si la base cae, `/health` debe contestar pronto en vez de esperar 30 s.
        .acquire_timeout(Duration::from_secs(3))
        .connect(database_url)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}
