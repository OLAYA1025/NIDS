//! Cuenta y sesiones (`AccountStore`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_application::PortError;
use nids_application::auth::{AccountStore, StoredUser};
use nids_domain::auth::User;

use crate::PgStore;

#[async_trait]
impl AccountStore for PgStore {
    async fn find_user(&self, username: &str) -> Result<Option<StoredUser>, PortError> {
        let row: Option<(i64, String, String)> =
            sqlx::query_as("SELECT id, username, password_hash FROM app_user WHERE username = $1")
                .bind(username)
                .fetch_optional(&self.pool)
                .await
                .map_err(PortError::new)?;
        Ok(row.map(|(id, username, password_hash)| StoredUser {
            user: User { id, username },
            password_hash,
        }))
    }

    async fn any_user(&self) -> Result<Option<User>, PortError> {
        let row: Option<(i64, String)> =
            sqlx::query_as("SELECT id, username FROM app_user ORDER BY id LIMIT 1")
                .fetch_optional(&self.pool)
                .await
                .map_err(PortError::new)?;
        Ok(row.map(|(id, username)| User { id, username }))
    }

    async fn create_user(&self, username: &str, password_hash: &str) -> Result<User, PortError> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO app_user (username, password_hash) VALUES ($1, $2) RETURNING id",
        )
        .bind(username)
        .bind(password_hash)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;
        Ok(User {
            id,
            username: username.to_owned(),
        })
    }

    async fn set_password(&self, user_id: i64, password_hash: &str) -> Result<(), PortError> {
        let mut tx = self.pool.begin().await.map_err(PortError::new)?;
        sqlx::query("UPDATE app_user SET password_hash = $2 WHERE id = $1")
            .bind(user_id)
            .bind(password_hash)
            .execute(&mut *tx)
            .await
            .map_err(PortError::new)?;
        // Contraseña nueva: se cierran las sesiones abiertas con la antigua.
        sqlx::query("DELETE FROM session WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(PortError::new)?;
        tx.commit().await.map_err(PortError::new)
    }

    async fn create_session(
        &self,
        token_digest: &str,
        user_id: i64,
        expires_at: DateTime<Utc>,
    ) -> Result<(), PortError> {
        sqlx::query("INSERT INTO session (token_digest, user_id, expires_at) VALUES ($1, $2, $3)")
            .bind(token_digest)
            .bind(user_id)
            .bind(expires_at)
            .execute(&self.pool)
            .await
            .map_err(PortError::new)?;
        Ok(())
    }

    async fn session_user(
        &self,
        token_digest: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<User>, PortError> {
        let row: Option<(i64, String)> = sqlx::query_as(
            "SELECT u.id, u.username FROM session s JOIN app_user u ON u.id = s.user_id
             WHERE s.token_digest = $1 AND s.expires_at > $2",
        )
        .bind(token_digest)
        .bind(now)
        .fetch_optional(&self.pool)
        .await
        .map_err(PortError::new)?;
        Ok(row.map(|(id, username)| User { id, username }))
    }

    async fn delete_session(&self, token_digest: &str) -> Result<(), PortError> {
        sqlx::query("DELETE FROM session WHERE token_digest = $1")
            .bind(token_digest)
            .execute(&self.pool)
            .await
            .map_err(PortError::new)?;
        Ok(())
    }
}
