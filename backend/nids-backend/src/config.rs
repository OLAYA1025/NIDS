//! Configuración desde variables de entorno (ver `.env.example`).

use std::net::SocketAddr;
use std::path::PathBuf;

use nids_domain::traffic::LanSubnet;

/// Dirección por defecto: solo este PC (diseño de la Fase 2, "Seguridad").
pub const DEFAULT_BIND: &str = "127.0.0.1:8080";

/// Directorio de datos por defecto: los datos de prueba de `nids.fakedata`,
/// relativo a la raíz del repositorio.
pub const DEFAULT_DATA_DIR: &str = "data/sample";

/// Configuración del backend.
///
/// `Debug` se implementa a mano para no imprimir nunca la contraseña que va
/// dentro de `DATABASE_URL`.
#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    pub database_url: String,
    pub bind: SocketAddr,
    /// `NIDS_DATA_DIR`: directorio con los ficheros del contrato. Solo se lee.
    pub data_dir: PathBuf,
    /// `NIDS_LAN_SUBNET`: subred del laboratorio (por defecto
    /// `192.168.50.0/24`). Separa hosts de la LAN de destinos externos.
    pub lan: LanSubnet,
    /// `NIDS_GEOIP_COUNTRY`, `NIDS_GEOIP_ASN`: bases `.mmdb` (opcionales).
    pub geoip_country: Option<PathBuf>,
    pub geoip_asn: Option<PathBuf>,
    /// `NIDS_OUI_FILE`: lista de fabricantes (opcional).
    pub oui_file: Option<PathBuf>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<oculta>")
            .field("bind", &self.bind)
            .field("data_dir", &self.data_dir)
            .field("lan", &self.lan.to_string())
            .field("geoip_country", &self.geoip_country)
            .field("geoip_asn", &self.geoip_asn)
            .field("oui_file", &self.oui_file)
            .finish()
    }
}

/// Errores de configuración. Un `enum` propio deja testear cada caso por
/// separado; `main` lo convierte en `anyhow::Error` con `?`.
#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    Missing(&'static str),
    InvalidBind(String),
    InvalidSubnet(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(var) => write!(
                f,
                "falta la variable de entorno {var} (cópiala de .env.example)"
            ),
            Self::InvalidBind(v) => {
                write!(f, "NIDS_BIND no es una dirección IP:puerto válida: {v:?}")
            }
            Self::InvalidSubnet(e) => write!(f, "NIDS_LAN_SUBNET: {e}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Lee la configuración del entorno del proceso.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Lee la configuración con una función de búsqueda cualquiera.
    ///
    /// Recibir la búsqueda como parámetro (`impl Fn`) permite probar esta
    /// función en los tests sin tocar las variables de entorno reales.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        // `filter` descarta el valor vacío; `ok_or` convierte `None` en error.
        let database_url = get("DATABASE_URL")
            .filter(|v| !v.trim().is_empty())
            .ok_or(ConfigError::Missing("DATABASE_URL"))?;
        let bind_text = get("NIDS_BIND")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BIND.to_owned());
        let bind = bind_text
            .trim()
            .parse::<SocketAddr>()
            .map_err(|_| ConfigError::InvalidBind(bind_text.clone()))?;
        let data_dir = get("NIDS_DATA_DIR")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_DATA_DIR.to_owned());
        let lan = match get("NIDS_LAN_SUBNET").filter(|v| !v.trim().is_empty()) {
            Some(text) => text.parse().map_err(ConfigError::InvalidSubnet)?,
            None => LanSubnet::default(),
        };
        // Ruta opcional: vacía o ausente = no hay base.
        let path = |key: &str| {
            get(key)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Ok(Self {
            database_url,
            bind,
            data_dir: PathBuf::from(data_dir.trim()),
            lan,
            geoip_country: path("NIDS_GEOIP_COUNTRY"),
            geoip_asn: path("NIDS_GEOIP_ASN"),
            oui_file: path("NIDS_OUI_FILE"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        // `move` mete el `HashMap` dentro del cierre, que se lo queda.
        move |key| map.get(key).cloned()
    }

    #[test]
    fn defaults_bind_to_localhost() {
        let cfg = Config::from_lookup(lookup(&[("DATABASE_URL", "postgres://x")]));
        assert_eq!(cfg.map(|c| c.bind.to_string()), Ok(DEFAULT_BIND.to_owned()));
    }

    #[test]
    fn missing_database_url_is_an_error() {
        assert_eq!(
            Config::from_lookup(lookup(&[])),
            Err(ConfigError::Missing("DATABASE_URL"))
        );
        assert_eq!(
            Config::from_lookup(lookup(&[("DATABASE_URL", "  ")])),
            Err(ConfigError::Missing("DATABASE_URL"))
        );
    }

    #[test]
    fn custom_bind_is_parsed() {
        let cfg = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("NIDS_BIND", "127.0.0.1:9000"),
        ]));
        assert_eq!(cfg.map(|c| c.bind.port()), Ok(9000));
    }

    #[test]
    fn invalid_bind_is_an_error() {
        let cfg = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("NIDS_BIND", "localhost"),
        ]));
        assert_eq!(cfg, Err(ConfigError::InvalidBind("localhost".into())));
    }

    #[test]
    fn data_dir_defaults_to_sample_data() {
        let cfg = Config::from_lookup(lookup(&[("DATABASE_URL", "postgres://x")]));
        assert_eq!(cfg.map(|c| c.data_dir), Ok(PathBuf::from("data/sample")));
    }

    #[test]
    fn lan_subnet_has_a_default_and_is_validated() {
        let cfg = Config::from_lookup(lookup(&[("DATABASE_URL", "postgres://x")]));
        assert_eq!(cfg.map(|c| c.lan.to_string()), Ok("192.168.50.0/24".into()));
        let cfg = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("NIDS_LAN_SUBNET", "10.1.0.0/16"),
        ]));
        assert_eq!(cfg.map(|c| c.lan.to_string()), Ok("10.1.0.0/16".into()));
        let cfg = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("NIDS_LAN_SUBNET", "10.1.0.0"),
        ]));
        assert!(matches!(cfg, Err(ConfigError::InvalidSubnet(_))));
    }

    #[test]
    fn enrichment_paths_are_optional() {
        let cfg = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("NIDS_GEOIP_COUNTRY", "  "),
            ("NIDS_OUI_FILE", "/bases/manuf"),
        ]));
        assert_eq!(cfg.as_ref().map(|c| c.geoip_country.clone()), Ok(None));
        assert_eq!(cfg.as_ref().map(|c| c.geoip_asn.clone()), Ok(None));
        assert_eq!(
            cfg.map(|c| c.oui_file),
            Ok(Some(PathBuf::from("/bases/manuf")))
        );
    }

    #[test]
    fn debug_never_prints_the_password() {
        let cfg = Config::from_lookup(lookup(&[(
            "DATABASE_URL",
            "postgres://nids:secreto@db/nids",
        )]));
        let text = format!("{cfg:?}");
        assert!(!text.contains("secreto"), "{text}");
    }
}
