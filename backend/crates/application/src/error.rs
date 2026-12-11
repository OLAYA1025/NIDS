//! Error común de los puertos.

/// Fallo de un adaptador (base de datos caída, consulta incorrecta...).
///
/// La aplicación no necesita saber si fue PostgreSQL u otra cosa, así que el
/// error original se guarda "envuelto" en una caja (`Box<dyn Error>`): un
/// valor de cualquier tipo que implemente `std::error::Error`. `Send + Sync`
/// permite moverlo entre hilos, algo que Tokio necesita.
#[derive(Debug, thiserror::Error)]
#[error("fallo de infraestructura: {0}")]
pub struct PortError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

impl PortError {
    /// Envuelve cualquier error. `impl Into<...>` acepta tanto un error
    /// concreto (por ejemplo `sqlx::Error`) como un texto (`"..."`).
    pub fn new(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self(source.into())
    }
}

/// Error de un caso de uso, tal como lo ve quien lo llama (por ejemplo, la
/// API, que lo convierte en un código HTTP).
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// La petición no tiene sentido (rango al revés, página 0...). HTTP 400.
    #[error("{0}")]
    Invalid(String),
    /// No existe lo que se pide. HTTP 404.
    #[error("{0} no encontrada")]
    NotFound(&'static str),
    /// Falta la sesión o las credenciales no valen. HTTP 401.
    #[error("no autenticado")]
    Unauthorized,
    /// Fallo de la base de datos u otra pieza. HTTP 500.
    #[error(transparent)]
    Port(#[from] PortError),
}

impl From<nids_domain::query::InvalidQuery> for AppError {
    fn from(e: nids_domain::query::InvalidQuery) -> Self {
        AppError::Invalid(e.0)
    }
}
