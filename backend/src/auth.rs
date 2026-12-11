//! La cuenta del panel, sus sesiones y el límite de intentos de entrada.

use std::fmt;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::task::spawn_blocking;

pub const MIN_PASSWORD_CHARS: usize = 12;

/// Una sesión caduca tras estas horas sin usarse.
const SESSION_HOURS: i32 = 12;

const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug)]
pub enum AccountError {
    EmptyUsername,
    ShortPassword,
    /// Ya hay una cuenta, con este nombre.
    Exists(String),
    Database(sqlx::Error),
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyUsername => write!(f, "el nombre de usuario está vacío"),
            Self::ShortPassword => write!(
                f,
                "la contraseña necesita al menos {MIN_PASSWORD_CHARS} caracteres"
            ),
            Self::Exists(username) => write!(
                f,
                "ya existe la cuenta \"{username}\" y solo puede haber una; para cambiar su \
                 contraseña: create-user --username {username} --reset"
            ),
            Self::Database(error) => write!(f, "no se pudo guardar la cuenta: {error}"),
        }
    }
}

impl std::error::Error for AccountError {}

impl From<sqlx::Error> for AccountError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// Crea la cuenta. Con `reset`, si ya existe con ese nombre, le cambia la
/// contraseña y cierra sus sesiones.
pub async fn create_user(
    pool: &PgPool,
    username: &str,
    password: &str,
    reset: bool,
) -> Result<(), AccountError> {
    let username = username.trim();
    if username.is_empty() {
        return Err(AccountError::EmptyUsername);
    }
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(AccountError::ShortPassword);
    }
    let password = password.to_owned();
    let hash = spawn_blocking(move || hash_password(&password))
        .await
        .expect("argon2 no entra en pánico");

    let mut transaction = pool.begin().await?;
    let saved = sqlx::query!(
        "INSERT INTO app_user AS u (username, password_hash) VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET password_hash = excluded.password_hash
            WHERE $3 AND u.username = excluded.username",
        username,
        hash,
        reset
    )
    .execute(&mut *transaction)
    .await?;
    if saved.rows_affected() == 0 {
        let existing = sqlx::query_scalar!("SELECT username FROM app_user")
            .fetch_one(&mut *transaction)
            .await?;
        return Err(AccountError::Exists(existing));
    }
    sqlx::query!("DELETE FROM session")
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(())
}

pub async fn credentials_are_valid(
    pool: &PgPool,
    username: &str,
    password: String,
) -> sqlx::Result<bool> {
    let stored = sqlx::query_scalar!(
        "SELECT password_hash FROM app_user WHERE username = $1",
        username.trim()
    )
    .fetch_optional(pool)
    .await?;
    // argon2 es lento a propósito: fuera de los hilos que atienden la API.
    let valid = spawn_blocking(move || match stored {
        Some(hash) => password_matches(&password, &hash),
        None => {
            // Se tarda lo mismo, para no delatar si el usuario existe.
            password_matches(&password, &UNKNOWN_USER_HASH);
            false
        }
    });
    Ok(valid.await.expect("argon2 no entra en pánico"))
}

static UNKNOWN_USER_HASH: LazyLock<String> = LazyLock::new(|| hash_password("nadie"));

fn hash_password(password: &str) -> String {
    Argon2::default()
        .hash_password(password.as_bytes())
        .expect("argon2 con sus valores por defecto no falla")
        .to_string()
}

fn password_matches(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}

/// Abre una sesión y devuelve su secreto, que solo tendrá el navegador.
pub async fn open_session(pool: &PgPool) -> sqlx::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("el sistema da números aleatorios");
    let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();

    sqlx::query!("DELETE FROM session WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    sqlx::query!(
        "INSERT INTO session (token_hash, expires_at) VALUES ($1, now() + make_interval(hours => $2))",
        token_hash(&token),
        SESSION_HOURS
    )
    .execute(pool)
    .await?;
    Ok(token)
}

/// El usuario de una sesión vigente, que de paso se renueva.
pub async fn session_user(pool: &PgPool, token: &str) -> sqlx::Result<Option<String>> {
    let hash = token_hash(token);
    let Some(session) = sqlx::query!(
        r#"SELECT u.username,
                  s.expires_at < now() + make_interval(hours => $2 - 1) AS "renew!"
           FROM session s CROSS JOIN app_user u
           WHERE s.token_hash = $1 AND s.expires_at > now()"#,
        hash,
        SESSION_HOURS
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    // Como mucho una escritura por hora, no una por petición.
    if session.renew {
        sqlx::query!(
            "UPDATE session SET expires_at = now() + make_interval(hours => $2)
             WHERE token_hash = $1",
            hash,
            SESSION_HOURS
        )
        .execute(pool)
        .await?;
    }
    Ok(Some(session.username))
}

/// Como `session_user`, pero mirar no cuenta como uso: no la renueva.
pub async fn session_is_open(pool: &PgPool, token: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM session WHERE token_hash = $1 AND expires_at > now()
           ) AS "open!""#,
        token_hash(token)
    )
    .fetch_one(pool)
    .await
}

pub async fn close_session(pool: &PgPool, token: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM session WHERE token_hash = $1",
        token_hash(token)
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// SHA-256 basta aquí: el secreto son 32 bytes al azar, no una contraseña.
fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

/// Cuenta los fallos seguidos de entrada. Vive en memoria: reiniciar el backend
/// lo pone a cero, pero eso exige tener acceso al equipo.
#[derive(Default)]
pub struct LoginThrottle {
    failures: u32,
    locked_until: Option<Instant>,
}

impl LoginThrottle {
    /// Si hay que esperar, cuánto.
    pub fn check(&mut self, now: Instant) -> Result<(), Duration> {
        match self.locked_until {
            Some(until) if now < until => Err(until - now),
            Some(_) => {
                *self = Self::default();
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub fn failed(&mut self, now: Instant) {
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.locked_until = Some(now + LOCKOUT);
        }
    }

    pub fn succeeded(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lockout_ends_after_fifteen_minutes() {
        let start = Instant::now();
        let mut throttle = LoginThrottle::default();
        for _ in 0..MAX_FAILURES {
            assert_eq!(throttle.check(start), Ok(()));
            throttle.failed(start);
        }
        let minute = Duration::from_secs(60);
        assert_eq!(throttle.check(start + 14 * minute), Err(minute));

        assert_eq!(throttle.check(start + 15 * minute), Ok(()));
        // Y se empieza de cero: un fallo más no vuelve a cerrar.
        throttle.failed(start + 15 * minute);
        assert_eq!(throttle.check(start + 15 * minute), Ok(()));
    }
}
