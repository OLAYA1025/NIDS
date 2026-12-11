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
