//! Configuración leída de variables de entorno (ver `.env.example`).

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

const DEFAULT_BIND: &str = "127.0.0.1:8080";

#[derive(Clone, PartialEq)]
pub struct Config {
    pub database_url: String,
    pub data_dir: PathBuf,
    pub bind: SocketAddr,
}

#[derive(Debug, PartialEq)]
pub enum ConfigError {
    Missing(&'static str),
    InvalidBind(String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Igual que `from_env`, pero con las variables que dé `lookup`.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        // Una variable vacía (`NIDS_X=`) cuenta como no definida.
        let get = |name| lookup(name).filter(|value| !value.trim().is_empty());
        let required = |name| get(name).ok_or(ConfigError::Missing(name));

        let bind = get("NIDS_BIND").unwrap_or_else(|| DEFAULT_BIND.into());
        Ok(Self {
            database_url: required("DATABASE_URL")?,
            data_dir: required("NIDS_DATA_DIR")?.into(),
            bind: bind.parse().map_err(|_| ConfigError::InvalidBind(bind))?,
        })
    }
}

// A mano para que la contraseña de `database_url` no acabe en un log.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<oculta>")
            .field("data_dir", &self.data_dir)
            .field("bind", &self.bind)
            .finish()
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "falta la variable {name} (ver .env.example)"),
            Self::InvalidBind(value) => {
                write!(
                    f,
                    "NIDS_BIND no es una dirección con puerto válida: {value}"
                )
            }
        }
    }
}

impl std::error::Error for ConfigError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        Config::from_lookup(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    const URL: (&str, &str) = ("DATABASE_URL", "postgres://u:secreta@127.0.0.1/db");
    const DIR: (&str, &str) = ("NIDS_DATA_DIR", "data/sample");

    #[test]
    fn bind_defaults_to_loopback() {
        let config = load(&[URL, DIR]).unwrap();
        assert_eq!(config.bind, "127.0.0.1:8080".parse().unwrap());
        assert_eq!(config.data_dir, PathBuf::from("data/sample"));
    }

    #[test]
    fn bind_can_be_changed() {
        let config = load(&[URL, DIR, ("NIDS_BIND", "127.0.0.1:9000")]).unwrap();
        assert_eq!(config.bind.port(), 9000);
    }

    #[test]
    fn invalid_bind_is_rejected() {
        let error = load(&[URL, DIR, ("NIDS_BIND", "8080")]).err();
        assert_eq!(error, Some(ConfigError::InvalidBind("8080".into())));
    }

    #[test]
    fn missing_or_empty_variables_are_named() {
        assert_eq!(
            load(&[DIR]).err(),
            Some(ConfigError::Missing("DATABASE_URL"))
        );
        assert_eq!(
            load(&[URL, ("NIDS_DATA_DIR", "  ")]).err(),
            Some(ConfigError::Missing("NIDS_DATA_DIR"))
        );
    }

    #[test]
    fn debug_hides_the_database_password() {
        let text = format!("{:?}", load(&[URL, DIR]).unwrap());
        assert!(!text.contains("secreta"), "{text}");
    }
}
