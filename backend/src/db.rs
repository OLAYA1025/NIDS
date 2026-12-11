//! Conexión a PostgreSQL y migraciones.

use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();

/// Conecta y aplica las migraciones pendientes.
pub async fn connect(database_url: &str) -> Result<PgPool, sqlx::Error> {
    // Sin JIT. PostgreSQL no calcula estadísticas de tablas tan pequeñas como `device_ip`,
    // cree que las consultas que las usan son enormes y las compila: en las alertas de un
    // dispositivo, eso tardaba 300 ms y la consulta en sí, 8.
    let options = database_url
        .parse::<PgConnectOptions>()?
        .options([("jit", "off")]);
    let pool = PgPoolOptions::new()
        // Si la base cae, `/health` debe contestar pronto en vez de esperar 30 s.
        .acquire_timeout(Duration::from_secs(3))
        .connect_with(options)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use sqlx::ConnectOptions;

    use super::*;

    #[sqlx::test]
    async fn queries_are_not_compiled(pool: PgPool) {
        let url = pool.connect_options().to_url_lossy();
        let pool = connect(url.as_str()).await.unwrap();
        let jit: String = sqlx::query_scalar("SHOW jit")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(jit, "off");
    }
}
