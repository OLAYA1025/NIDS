//! `GET /stream`: avisos en directo por SSE.

use std::convert::Infallible;
use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use futures_util::stream::unfold;
use sqlx::PgPool;
use tokio::sync::broadcast::Receiver;
use tokio::time::{Instant, Interval, interval_at};

use super::alerts::{self, Alert};
use super::auth::Session;
use crate::auth;
use crate::events::{AlertChange, AlertEvents};

/// Cada cuánto se mira si la sesión sigue abierta.
const SESSION_CHECK: Duration = Duration::from_secs(30);

/// Avisos en directo (SSE)
///
/// Eventos `alert.created` (alerta nueva) y `alert.updated` (cambio de estado o nota).
/// El campo `data` es la alerta en JSON, con la misma forma que en la lista.
///
/// El canal puede cortarse y `EventSource` vuelve a conectar solo. Lo que pase
/// mientras tanto no se repite: al conectar (evento `open`) hay que volver a pedir
/// la lista. Tenerlo abierto no alarga la sesión.
#[utoipa::path(
    get,
    path = "/stream",
    operation_id = "stream_alerts",
    tag = "alertas",
    responses((status = 200, body = Alert, content_type = "text/event-stream"))
)]
pub async fn stream(
    State(pool): State<PgPool>,
    State(events): State<AlertEvents>,
    Extension(session): Extension<Session>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let updates = updates(pool, &events, session.token().to_owned(), SESSION_CHECK);
    Sse::new(updates).keep_alive(KeepAlive::default())
}

struct Subscription {
    pool: PgPool,
    changes: Receiver<AlertChange>,
    token: String,
    session_check: Interval,
}

fn updates(
    pool: PgPool,
    events: &AlertEvents,
    token: String,
    check_every: Duration,
) -> impl Stream<Item = Result<Event, Infallible>> + use<> {
    let subscription = Subscription {
        pool,
        changes: events.subscribe(),
        token,
        session_check: interval_at(Instant::now() + check_every, check_every),
    };
    unfold(subscription, |mut subscription| async {
        let event = subscription.next_event().await?;
        Some((Ok(event), subscription))
    })
}

impl Subscription {
    /// `None` corta el canal, y el navegador vuelve a conectar (o va al login).
    async fn next_event(&mut self) -> Option<Event> {
        loop {
            tokio::select! {
                change = self.changes.recv() => {
                    // Un error es que este navegador va tan lento que se ha perdido
                    // avisos: al reconectar volverá a pedir la lista.
                    let (name, id) = match change.ok()? {
                        AlertChange::Created(id) => ("alert.created", id),
                        AlertChange::Updated(id) => ("alert.updated", id),
                    };
                    match alerts::find(&self.pool, id).await {
                        Ok(Some(detail)) => {
                            return Event::default().event(name).json_data(detail.alert).ok();
                        }
                        Ok(None) => {}
                        Err(error) => {
                            tracing::error!(%error, "no se pudo leer la alerta de un aviso");
                            return None;
                        }
                    }
                }
                _ = self.session_check.tick() => {
                    if !auth::session_is_open(&self.pool, &self.token).await.unwrap_or(false) {
                        return None;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt;
    use tokio::time::timeout;

    use super::*;

    #[sqlx::test]
    async fn the_stream_ends_with_the_session_and_does_not_extend_it(pool: PgPool) {
        auth::create_user(&pool, "ana", "una clave de prueba", false)
            .await
            .unwrap();
        let token = auth::open_session(&pool).await.unwrap();
        sqlx::raw_sql("UPDATE session SET expires_at = now() + interval '2 seconds'")
            .execute(&pool)
            .await
            .unwrap();
        let check_every = Duration::from_millis(50);
        // Con nombre, para que siga vivo: sin emisor, el canal se cierra solo.
        let events = AlertEvents::default();
        let stream = updates(pool, &events, token, check_every);
        let mut stream = std::pin::pin!(stream);

        let open = timeout(Duration::from_millis(500), stream.next()).await;
        assert!(open.is_err(), "con la sesión abierta, el canal espera");
        let ended = timeout(Duration::from_secs(5), stream.next()).await;
        assert!(matches!(ended, Ok(None)), "al caducar, se corta");
    }
}
