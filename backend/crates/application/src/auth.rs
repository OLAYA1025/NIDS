//! Casos de uso de la cuenta: crear la cuenta (comando), iniciar y cerrar
//! sesión, y saber quién hace cada petición.
//!
//! El token de sesión es un número aleatorio que viaja en la cookie. En la
//! base de datos solo se guarda su huella (*digest*): si alguien leyera la
//! tabla de sesiones, no podría usarlas.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_domain::auth::{SESSION_TTL, User, validate_password, validate_username};

use crate::ports::Clock;
use crate::{AppError, PortError};

/// Un usuario con la huella de su contraseña (nunca la contraseña en claro).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredUser {
    pub user: User,
    pub password_hash: String,
}

/// Cuenta y sesiones guardadas (puerto de salida).
#[async_trait]
pub trait AccountStore: Send + Sync {
    async fn find_user(&self, username: &str) -> Result<Option<StoredUser>, PortError>;
    /// La cuenta que exista, si hay alguna.
    async fn any_user(&self) -> Result<Option<User>, PortError>;
    async fn create_user(&self, username: &str, password_hash: &str) -> Result<User, PortError>;
    /// Cambia la contraseña y cierra todas las sesiones de esa cuenta.
    async fn set_password(&self, user_id: i64, password_hash: &str) -> Result<(), PortError>;
    async fn create_session(
        &self,
        token_digest: &str,
        user_id: i64,
        expires_at: DateTime<Utc>,
    ) -> Result<(), PortError>;
    /// Dueño de una sesión que no haya caducado a la hora `now`.
    async fn session_user(
        &self,
        token_digest: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<User>, PortError>;
    async fn delete_session(&self, token_digest: &str) -> Result<(), PortError>;
}

/// Huella lenta de contraseñas (argon2). Es lenta a propósito: así probar
/// millones de contraseñas cuesta demasiado.
#[async_trait]
pub trait PasswordHasher: Send + Sync {
    async fn hash(&self, password: &str) -> Result<String, PortError>;
    async fn verify(&self, password: &str, hash: &str) -> Result<bool, PortError>;
}

/// Tokens de sesión aleatorios y su huella para guardarlos.
pub trait SessionTokens: Send + Sync {
    fn generate(&self) -> Result<String, PortError>;
    fn digest(&self, token: &str) -> String;
}

/// Sesión recién iniciada: el token va a la cookie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub token: String,
    pub user: User,
    pub expires_at: DateTime<Utc>,
}

/// Qué hizo `create-user`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateUser {
    Created(User),
    /// Ya existía esa cuenta: se cambió su contraseña.
    PasswordChanged(User),
}

pub struct AuthService {
    accounts: Arc<dyn AccountStore>,
    hasher: Arc<dyn PasswordHasher>,
    tokens: Arc<dyn SessionTokens>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for AuthService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthService").finish_non_exhaustive()
    }
}

