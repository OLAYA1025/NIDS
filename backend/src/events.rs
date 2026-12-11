//! Avisos internos de que una alerta ha cambiado: los emiten la ingesta y la API,
//! y los recibe el canal en directo (`/stream`).

use tokio::sync::broadcast;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlertChange {
    Created(Uuid),
    Updated(Uuid),
}

#[derive(Clone)]
pub struct AlertEvents(broadcast::Sender<AlertChange>);

impl Default for AlertEvents {
    fn default() -> Self {
        // Margen para un navegador lento; si se pasa, se le corta y vuelve a conectar.
        Self(broadcast::channel(256).0)
    }
}

impl AlertEvents {
    pub fn send(&self, change: AlertChange) {
        // Solo falla si nadie escucha, y entonces no hay a quién avisar.
        self.0.send(change).ok();
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AlertChange> {
        self.0.subscribe()
    }
}
