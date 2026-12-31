// Traemos los sub-módulos
mod admin_commands;
mod auth_commands;
mod backup_commands;
mod dictado_commands;
mod entity_commands;
mod entry_commands;
mod export_commands;
mod module_commands;
mod professional_profile_commands;
mod seed_commands;

// Re-exportamos todo al exterior
pub use admin_commands::*;
pub use auth_commands::*;
pub use backup_commands::*;
pub use dictado_commands::*;
pub use entity_commands::*;
pub use entry_commands::*;
pub use export_commands::*;
pub use module_commands::*;
pub use professional_profile_commands::*;
pub use seed_commands::*;

// `record_audit` vive en `core::api` (servicio puro, sin Tauri). Se
// re-exporta acá para conservar los call sites `super::record_audit`.
pub use crate::core::api::{record_audit, record_audit_anon};

// --- HELPERS ---

use crate::error::{CommandError, ERR_DB_NOT_INITIALIZED, ERR_VAULT_LOCKED};
use crate::security::fs_guard;
use crate::types::{DataKey, DbState};
use rusqlite::Connection;
use std::path::Path;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions as FsOpenOptions};
use zeroize::Zeroizing;

/// Ejecuta operaciones sobre la DB manteniendo el Mutex bloqueado el menor tiempo posible.
/// Recibe una función (closure) que usa la conexión, y devuelve su resultado.
///
/// El closure trabaja en `CommandError`: los `map_err(|e| e.to_string())?` y
/// helpers que todavía devuelven `String` convierten solos con `?`.
pub fn with_conn<F, R>(db_state: &State<'_, DbState>, callback: F) -> Result<R, CommandError>
where
    F: FnOnce(&Connection) -> Result<R, CommandError>,
{
    let guard = db_state.0.lock().unwrap();
    let conn = guard
        .as_ref()
        .ok_or_else(|| CommandError::new(ERR_DB_NOT_INITIALIZED))?;
    callback(conn) // Se ejecuta, y al salir de esta línea, el Mutex se libera
}

/// Helper: Extraer la data key del DataKey state.
/// Igual que `get_key`: la copia que se devuelve se zeroizea al soltarse.
pub fn get_data_key(data_key_state: &DataKey) -> Result<Zeroizing<[u8; 32]>, CommandError> {
    let guard = data_key_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))?;
    guard
        .as_ref()
        .map(|k| Zeroizing::new(**k))
        .ok_or_else(|| CommandError::new(ERR_VAULT_LOCKED))
}

fn is_uri_path(path: &str) -> bool {
    path.starts_with("content://") || path.starts_with("file://")
}

/// Lee un archivo elegido por el usuario: path de filesystem en desktop o
/// URI `content://`/`file://` en mobile (vía plugin fs, que usa el
/// ContentResolver de Android).
pub(crate) fn read_user_file<R: Runtime>(
    app: &AppHandle<R>,
    source: &str,
) -> Result<Vec<u8>, CommandError> {
    if is_uri_path(source) {
        let path = FilePath::from_str_compat(source)?;
        app.fs()
            .read(path)
            .map_err(|e| CommandError::internal(format!("No se pudo leer el archivo: {}", e)))
    } else {
        std::fs::read(source)
            .map_err(|e| CommandError::internal(format!("No se pudo leer el archivo: {}", e)))
    }
}

/// Escribe bytes en un destino elegido por el usuario: path en desktop o
/// URI `content://`/`file://` en mobile (SAF / `ACTION_CREATE_DOCUMENT`).
pub(crate) fn write_user_file<R: Runtime>(
    app: &AppHandle<R>,
    dest: &str,
    bytes: &[u8],
) -> Result<(), CommandError> {
    use std::io::Write;

    if is_uri_path(dest) {
        let path = FilePath::from_str_compat(dest)?;
        let mut opts = FsOpenOptions::new();
        opts.write(true).read(false).create(true).truncate(true);
        let mut file = app
            .fs()
            .open(path, opts)
            .map_err(|e| CommandError::internal(format!("No se pudo abrir el destino: {}", e)))?;
        file.write_all(bytes)
            .map_err(|e| CommandError::internal(format!("No se pudo escribir el archivo: {}", e)))?;
        let _ = file.flush();
        Ok(())
    } else {
        // PHI en reposo: best-effort porque el destino lo eligió el usuario.
        fs_guard::write_private_best_effort(Path::new(dest), bytes)
            .map_err(|e| CommandError::internal(format!("No se pudo escribir el archivo: {}", e)))
    }
}

/// Helper de parseo para `FilePath` sin depender del tipo de error de FromStr.
trait FilePathParseCompat: Sized {
    fn from_str_compat(value: &str) -> Result<Self, CommandError>;
}

impl FilePathParseCompat for FilePath {
    fn from_str_compat(value: &str) -> Result<Self, CommandError> {
        use std::str::FromStr;
        FilePath::from_str(value).map_err(|_| CommandError::internal("Ruta inválida"))
    }
}
