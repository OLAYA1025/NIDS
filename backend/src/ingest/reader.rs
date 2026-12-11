//! Lectura de un fichero JSONL que otro proceso sigue escribiendo.

use std::fs::File;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

use file_id::FileId;

/// Se deja de leer al pasar de aquí; el resto queda para el lote siguiente.
const BATCH_BYTES: u64 = 1024 * 1024;

/// Bytes del principio que se recuerdan para reconocer el fichero. Con 256 entran
/// el identificador y la hora de la primera línea, que cambian de un fichero a otro.
const HEAD_LEN: usize = 256;

/// Hasta dónde se ha leído un fichero y cómo reconocerlo.
#[derive(Clone, Default)]
pub struct Cursor {
    pub position: u64,
    pub file_id: Option<String>,
    /// Los primeros `min(position, HEAD_LEN)` bytes.
    pub head: Vec<u8>,
}

pub struct Batch {
    /// Líneas completas, con la posición en la que empieza cada una.
    pub lines: Vec<(u64, Vec<u8>)>,
    pub cursor: Cursor,
    /// El fichero se ha truncado o sustituido y se lee desde el principio.
    pub restarted: bool,
}

/// Lee las líneas completas que haya después de `cursor`.
///
/// Devuelve `None` si el fichero no existe o no tiene nada nuevo.
pub fn read_batch(path: &Path, cursor: &Cursor) -> io::Result<Option<Batch>> {
    let file_id = match file_id::get_file_id(path) {
        Ok(id) => inode(id),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };

    let restarted = cursor.file_id.as_ref().is_some_and(|id| *id != file_id)
        || file.metadata()?.len() < cursor.position
        || !starts_with(&mut file, &cursor.head)?;
    let mut next = if restarted {
        Cursor::default()
    } else {
        cursor.clone()
    };
    next.file_id = Some(file_id);

    let start = next.position;
    file.seek(SeekFrom::Start(start))?;
    let mut reader = BufReader::new(file);
    let mut lines = Vec::new();
    while next.position - start < BATCH_BYTES {
        let mut line = Vec::new();
        reader.read_until(b'\n', &mut line)?;
        // Sin salto de línea está a medias: se deja para la próxima vuelta.
        if line.last() != Some(&b'\n') {
            break;
        }
        let missing = HEAD_LEN - next.head.len();
        next.head.extend(line.iter().take(missing));
        let offset = next.position;
        next.position += line.len() as u64;
        lines.push((offset, line));
    }

    if lines.is_empty() && !restarted {
        return Ok(None);
    }
    Ok(Some(Batch {
        lines,
        cursor: next,
        restarted,
    }))
}

fn starts_with(file: &mut File, head: &[u8]) -> io::Result<bool> {
    let mut current = Vec::with_capacity(head.len());
    file.seek(SeekFrom::Start(0))?;
    file.take(head.len() as u64).read_to_end(&mut current)?;
    Ok(current == head)
}

/// Solo el número de fichero: el del disco puede cambiar al reiniciar el equipo.
fn inode(id: FileId) -> String {
    match id {
        FileId::Inode { inode_number, .. } => inode_number.to_string(),
        FileId::LowRes { file_index, .. } => file_index.to_string(),
        FileId::HighRes { file_id, .. } => file_id.to_string(),
    }
}
