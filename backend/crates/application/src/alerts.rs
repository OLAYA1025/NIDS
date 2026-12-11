//! Casos de uso de las alertas: listar, ver el detalle y ver sus flujos.

use std::net::IpAddr;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_domain::alert::{AlertEvent, AlertFilter, AlertRecord, AlertStatus, clean_note};
use nids_domain::auth::User;
use nids_domain::contract::{AttackLabel, FlowAlert};
use nids_domain::query::{Page, PageRequest, TimeRange};
use uuid::Uuid;

use crate::ports::Clock;
use crate::{AppError, PortError};

/// Lectura de alertas guardadas (puerto de salida).
#[async_trait]
pub trait AlertReader: Send + Sync {
    /// Alertas que cumplen el filtro, de la más reciente a la más antigua.
    async fn list(
        &self,
        filter: &AlertFilter,
        page: PageRequest,
    ) -> Result<Page<AlertRecord>, PortError>;

    async fn get(&self, id: Uuid) -> Result<Option<AlertRecord>, PortError>;

    /// Flujos de una alerta: la unión de los de su `flow_ids` y los que traen
    /// su `alert_id`, sin repetir, por orden de hora.
    async fn flows(&self, id: Uuid, page: PageRequest) -> Result<Page<FlowAlert>, PortError>;
}

/// Cambios hechos desde el panel (puerto de salida). Cada método es una
/// transacción: el estado y su entrada en el historial se guardan juntos.
#[async_trait]
pub trait AlertWriter: Send + Sync {
    /// Cambia el estado y añade la entrada al historial. `None` si la alerta
    /// no existe.
    async fn change_status(
        &self,
        id: Uuid,
        status: AlertStatus,
        note: Option<&str>,
        username: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<(AlertRecord, AlertEvent)>, PortError>;

    /// Añade una nota sin cambiar el estado. `None` si la alerta no existe.
    async fn add_note(
        &self,
        id: Uuid,
        note: &str,
        username: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<AlertEvent>, PortError>;

    /// Historial de una alerta, del más antiguo al más reciente.
    async fn events(&self, id: Uuid) -> Result<Vec<AlertEvent>, PortError>;
}

/// Aviso en tiempo real para el panel (canal SSE).
#[derive(Debug, Clone, PartialEq)]
pub enum AlertNotice {
    /// La ingesta ha guardado una alerta nueva.
    Created(AlertRecord),
    /// Alguien ha cambiado el estado o ha añadido una nota.
    Updated(AlertRecord),
}

/// Publica avisos (puerto de salida). No falla: si nadie escucha, el aviso
/// se pierde sin más, y el panel recarga la lista al reconectar.
pub trait AlertNotifier: Send + Sync {
    fn publish(&self, notice: AlertNotice);
}

/// Notificador que no hace nada (para tests y herramientas sin API).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoNotifier;

impl AlertNotifier for NoNotifier {
    fn publish(&self, _: AlertNotice) {}
}

/// Parámetros de `GET /alerts` tal como llegan, todos opcionales.
#[derive(Debug, Clone, Default)]
pub struct ListAlerts {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub status: Option<AlertStatus>,
    pub label: Option<AttackLabel>,
    pub ip: Option<IpAddr>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

/// Servicio de alertas: lo usa el adaptador HTTP.
pub struct AlertService {
    reader: Arc<dyn AlertReader>,
    writer: Arc<dyn AlertWriter>,
    notifier: Arc<dyn AlertNotifier>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for AlertService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlertService").finish_non_exhaustive()
    }
}

impl AlertService {
    pub fn new(
        reader: Arc<dyn AlertReader>,
        writer: Arc<dyn AlertWriter>,
        notifier: Arc<dyn AlertNotifier>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            reader,
            writer,
            notifier,
            clock,
        }
    }

    pub async fn list(&self, q: ListAlerts) -> Result<Page<AlertRecord>, AppError> {
        let filter = AlertFilter {
            range: TimeRange::resolve(q.from, q.to, self.clock.now())?,
            status: q.status,
            label: q.label,
            ip: q.ip,
        };
        let page = PageRequest::resolve(q.page, q.page_size)?;
        Ok(self.reader.list(&filter, page).await?)
    }

    pub async fn get(&self, id: Uuid) -> Result<AlertRecord, AppError> {
        self.reader
            .get(id)
            .await?
            .ok_or(AppError::NotFound("alerta"))
    }

    pub async fn flows(
        &self,
        id: Uuid,
        page: Option<u32>,
        page_size: Option<u32>,
    ) -> Result<Page<FlowAlert>, AppError> {
        let page = PageRequest::resolve(page, page_size)?;
        // 404 si la alerta no existe, en vez de una lista vacía engañosa.
        self.get(id).await?;
        Ok(self.reader.flows(id, page).await?)
    }

    /// `PATCH /alerts/{id}`: cambia el estado, con nota opcional, y lo deja
    /// en el historial. Avisa por el canal en tiempo real.
    pub async fn change_status(
        &self,
        id: Uuid,
        status: AlertStatus,
        note: Option<&str>,
        user: &User,
    ) -> Result<AlertRecord, AppError> {
        let note = note
            .filter(|n| !n.trim().is_empty())
            .map(clean_note)
            .transpose()
            .map_err(AppError::Invalid)?;
        let (record, _event) = self
            .writer
            .change_status(
                id,
                status,
                note.as_deref(),
                &user.username,
                self.clock.now(),
            )
            .await?
            .ok_or(AppError::NotFound("alerta"))?;
        self.notifier.publish(AlertNotice::Updated(record.clone()));
        Ok(record)
    }

    /// `POST /alerts/{id}/notes`: añade una nota sin cambiar el estado.
    pub async fn add_note(
        &self,
        id: Uuid,
        note: &str,
        user: &User,
    ) -> Result<AlertEvent, AppError> {
        let note = clean_note(note).map_err(AppError::Invalid)?;
        let event = self
            .writer
            .add_note(id, &note, &user.username, self.clock.now())
            .await?
            .ok_or(AppError::NotFound("alerta"))?;
        if let Some(record) = self.reader.get(id).await? {
            self.notifier.publish(AlertNotice::Updated(record));
        }
        Ok(event)
    }

    /// `GET /alerts/{id}/events`: el historial completo.
    pub async fn events(&self, id: Uuid) -> Result<Vec<AlertEvent>, AppError> {
        self.get(id).await?;
        Ok(self.writer.events(id).await?)
    }
}
