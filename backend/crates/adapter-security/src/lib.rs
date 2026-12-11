//! Adaptador de seguridad: huella de contraseñas con argon2 y tokens de
//! sesión aleatorios.

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher as _, PasswordVerifier, SaltString};
use async_trait::async_trait;
use nids_application::PortError;
use nids_application::auth::{PasswordHasher, SessionTokens};
use sha2::{Digest, Sha256};

/// argon2id con los parámetros recomendados por defecto de la librería. La
/// huella guarda el algoritmo, los parámetros y la sal (formato PHC), así
/// que se puede verificar aunque mañana cambien los valores por defecto.
#[derive(Debug, Clone, Copy, Default)]
pub struct Argon2Hasher;

#[async_trait]
impl PasswordHasher for Argon2Hasher {
    async fn hash(&self, password: &str) -> Result<String, PortError> {
        let password = password.to_owned();
        // argon2 tarda (a propósito) decenas de milisegundos de CPU: se hace
        // en un hilo aparte para no frenar las demás peticiones.
        tokio::task::spawn_blocking(move || {
            let salt = SaltString::encode_b64(&random_bytes::<16>()?).map_err(PortError::new)?;
            Argon2::default()
                .hash_password(password.as_bytes(), &salt)
                .map(|h| h.to_string())
                .map_err(PortError::new)
        })
        .await
        .map_err(PortError::new)?
    }

    async fn verify(&self, password: &str, hash: &str) -> Result<bool, PortError> {
        let password = password.to_owned();
        let hash = hash.to_owned();
        tokio::task::spawn_blocking(move || {
            let parsed = PasswordHash::new(&hash).map_err(PortError::new)?;
            Ok(Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok())
        })
        .await
        .map_err(PortError::new)?
    }
}

/// Tokens de 256 bits del generador aleatorio del sistema operativo, en
/// hexadecimal. En la base de datos se guarda su SHA-256.
#[derive(Debug, Clone, Copy, Default)]
pub struct RandomTokens;

impl SessionTokens for RandomTokens {
    fn generate(&self) -> Result<String, PortError> {
        Ok(hex(&random_bytes::<32>()?))
    }

    fn digest(&self, token: &str) -> String {
        hex(&Sha256::digest(token.as_bytes()))
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N], PortError> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| PortError::new(e.to_string()))?;
    Ok(buf)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn argon2_verifies_only_the_right_password() {
        let h = Argon2Hasher;
        let hash = h.hash("una contraseña larga").await.unwrap_or_default();
        assert!(hash.starts_with("$argon2id$"), "{hash}");
        assert!(!hash.contains("una contraseña"), "nunca en claro");
        assert_eq!(
            h.verify("una contraseña larga", &hash).await.ok(),
            Some(true)
        );
        assert_eq!(h.verify("otra", &hash).await.ok(), Some(false));
    }

    #[test]
    fn tokens_are_random_and_digest_is_stable() {
        let t = RandomTokens;
        let a = t.generate().unwrap_or_default();
        let b = t.generate().unwrap_or_default();
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert_eq!(t.digest(&a), t.digest(&a));
        assert_ne!(t.digest(&a), a);
    }
}