impl AuthService {
    pub fn new(
        accounts: Arc<dyn AccountStore>,
        hasher: Arc<dyn PasswordHasher>,
        tokens: Arc<dyn SessionTokens>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            accounts,
            hasher,
            tokens,
            clock,
        }
    }

    /// Crea la única cuenta, o cambia la contraseña si ya existe con ese
    /// nombre. Si existe otra cuenta con otro nombre, falla: solo hay una.
    pub async fn create_user(
        &self,
        username: &str,
        password: &str,
    ) -> Result<CreateUser, AppError> {
        validate_username(username).map_err(AppError::Invalid)?;
        validate_password(password).map_err(AppError::Invalid)?;
        let hash = self.hasher.hash(password).await?;
        if let Some(existing) = self.accounts.find_user(username).await? {
            self.accounts.set_password(existing.user.id, &hash).await?;
            return Ok(CreateUser::PasswordChanged(existing.user));
        }
        if let Some(other) = self.accounts.any_user().await? {
            return Err(AppError::Invalid(format!(
                "ya existe la cuenta {:?}; el panel admite una sola",
                other.username
            )));
        }
        Ok(CreateUser::Created(
            self.accounts.create_user(username, &hash).await?,
        ))
    }

    /// Comprueba usuario y contraseña y abre una sesión. El error no dice
    /// cuál de los dos falló, para no dar pistas.
    pub async fn login(&self, username: &str, password: &str) -> Result<Session, AppError> {
        let Some(stored) = self.accounts.find_user(username).await? else {
            // Se calcula una huella igualmente para tardar lo mismo que con un
            // usuario que existe: el tiempo no revela qué usuarios hay.
            let _ = self.hasher.hash(password).await;
            return Err(AppError::Unauthorized);
        };
        if !self.hasher.verify(password, &stored.password_hash).await? {
            return Err(AppError::Unauthorized);
        }
        let token = self.tokens.generate()?;
        let expires_at = self.clock.now() + SESSION_TTL;
        self.accounts
            .create_session(&self.tokens.digest(&token), stored.user.id, expires_at)
            .await?;
        Ok(Session {
            token,
            user: stored.user,
            expires_at,
        })
    }

    /// Dueño de la sesión, o `Unauthorized` si no existe o ha caducado.
    pub async fn current_user(&self, token: &str) -> Result<User, AppError> {
        self.accounts
            .session_user(&self.tokens.digest(token), self.clock.now())
            .await?
            .ok_or(AppError::Unauthorized)
    }

    pub async fn logout(&self, token: &str) -> Result<(), AppError> {
        Ok(self
            .accounts
            .delete_session(&self.tokens.digest(token))
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use chrono::TimeZone;

    use super::*;

    /// Cuenta y sesiones en memoria.
    #[derive(Default)]
    pub(crate) struct MemoryAccounts {
        users: Mutex<Vec<StoredUser>>,
        sessions: Mutex<HashMap<String, (i64, DateTime<Utc>)>>,
    }

    #[async_trait]
    impl AccountStore for MemoryAccounts {
        async fn find_user(&self, username: &str) -> Result<Option<StoredUser>, PortError> {
            let users = self
                .users
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            Ok(users.iter().find(|u| u.user.username == username).cloned())
        }
        async fn any_user(&self) -> Result<Option<User>, PortError> {
            let users = self
                .users
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            Ok(users.first().map(|u| u.user.clone()))
        }
        async fn create_user(&self, username: &str, hash: &str) -> Result<User, PortError> {
            let mut users = self
                .users
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            let user = User {
                id: users.len() as i64 + 1,
                username: username.into(),
            };
            users.push(StoredUser {
                user: user.clone(),
                password_hash: hash.into(),
            });
            Ok(user)
        }
        async fn set_password(&self, id: i64, hash: &str) -> Result<(), PortError> {
            let mut users = self
                .users
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            for u in users.iter_mut().filter(|u| u.user.id == id) {
                u.password_hash = hash.into();
            }
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            sessions.retain(|_, (uid, _)| *uid != id);
            Ok(())
        }
        async fn create_session(
            &self,
            d: &str,
            id: i64,
            exp: DateTime<Utc>,
        ) -> Result<(), PortError> {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            sessions.insert(d.into(), (id, exp));
            Ok(())
        }
        async fn session_user(
            &self,
            d: &str,
            now: DateTime<Utc>,
        ) -> Result<Option<User>, PortError> {
            let sessions = self
                .sessions
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            let Some((id, exp)) = sessions.get(d).copied() else {
                return Ok(None);
            };
            if exp <= now {
                return Ok(None);
            }
            let users = self
                .users
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            Ok(users
                .iter()
                .find(|u| u.user.id == id)
                .map(|u| u.user.clone()))
        }
        async fn delete_session(&self, d: &str) -> Result<(), PortError> {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|e| PortError::new(e.to_string()))?;
            sessions.remove(d);
            Ok(())
        }
    }

    /// "Huella" de mentira, solo para tests: no es segura.
    struct PlainHasher;
    #[async_trait]
    impl PasswordHasher for PlainHasher {
        async fn hash(&self, p: &str) -> Result<String, PortError> {
            Ok(format!("h:{p}"))
        }
        async fn verify(&self, p: &str, h: &str) -> Result<bool, PortError> {
            Ok(h == format!("h:{p}"))
        }
    }

    /// Tokens consecutivos, para tests.
    #[derive(Default)]
    struct CountingTokens(Mutex<u32>);
    impl SessionTokens for CountingTokens {
        fn generate(&self) -> Result<String, PortError> {
            let mut n = self.0.lock().map_err(|e| PortError::new(e.to_string()))?;
            *n += 1;
            Ok(format!("token{n}"))
        }
        fn digest(&self, token: &str) -> String {
            format!("d:{token}")
        }
    }

    struct MovableClock(Mutex<DateTime<Utc>>);
    impl Clock for MovableClock {
        fn now(&self) -> DateTime<Utc> {
            self.0.lock().map(|t| *t).unwrap_or_default()
        }
    }

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .unwrap_or_default()
    }

    fn service() -> (AuthService, Arc<MovableClock>) {
        let clock = Arc::new(MovableClock(Mutex::new(t0())));
        let svc = AuthService::new(
            Arc::new(MemoryAccounts::default()),
            Arc::new(PlainHasher),
            Arc::new(CountingTokens::default()),
            clock.clone(),
        );
        (svc, clock)
    }

    const PW: &str = "una contraseña larga";

    #[tokio::test]
    async fn login_with_right_password_opens_a_session() {
        let (svc, _) = service();
        assert!(matches!(
            svc.create_user("admin", PW).await,
            Ok(CreateUser::Created(_))
        ));
        let session = svc.login("admin", PW).await;
        let token = session.map(|s| s.token).unwrap_or_default();
        let user = svc.current_user(&token).await;
        assert_eq!(user.map(|u| u.username).ok(), Some("admin".into()));
    }

    #[tokio::test]
    async fn wrong_password_or_user_is_unauthorized() {
        let (svc, _) = service();
        let _ = svc.create_user("admin", PW).await;
        assert!(matches!(
            svc.login("admin", "otra contraseña").await,
            Err(AppError::Unauthorized)
        ));
        assert!(matches!(
            svc.login("nadie", PW).await,
            Err(AppError::Unauthorized)
        ));
    }

    #[tokio::test]
    async fn expired_or_closed_session_is_unauthorized() {
        let (svc, clock) = service();
        let _ = svc.create_user("admin", PW).await;
        let token = svc
            .login("admin", PW)
            .await
            .map(|s| s.token)
            .unwrap_or_default();
        let other = svc
            .login("admin", PW)
            .await
            .map(|s| s.token)
            .unwrap_or_default();

        let _ = svc.logout(&other).await;
        assert!(matches!(
            svc.current_user(&other).await,
            Err(AppError::Unauthorized)
        ));

        if let Ok(mut t) = clock.0.lock() {
            *t = t0() + SESSION_TTL;
        }
        assert!(matches!(
            svc.current_user(&token).await,
            Err(AppError::Unauthorized)
        ));
    }

    #[tokio::test]
    async fn only_one_account_and_reset_closes_sessions() {
        let (svc, _) = service();
        let _ = svc.create_user("admin", PW).await;
        assert!(matches!(
            svc.create_user("otra", PW).await,
            Err(AppError::Invalid(_))
        ));

        let token = svc
            .login("admin", PW)
            .await
            .map(|s| s.token)
            .unwrap_or_default();
        let new_pw = "otra frase bastante larga";
        assert!(matches!(
            svc.create_user("admin", new_pw).await,
            Ok(CreateUser::PasswordChanged(_))
        ));
        assert!(svc.current_user(&token).await.is_err(), "sesión cerrada");
        assert!(svc.login("admin", new_pw).await.is_ok());
    }

    #[tokio::test]
    async fn weak_password_is_rejected() {
        let (svc, _) = service();
        assert!(matches!(
            svc.create_user("admin", "corta").await,
            Err(AppError::Invalid(_))
        ));
    }
}
