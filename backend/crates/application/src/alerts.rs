//! Casos de uso de las alertas: listar, ver el detalle y ver sus flujos.

use std::net::IpAddr;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_domain::alert::{AlertFilter, AlertRecord, AlertStatus};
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
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for AlertService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlertService").finish_non_exhaustive()
    }
}

impl AlertService {
    pub fn new(reader: Arc<dyn AlertReader>, clock: Arc<dyn Clock>) -> Self {
        Self { reader, clock }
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
}
