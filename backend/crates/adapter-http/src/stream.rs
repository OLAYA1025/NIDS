//! Tiempo real: `GET /stream` con *Server-Sent Events* (SSE).
//!
//! SSE es una respuesta HTTP que no termina: el servidor va escribiendo
//! avisos (`event: ...` + `data: ...`) y el navegador los recibe con
//! `EventSource`, que además reconecta solo si la conexión se corta.
//!
//! Por dentro hay un canal *broadcast* de Tokio: un emisor y tantos
//! receptores como pestañas abiertas. Cada aviso publicado llega a todos.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use futures_util::StreamExt as _;
use nids_application::alerts::{AlertNotice, AlertNotifier};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;

use crate::AppState;
use crate::dto::AlertDto;

/// Avisos que caben en el canal sin que nadie los lea. Si una pestaña se
/// queda atrás más de esto, pierde los más antiguos y recibe un `resync`.
const CAPACITY: usize = 256;

/// El emisor del canal. Implementa el puerto `AlertNotifier`, así que la
/// ingesta y el servicio de alertas publican sin saber nada de HTTP.
#[derive(Debug, Clone)]
pub struct AlertBroadcast {
    sender: broadcast::Sender<AlertNotice>,
}

impl Default for AlertBroadcast {
    fn default() -> Self {
        let (sender, _) = broadcast::channel(CAPACITY);
        Self { sender }
    }
}

impl AlertBroadcast {
    pub fn subscribe(&self) -> broadcast::Receiver<AlertNotice> {
        self.sender.subscribe()
    }
}

impl AlertNotifier for AlertBroadcast {
    fn publish(&self, notice: AlertNotice) {
        // `send` solo falla si no hay ningún receptor: nadie mira el panel,
        // así que no hay a quién avisar. No es un error.
        let _ = self.sender.send(notice);
    }
}

/// Convierte un aviso en un evento SSE: nombre del evento y la alerta en
/// JSON (la misma forma que en `GET /alerts`).
fn to_event(notice: AlertNotice) -> Event {
    let (name, record) = match notice {
        AlertNotice::Created(r) => ("alert.created", r),
        AlertNotice::Updated(r) => ("alert.updated", r),
    };
    let dto = AlertDto::from(record);
    Event::default()
        .event(name)
        .json_data(&dto)
        .unwrap_or_else(|_| Event::default().event("resync"))
}

/// Flujo de eventos para un receptor. Si se ha quedado atrás y ha perdido
/// avisos, recibe `resync` para que recargue la lista.
pub fn events(
    receiver: broadcast::Receiver<AlertNotice>,
) -> impl Stream<Item = Result<Event, Infallible>> {
    BroadcastStream::new(receiver).map(|item| {
        Ok(match item {
            Ok(notice) => to_event(notice),
            Err(BroadcastStreamRecvError::Lagged(_)) => Event::default().event("resync").data(""),
        })
    })
}

/// Avisos en tiempo real. Eventos `alert.created` (la ingesta ha guardado
/// una alerta nueva) y `alert.updated` (cambio de estado o nota); su `data`
/// es la alerta como en `GET /alerts`. Un evento `resync` pide recargar la
/// lista porque se han perdido avisos. Cada 15 s llega un comentario vacío
/// para que ningún proxy cierre la conexión por inactividad.
#[utoipa::path(
    get,
    path = "/api/v1/stream",
    tag = "alertas",
    responses(
        (status = 200, content_type = "text/event-stream", description = "Canal SSE"),
        (status = 401, body = crate::error::ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn stream(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    Sse::new(events(state.stream.subscribe()))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
