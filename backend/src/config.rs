//! Configuración leída de variables de entorno (ver `.env.example`).

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use sqlx::types::ipnet::IpNet;

const DEFAULT_BIND: &str = "127.0.0.1:8080";
const DEFAULT_LAN_SUBNET: &str = "192.168.50.0/24";

#[derive(Clone, PartialEq)]
pub struct Config {
    pub database_url: String,
    pub data_dir: PathBuf,
    pub bind: SocketAddr,
    /// Las IPs de aquí son equipos de la red; las demás, de fuera.
    pub lan: IpNet,
    /// Bases opcionales; sin ellas, esos datos salen como desconocidos.
    pub geoip_country: Option<PathBuf>,
    pub geoip_asn: Option<PathBuf>,
    pub oui_file: Option<PathBuf>,
}

/// El router, que es la primera IP de la subred.
pub fn router_ip(lan: IpNet) -> IpAddr {
    lan.hosts().next().unwrap_or_else(|| lan.addr())
}

/// Si la IP es de un equipo de la red. El router no cuenta.
pub fn is_device(lan: IpNet, ip: IpAddr) -> bool {
    lan.contains(&ip) && ip != router_ip(lan)
}

#[derive(Debug, PartialEq)]
pub enum ConfigError {
    Missing(&'static str),
    InvalidBind(String),
    InvalidSubnet(String),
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
        let lan = get("NIDS_LAN_SUBNET").unwrap_or_else(|| DEFAULT_LAN_SUBNET.into());
        Ok(Self {
            database_url: required("DATABASE_URL")?,
            data_dir: required("NIDS_DATA_DIR")?.into(),
            bind: bind.parse().map_err(|_| ConfigError::InvalidBind(bind))?,
            lan: match lan.parse::<IpNet>() {
                Ok(lan) => lan.trunc(),
                Err(_) => return Err(ConfigError::InvalidSubnet(lan)),
            },
            geoip_country: get("NIDS_GEOIP_COUNTRY").map(Into::into),
            geoip_asn: get("NIDS_GEOIP_ASN").map(Into::into),
            oui_file: get("NIDS_OUI_FILE").map(Into::into),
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
            .field("lan", &self.lan)
            .field("geoip_country", &self.geoip_country)
            .field("geoip_asn", &self.geoip_asn)
            .field("oui_file", &self.oui_file)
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
            Self::InvalidSubnet(value) => write!(
                f,
                "NIDS_LAN_SUBNET no es una subred válida (ejemplo: 192.168.50.0/24): {value}"
            ),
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
    fn the_lan_subnet_is_checked() {
        let lan = |value| load(&[URL, DIR, ("NIDS_LAN_SUBNET", value)]).map(|c| c.lan.to_string());
        assert_eq!(lan(""), Ok("192.168.50.0/24".into()));
        assert_eq!(lan("10.0.7.1/16"), Ok("10.0.0.0/16".into()));
        let error = ConfigError::InvalidSubnet("10.0.0.0".into());
        assert_eq!(lan("10.0.0.0"), Err(error));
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
