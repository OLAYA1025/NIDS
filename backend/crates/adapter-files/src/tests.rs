//! Tests del lector: los ejemplos del contrato y los casos difíciles de la
//! guía (línea a medias, línea inválida, fichero truncado o sustituido).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use nids_application::ports::{Chunk, ContractSource, ReadOutcome};
use nids_domain::ingest::{Batch, ContractFile, Cursor};

use crate::JsonlDirectory;

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contract/v1/examples")
}

/// Primera línea del ejemplo de flujos, para construir ficheros de prueba.
fn example_flow_lines(n: usize) -> Vec<String> {
    let text = fs::read_to_string(examples_dir().join("alerts.flows.jsonl")).unwrap_or_default();
    text.lines().take(n).map(|l| format!("{l}\n")).collect()
}

async fn read(dir: &JsonlDirectory, file: ContractFile, from: &Cursor) -> Chunk {
    match dir.read(file, from).await {
        Ok(ReadOutcome::Chunk(c)) => c,
        other => panic!("se esperaba un trozo, llegó {other:?}"),
    }
}

fn flows(batch: &Batch) -> usize {
    match batch {
        Batch::AlertFlows(v) => v.len(),
        Batch::TrafficFlows(v) => v.len(),
        Batch::Dns(v) => v.len(),
        Batch::Leases(v) => v.len(),
        _ => 0,
    }
}

fn write(path: &Path, content: &str) {
    if let Err(e) = fs::write(path, content) {
        panic!("no se pudo escribir {}: {e}", path.display());
    }
}

fn tmp() -> tempfile::TempDir {
    match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("no se pudo crear un directorio temporal: {e}"),
    }
}

fn reader(dir: &Path) -> JsonlDirectory {
    match JsonlDirectory::new(dir) {
        Ok(r) => r,
        Err(e) => panic!("{e}"),
    }
}

#[tokio::test]
async fn contract_examples_are_all_valid() {
    let dir = reader(&examples_dir());

    let alerts = read(&dir, ContractFile::Alerts, &Cursor::start()).await;
    assert!(alerts.invalid.is_empty(), "{:?}", alerts.invalid);
    assert_eq!(alerts.lines, 4);
    assert_eq!(alerts.batch.len(), 4);
    assert!(alerts.at_end);

    let flows = read(&dir, ContractFile::AlertFlows, &Cursor::start()).await;
    assert!(flows.invalid.is_empty(), "{:?}", flows.invalid);
    assert_eq!(flows.batch.len(), 84);
    let size = fs::metadata(examples_dir().join("alerts.flows.jsonl"))
        .map(|m| m.len())
        .unwrap_or_default();
    assert_eq!(flows.next.offset, size);

    let traffic = read(&dir, ContractFile::TrafficFlows, &Cursor::start()).await;
    assert!(traffic.invalid.is_empty(), "{:?}", traffic.invalid);
    assert_eq!(traffic.batch.len(), 116);

    let dns = read(&dir, ContractFile::Dns, &Cursor::start()).await;
    assert!(dns.invalid.is_empty(), "{:?}", dns.invalid);
    assert_eq!(dns.batch.len(), 15);

    let leases = read(&dir, ContractFile::Leases, &Cursor::start()).await;
    assert!(leases.invalid.is_empty(), "{:?}", leases.invalid);
    assert_eq!(leases.batch.len(), 23);
}

#[tokio::test]
async fn missing_file_is_reported_as_missing() {
    let d = tmp();
    let out = reader(d.path())
        .read(ContractFile::Alerts, &Cursor::start())
        .await;
    assert!(matches!(out, Ok(ReadOutcome::Missing)));
}

#[tokio::test]
async fn half_written_last_line_waits_until_complete() {
    let d = tmp();
    let path = d.path().join("alerts.flows.jsonl");
    let lines = example_flow_lines(2);
    let half = &lines[1][..lines[1].len() / 2];
    write(&path, &format!("{}{half}", lines[0]));
    let dir = reader(d.path());

    let first = read(&dir, ContractFile::AlertFlows, &Cursor::start()).await;
    assert_eq!(flows(&first.batch), 1);
    assert_eq!(first.next.offset, lines[0].len() as u64);

    // El detector termina de escribir la línea.
    write(&path, &format!("{}{}", lines[0], lines[1]));
    let second = read(&dir, ContractFile::AlertFlows, &first.next).await;
    assert!(!second.restarted);
    assert_eq!(flows(&second.batch), 1);
    assert!(second.invalid.is_empty());
}

