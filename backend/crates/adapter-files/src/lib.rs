//! Adaptador de ficheros: lee los ficheros JSONL del contrato.
//!
//! Implementa el puerto `ContractSource`. Solo **lee** el directorio de datos:
//! nunca escribe en él (regla de seguridad del proyecto).
//!
//! Cómo lee un fichero:
//! 1. Calcula la huella de la primera línea y decide, con la regla del dominio
//!    (`must_restart`), si hay que volver a empezar.
//! 2. Lee desde la posición guardada hasta `max_chunk` bytes y se queda solo
//!    con las líneas completas (las que terminan en `\n`).
//! 3. Cada línea se valida con el JSON Schema de `contract/v1/` y se convierte
//!    al tipo del dominio. Las inválidas se devuelven aparte con su posición.

mod schemas;
mod wire;

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use nids_application::PortError;
use nids_application::ports::{Chunk, ContractSource, ReadOutcome};
use nids_domain::ingest::{Batch, ContractFile, Cursor, InvalidLine, must_restart};
use sha2::{Digest, Sha256};

use crate::schemas::Schemas;

/// Bytes de la primera línea que entran en la huella. Bastan para distinguir
/// un fichero de otro (llevan un UUID y una hora) y acotan la lectura.
const FINGERPRINT_BYTES: usize = 4096;

/// Tamaño por defecto de cada lectura: unas 15 000 líneas de tráfico.
pub const DEFAULT_MAX_CHUNK: usize = 4 * 1024 * 1024;

/// Directorio de datos con los ficheros del contrato.
///
/// `Clone` es barato: los esquemas compilados van dentro de un `Arc`.
#[derive(Debug, Clone)]
pub struct JsonlDirectory {
    dir: PathBuf,
    max_chunk: usize,
    schemas: Arc<Schemas>,
}

/// Error al preparar el adaptador (un esquema de `contract/v1/` no compila).
#[derive(Debug)]
pub struct SchemaError(String);

impl std::fmt::Display for SchemaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "esquema del contrato inválido: {}", self.0)
    }
}

impl std::error::Error for SchemaError {}

impl JsonlDirectory {
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, SchemaError> {
        Ok(Self {
            dir: dir.into(),
            max_chunk: DEFAULT_MAX_CHUNK,
            schemas: Arc::new(Schemas::compile()?),
        })
    }

    /// Cambia el tamaño máximo de cada lectura (útil en los tests).
    pub fn with_max_chunk(mut self, bytes: usize) -> Self {
        self.max_chunk = bytes.max(1);
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// La lectura en sí, con E/S bloqueante de la biblioteca estándar.
    fn read_blocking(&self, file: ContractFile, from: &Cursor) -> io::Result<ReadOutcome> {
        let path = self.dir.join(file.file_name());
        let mut f = match File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(ReadOutcome::Missing),
            Err(e) => return Err(e),
        };
        let len = f.metadata()?.len();
        let fingerprint = first_line_fingerprint(&mut f)?;

        let restarted = must_restart(from, len, fingerprint.as_deref());
        let start = if restarted { 0 } else { from.offset };

        f.seek(SeekFrom::Start(start))?;
        let available = len.saturating_sub(start);
        let (buf, at_end) = read_complete_lines(&mut f, available, self.max_chunk)?;

        let mut batch = Batch::empty(file);
        let mut invalid = Vec::new();
        let mut lines = 0;
        let mut pos = 0usize;
        for raw in buf.split_inclusive(|b| *b == b'\n') {
            let line_offset = start + pos as u64;
            pos += raw.len();
            lines += 1;
            let text = trim_line_end(raw);
            if text.iter().all(u8::is_ascii_whitespace) {
                continue; // una línea vacía no es un error del detector
            }
            if let Err(reason) = wire::parse_into(&self.schemas, text, &mut batch) {
                invalid.push(InvalidLine {
                    offset: line_offset,
                    reason,
                });
            }
        }

        Ok(ReadOutcome::Chunk(Chunk {
            restarted,
            next: Cursor {
                offset: start + buf.len() as u64,
                fingerprint,
            },
            lines,
            batch,
            invalid,
            at_end,
        }))
    }
}

#[async_trait]
impl ContractSource for JsonlDirectory {
    async fn read(&self, file: ContractFile, from: &Cursor) -> Result<ReadOutcome, PortError> {
        // Leer un fichero bloquea el hilo. `spawn_blocking` lo hace en un hilo
        // aparte para no frenar al resto de tareas de Tokio (la API, el SSE...).
        let this = self.clone();
        let from = from.clone();
        tokio::task::spawn_blocking(move || this.read_blocking(file, &from))
            .await
            .map_err(PortError::new)?
            .map_err(PortError::new)
    }
}

/// Huella (SHA-256 en hexadecimal) del principio de la primera línea, o `None`
/// si la primera línea aún no está completa.
fn first_line_fingerprint(f: &mut File) -> io::Result<Option<String>> {
    f.seek(SeekFrom::Start(0))?;
    let mut head = Vec::with_capacity(FINGERPRINT_BYTES);
    f.by_ref()
        .take(FINGERPRINT_BYTES as u64)
        .read_to_end(&mut head)?;
    let end = match head.iter().position(|b| *b == b'\n') {
        Some(i) => i + 1,
        // Línea más larga que el límite: su principio ya no cambiará.
        None if head.len() == FINGERPRINT_BYTES => head.len(),
        None => return Ok(None),
    };
    let digest = Sha256::digest(&head[..end]);
    Ok(Some(digest.iter().map(|b| format!("{b:02x}")).collect()))
}

/// Lee hasta `max_chunk` bytes y se queda hasta el último `\n`. Si en ese
/// trozo no hay ninguno (una línea enorme), sigue leyendo hasta encontrarlo.
/// Devuelve también si se ha llegado al final de lo disponible.
fn read_complete_lines(
    f: &mut File,
    available: u64,
    max_chunk: usize,
) -> io::Result<(Vec<u8>, bool)> {
    let mut buf = Vec::new();
    let mut want = max_chunk as u64;
    loop {
        let to_read = want.min(available) - buf.len() as u64;
        f.by_ref().take(to_read).read_to_end(&mut buf)?;
        let read_all = buf.len() as u64 >= available;
        if let Some(last_nl) = buf.iter().rposition(|b| *b == b'\n') {
            buf.truncate(last_nl + 1);
            return Ok((buf, read_all));
        }
        if read_all {
            // Solo hay una línea a medias: se deja para la próxima vuelta.
            buf.clear();
            return Ok((buf, true));
        }
        want = want.saturating_mul(2);
    }
}

/// Quita el `\n` final (y un `\r` previo, por si el fichero viene de Windows).
fn trim_line_end(raw: &[u8]) -> &[u8] {
    let raw = raw.strip_suffix(b"\n").unwrap_or(raw);
    raw.strip_suffix(b"\r").unwrap_or(raw)
}

#[cfg(test)]
mod tests;
