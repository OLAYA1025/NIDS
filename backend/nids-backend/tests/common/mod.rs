//! Utilidades compartidas por los tests de punta a punta.

#![allow(dead_code)] // cada fichero de tests usa solo una parte

use std::path::{Path, PathBuf};

use axum::Router;
use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use nids_application::ingest::StepOutcome;
use nids_backend::{Components, data_source};
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

pub fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contract/v1/examples")
}

/// Líneas de un fichero de ejemplo, ya convertidas a JSON.
pub fn example_lines(file: &str) -> Vec<Value> {
    std::fs::read_to_string(examples_dir().join(file))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub const USER: &str = "admin";
pub const PASSWORD: &str = "contraseña de pruebas";

/// La aplicación completa sobre una base de datos de test, con la cuenta
/// creada y una sesión iniciada (`cookie`).
pub struct TestApp {
    pub components: Components,
    pub router: Router,
    pub cookie: String,
}

impl TestApp {
    pub async fn new(pool: PgPool) -> Self {
        let components = Components::new(pool);
        let router = components.router();
        if let Err(e) = components.auth().create_user(USER, PASSWORD).await {
            panic!("no se pudo crear la cuenta: {e}");
        }
        let mut app = Self {
            components,
            router,
            cookie: String::new(),
        };
        app.cookie = app
            .login(PASSWORD)
            .await
            .unwrap_or_else(|| panic!("login fallido"));
        app
    }

    /// Inicia sesión; devuelve la cookie (`nombre=valor`) si sale bien.
    pub async fn login(&self, password: &str) -> Option<String> {
        let body = serde_json::json!({"username": USER, "password": password}).to_string();
        let request = Request::post("/api/v1/auth/login")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap_or_default();
        let response = match self.router.clone().oneshot(request).await {
            Ok(r) => r,
            Err(never) => match never {},
        };
        if response.status() != StatusCode::OK {
            return None;
        }
        response
            .headers()
            .get(SET_COOKIE)?
            .to_str()
            .ok()?
            .split(';')
            .next()
            .map(str::to_owned)
    }

    /// Crea la aplicación e ingiere todos los ejemplos del contrato.
    pub async fn with_examples(pool: PgPool) -> Self {
        let app = Self::new(pool).await;
        app.ingest(&examples_dir()).await;
        app
    }

    /// Ingiere todo lo que haya en `dir`, fichero a fichero.
    pub async fn ingest(&self, dir: &Path) {
        let source = match data_source(dir) {
            Ok(s) => s,
            Err(e) => panic!("{e}"),
        };
        for ingest in self.components.ingesters(source) {
            for _ in 0..10_000 {
                match ingest.step().await {
                    Ok(StepOutcome::Progress { more: true, .. }) => continue,
                    Ok(_) => break,
                    Err(e) => panic!("fallo de ingesta: {e}"),
                }
            }
        }
    }

    pub async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = match self.router.clone().oneshot(request).await {
            Ok(r) => r,
            Err(never) => match never {},
        };
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .map(|b| b.to_bytes())
            .unwrap_or_default();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// GET con la sesión iniciada.
    pub async fn get(&self, uri: &str) -> (StatusCode, Value) {
        let request = Request::get(uri)
            .header(COOKIE, &self.cookie)
            .body(Body::empty())
            .unwrap_or_default();
        self.send(request).await
    }

    /// GET sin cookie.
    pub async fn get_anonymous(&self, uri: &str) -> (StatusCode, Value) {
        self.send(Request::get(uri).body(Body::empty()).unwrap_or_default())
            .await
    }

    /// Petición con cuerpo JSON y la sesión iniciada.
    pub async fn send_json(&self, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(COOKIE, &self.cookie)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap_or_default();
        self.send(request).await
    }
}