#[tokio::test]
async fn invalid_line_is_skipped_and_reading_continues() {
    let d = tmp();
    let lines = example_flow_lines(2);
    let bad = "{\"flow_id\": \"no-es-un-uuid\"}\n";
    let not_json = "esto no es json\n";
    write(
        &d.path().join("alerts.flows.jsonl"),
        &format!("{}{bad}{not_json}{}", lines[0], lines[1]),
    );

    let chunk = read(
        &reader(d.path()),
        ContractFile::AlertFlows,
        &Cursor::start(),
    )
    .await;
    assert_eq!(chunk.lines, 4);
    assert_eq!(flows(&chunk.batch), 2);
    assert_eq!(chunk.invalid.len(), 2);
    assert_eq!(chunk.invalid[0].offset, lines[0].len() as u64);
    assert!(
        chunk.invalid[0].reason.contains("esquema"),
        "{}",
        chunk.invalid[0].reason
    );
    assert!(chunk.invalid[1].reason.contains("no es JSON"));
}

#[tokio::test]
async fn unknown_fields_are_ignored() {
    let d = tmp();
    let line = example_flow_lines(1)[0].replacen('{', "{\"campo_nuevo\": 1, ", 1);
    write(&d.path().join("alerts.flows.jsonl"), &line);
    let chunk = read(
        &reader(d.path()),
        ContractFile::AlertFlows,
        &Cursor::start(),
    )
    .await;
    assert!(chunk.invalid.is_empty(), "{:?}", chunk.invalid);
    assert_eq!(flows(&chunk.batch), 1);
}

#[tokio::test]
async fn truncated_file_is_read_from_the_start() {
    let d = tmp();
    let path = d.path().join("alerts.flows.jsonl");
    let lines = example_flow_lines(3);
    write(&path, &lines.concat());
    let dir = reader(d.path());
    let first = read(&dir, ContractFile::AlertFlows, &Cursor::start()).await;

    write(&path, &lines[0]); // el mismo principio, pero más corto
    let again = read(&dir, ContractFile::AlertFlows, &first.next).await;
    assert!(again.restarted);
    assert_eq!(flows(&again.batch), 1);
}

#[tokio::test]
async fn replaced_file_is_read_from_the_start() {
    let d = tmp();
    let path = d.path().join("alerts.flows.jsonl");
    let lines = example_flow_lines(4);
    write(&path, &lines[..2].concat());
    let dir = reader(d.path());
    let first = read(&dir, ContractFile::AlertFlows, &Cursor::start()).await;

    // Otro fichero con el mismo nombre y más largo: la posición antigua cabría,
    // pero la huella de la primera línea delata el cambio.
    write(&path, &lines[1..].concat());
    let again = read(&dir, ContractFile::AlertFlows, &first.next).await;
    assert!(again.restarted);
    assert_eq!(flows(&again.batch), 3);
}

#[tokio::test]
async fn small_chunks_read_everything_in_several_steps() {
    let d = tmp();
    let path = d.path().join("alerts.flows.jsonl");
    let lines = example_flow_lines(5);
    let mut f = match fs::File::create(&path) {
        Ok(f) => f,
        Err(e) => panic!("{e}"),
    };
    for l in &lines {
        let _ = f.write_all(l.as_bytes());
    }
    drop(f);

    // Cada lectura admite poco más de una línea.
    let dir = reader(d.path()).with_max_chunk(lines[0].len() + 10);
    let mut cursor = Cursor::start();
    let mut total = 0;
    let mut rounds = 0;
    loop {
        let chunk = read(&dir, ContractFile::AlertFlows, &cursor).await;
        total += flows(&chunk.batch);
        cursor = chunk.next;
        rounds += 1;
        if chunk.at_end || rounds > 20 {
            break;
        }
    }
    assert_eq!(total, 5);
    assert!(rounds >= 5);
}
