use crate::commands::public_key_at;
use crate::db::migrations::MIGRATIONS;
use crate::security::audit_chain::{self, ChainStatus};
use crate::security::crypto;
use crate::security::fs_guard;
use crate::security::seed;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MANIFEST_FILENAME: &str = "manifest.json";
pub const BACKUP_PREFIX: &str = "respaldo-";
const DB_FILENAME: &str = "historia_clinica.db";
/// Tope de seguridad para descomprimir un respaldo .zip (PHI local).
const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 200;

/// Un archivo dentro del respaldo, con su huella de integridad.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FileEntry {
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
}

/// Índice del respaldo: versión de app/esquema + huellas de cada archivo.
/// Todo el contenido listado ya está cifrado en reposo (la DB y los wraps
/// son incomprensibles sin contraseña o frase semilla).
///
/// El manifest se firma con la llave de firma del admin que lo crea
/// (Ed25519 sobre el material canónico de abajo). `signer_*`/`signature`
/// quedan vacíos en manifest legítmos anteriores a esta versión
/// (`serde(default)`), que se tratan como "sin firma".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    pub app_version: String,
    pub schema_version: u32,
    pub created_at: String,
    pub files: Vec<FileEntry>,
    /// Head de la cadena de auditoría al crear el respaldo. Firmado dentro
    /// del manifest; `None` en respaldos anteriores a v003/2.3 (se aceptan,
    /// pero sin ancla de auditoría).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit_head_hash: Option<String>,
    #[serde(default)]
    pub signer_user_id: String,
    /// Informativa: no se usa para verificar. La pública con la que se
    /// verifica viene del histórico local `signing_keys` (única fuente
    /// confiable — una clave embebida en el propio manifest es forjable).
    #[serde(default)]
    pub signer_public_key: String,
    #[serde(default)]
    pub signature: String,
}

/// Material canónico firmado: mismo orden de campos que `Manifest`
/// (menos los campos de firma). No reutiliza `signed_hash` de
/// `entry_commands`: ese es el convenio de las entries, no este.
#[derive(Serialize)]
struct ManifestSignable<'a> {
    app_version: &'a str,
    schema_version: u32,
    created_at: &'a str,
    files: &'a [FileEntry],
    /// Se omite cuando es `None` para que los manifests viejos sigan
    /// verificando con el mismo material de firma.
    #[serde(skip_serializing_if = "Option::is_none")]
    audit_head_hash: Option<&'a str>,
}

impl Manifest {
    fn signing_material(&self) -> Vec<u8> {
        serde_json::to_vec(&ManifestSignable {
            app_version: &self.app_version,
            schema_version: self.schema_version,
            created_at: &self.created_at,
            files: &self.files,
            audit_head_hash: self.audit_head_hash.as_deref(),
        })
        .expect("serializar Manifest nunca falla")
    }
}

/// Resultado de verificar la firma del manifest contra las llaves locales.
#[derive(Debug, PartialEq)]
pub enum SignatureStatus {
    /// La firma coincide con la pública vigente del firmante en esta
    /// instalación (`signing_keys`, resuelta por fecha del manifest).
    Verified,
    /// No hay forma de verificar con las llaves locales: manifest sin
    /// firma (legado) o firmante desconocido aquí (p. ej. restauración
    /// desde otra instalación). El restore requiere confirmación explícita.
    Unverifiable(String),
    /// El firmante es conocido localmente y la firma NO coincide:
    /// manifest alterado o firmado por otra llave. Restore bloqueado.
    Forged(String),
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// DB propia de un módulo (`fichio-<module_id>.db`, `module-contract.md` §7).
fn is_module_db(name: &str) -> bool {
    name.starts_with("fichio-") && name.ends_with(".db") && name.len() > "fichio-.db".len()
}

/// Archivos que integran un respaldo: base del Core, DBs de módulos
/// (`fichio-*.db`), wraps y vaults. El blind index ya no tiene sal: su clave
/// se deriva de la DataKey (que viaja en los wraps).
fn is_backup_candidate(name: &str) -> bool {
    name == DB_FILENAME
        || is_module_db(name)
        || name.starts_with(".data_key.")
        || name == seed::SEED_META_FILENAME
        || (name.starts_with("vault_") && (name.ends_with(".bin") || name.ends_with(".salt")))
}

/// `-wal` puede contener writes todavía no checkpointeados; `-shm` es una
/// memoria compartida que SQLite recrea y **nunca** debe respaldarse.
fn is_wal_sidecar(name: &str) -> bool {
    name.ends_with("-wal")
}

fn is_shm_sidecar(name: &str) -> bool {
    name.ends_with("-shm")
}

/// Vuelca el WAL dentro del `.db` para que el archivo quede autocontenido.
pub fn checkpoint(conn: &rusqlite::Connection) -> Result<(), String> {
    let (busy, _log, _checkpointed): (i64, i64, i64) = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|e| format!("Error en wal_checkpoint: {}", e))?;
    if busy != 0 {
        return Err(
            "Hay otra conexión activa a la base de datos; no se puede completar la operación."
                .to_string(),
        );
    }
    Ok(())
}

// =======================================================================
// CREAR
// =======================================================================

/// Crea un respaldo completo en `dest_parent/respaldo-{timestamp}/` y
/// devuelve (ruta, manifest). El manifest se firma con la llave privada
/// del admin (`signing_key_bytes`) y ancla su identidad en `signer_user_id`.
pub fn create_backup(
    conn: &rusqlite::Connection,
    app_dir: &Path,
    dest_parent: &Path,
    signer_user_id: &str,
    signing_key_bytes: &[u8; 32],
) -> Result<(PathBuf, Manifest), String> {
    checkpoint(conn)?;

    if !app_dir.join(DB_FILENAME).exists() {
        return Err("No se encontró la base de datos para respaldar.".to_string());
    }

    // Destino con timestamp (y desempate si existe en el mismo segundo)
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut dest = dest_parent.join(format!("{}{}", BACKUP_PREFIX, ts));
    let mut n = 1;
    while dest.exists() {
        dest = dest_parent.join(format!("{}{}-{}", BACKUP_PREFIX, ts, n));
        n += 1;
    }
    // El destino lo elige el usuario (puede ser un pendrive exFAT): los
    // permisos son best-effort para no abortar el respaldo.
    fs_guard::ensure_private_dir_best_effort(&dest);

    // Recolectar archivos candidatos (sidecars WAL solo si quedó contenido)
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(app_dir)
        .map_err(|e| format!("No se pudo leer el directorio de datos: {}", e))?
    {
        let entry = entry.map_err(|e| format!("Error leyendo directorio: {}", e))?;
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_backup_candidate(&name) {
            names.push(name);
        } else if is_wal_sidecar(&name) {
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if len > 0 {
                names.push(name);
            }
        }
    }
    names.sort();

    // Copiar + hashear
    let mut files = Vec::with_capacity(names.len());
    for name in names {
        let bytes = fs::read(app_dir.join(&name))
            .map_err(|e| format!("No se pudo leer '{}': {}", name, e))?;
        let entry = FileEntry {
            sha256: sha256_hex(&bytes),
            bytes: bytes.len() as u64,
            name: name.clone(),
        };
        fs_guard::write_private_best_effort(&dest.join(&name), &bytes)
            .map_err(|e| format!("No se pudo copiar '{}': {}", name, e))?;
        files.push(entry);
    }

    // created_at en UTC (mismo formato que `signing_keys.valid_from`) para
    // que la resolución histórica de la llave pública compare consistente.
    let mut manifest = Manifest {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version: MIGRATIONS.len() as u32,
        created_at: chrono::Utc::now().to_rfc3339(),
        files,
        audit_head_hash: Some(audit_chain::head_hash(conn)?),
        signer_user_id: signer_user_id.to_string(),
        signer_public_key: crypto::public_key_hex(signing_key_bytes),
        signature: String::new(),
    };
    let material_hash: [u8; 32] = Sha256::digest(manifest.signing_material()).into();
    manifest.signature = crypto::sign_hash(&material_hash, signing_key_bytes)?;

    fs_guard::write_private_best_effort(
        &dest.join(MANIFEST_FILENAME),
        &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("No se pudo escribir el manifest: {}", e))?;

    println!(
        "📦 [Backup] Respaldo creado en {:?} ({} archivos)",
        dest,
        manifest.files.len()
    );

    Ok((dest, manifest))
}

// =======================================================================
// ARCHIVO .ZIP (mobile: SAF guarda/elige un único archivo)
// =======================================================================

/// Empaqueta un directorio de respaldo (manifest + archivos planos) en un
/// `.zip` con las entradas en la raíz. No acepta subdirectorios.
pub fn zip_backup_dir(src_dir: &Path) -> Result<Vec<u8>, String> {
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(src_dir)
        .map_err(|e| format!("No se pudo leer el respaldo temporal: {}", e))?
    {
        let entry = entry.map_err(|e| format!("Error leyendo el respaldo temporal: {}", e))?;
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == MANIFEST_FILENAME {
            names.push(name);
        } else {
            validate_file_name(&name)?;
            names.push(name);
        }
    }
    names.sort();
    if !names.iter().any(|n| n == MANIFEST_FILENAME) {
        return Err("El respaldo temporal no tiene manifest.json.".to_string());
    }

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for name in names {
        let bytes = fs::read(src_dir.join(&name))
            .map_err(|e| format!("No se pudo leer '{}': {}", name, e))?;
        writer
            .start_file(name.as_str(), options)
            .map_err(|e| format!("No se pudo empaquetar '{}': {}", name, e))?;
        writer
            .write_all(&bytes)
            .map_err(|e| format!("No se pudo escribir '{}' en el zip: {}", name, e))?;
    }
    let cursor = writer
        .finish()
        .map_err(|e| format!("No se pudo cerrar el archivo .zip: {}", e))?;
    Ok(cursor.into_inner())
}

/// Descomprime un respaldo `.zip` a un directorio temporal. Solo admite
/// entradas planas con los nombres válidos de un respaldo (manifest, DBs,
/// wraps/vaults, seed_meta, sidecars WAL/`-shm`); rechaza rutas con
/// separadores/`..` y limita entradas y tamaño total.
pub fn extract_backup_zip(bytes: &[u8], dest_dir: &Path) -> Result<(), String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("No es un archivo de respaldo .zip válido: {}", e))?;
    fs_guard::ensure_private_dir(dest_dir)
        .map_err(|e| format!("No se pudo preparar el directorio temporal: {}", e))?;

    let mut total: u64 = 0;
    let mut files = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Entrada corrupta en el .zip: {}", e))?;
        let name = entry.name().to_string();
        if entry.is_dir() {
            return Err(format!("El respaldo no puede contener carpetas: {:?}", name));
        }
        if name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || name == "."
            || name == ".."
        {
            return Err(format!("Nombre de archivo inválido en el .zip: {:?}", name));
        }
        if name != MANIFEST_FILENAME {
            if is_shm_sidecar(&name) {
                // `-shm` es efímero: se ignora igual que en validate_backup.
                continue;
            }
            validate_file_name(&name)?;
            if !is_backup_candidate(&name) && !is_wal_sidecar(&name) {
                return Err(format!("Archivo no permitido en el respaldo: {:?}", name));
            }
        }

        files += 1;
        if files > MAX_ARCHIVE_ENTRIES {
            return Err("El respaldo .zip tiene demasiados archivos.".to_string());
        }
        let remaining = MAX_ARCHIVE_UNCOMPRESSED_BYTES.saturating_sub(total);
        let mut content = Vec::new();
        entry
            .by_ref()
            .take(remaining + 1)
            .read_to_end(&mut content)
            .map_err(|e| format!("No se pudo leer '{}' del .zip: {}", name, e))?;
        if content.len() as u64 > remaining {
            return Err("El respaldo .zip supera el tamaño máximo permitido.".to_string());
        }
        total += content.len() as u64;
        fs_guard::write_private(&dest_dir.join(&name), &content)
            .map_err(|e| format!("No se pudo extraer '{}': {}", name, e))?;
    }

    if files == 0 {
        return Err("El archivo .zip está vacío.".to_string());
    }
    Ok(())
}

// =======================================================================
// VALIDAR
// =======================================================================

pub fn read_manifest(src: &Path) -> Result<Manifest, String> {
    let path = src.join(MANIFEST_FILENAME);
    let raw = fs::read(&path)
        .map_err(|e| format!("No se encontró {}: {}", MANIFEST_FILENAME, e))?;
    serde_json::from_slice(&raw).map_err(|e| format!("manifest.json inválido: {}", e))
}

/// Un manifest malicioso podría listar rutas relativas para escribir fuera
/// del directorio. Solo aceptamos nombres de archivo planos.
fn validate_file_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name == "."
        || name == ".."
        || name == MANIFEST_FILENAME
    {
        return Err(format!("Nombre de archivo inválido en el respaldo: {:?}", name));
    }
    Ok(())
}

/// Prefijo que permite distinguir un fallo de cadena de otros errores de
/// validación (para mapearlo a `ERR_BACKUP_AUDIT_INVALID` en el command).
pub const AUDIT_CHAIN_ERROR_PREFIX: &str = "audit_chain: ";

/// Verifica la cadena de auditoría de una DB y que su head coincida con el
/// valor firmado en el manifest. `expected` viene de un manifest ya
/// validado por hashes.
pub fn verify_audit_head(conn: &Connection, expected: &str) -> Result<(), String> {
    let status = audit_chain::verify(conn)?;
    let ChainStatus {
        ok,
        head,
        broken_at,
        reason,
        ..
    } = status;

    if !ok {
        return Err(format!(
            "{}la cadena de auditoría del respaldo está rota en el evento #{}: {}",
            AUDIT_CHAIN_ERROR_PREFIX,
            broken_at.unwrap_or_default(),
            reason.unwrap_or_else(|| "motivo desconocido".to_string())
        ));
    }
    if head != expected {
        return Err(format!(
            "{}el head de auditoría no coincide con el manifest firmado",
            AUDIT_CHAIN_ERROR_PREFIX
        ));
    }
    Ok(())
}

/// Verifica integridad (SHA-256 por archivo), compatibilidad de esquema y,
/// si el manifest tiene ancla, la cadena de auditoría del respaldo.
pub fn validate_backup(src: &Path) -> Result<Manifest, String> {
    let manifest = read_manifest(src)?;

    if manifest.files.is_empty() {
        return Err("El respaldo no contiene archivos.".to_string());
    }

    let current = MIGRATIONS.len() as u32;
    if manifest.schema_version > current {
        return Err(format!(
            "El respaldo fue creado por una versión más nueva de la app (esquema {}, esta app soporta {}). Actualizá la aplicación.",
            manifest.schema_version, current
        ));
    }

    let mut has_db = false;
    for f in &manifest.files {
        validate_file_name(&f.name)?;
        // El restore escribe nombres planos en app_dir: aceptar cualquier
        // archivo permitiría depositar basura arbitraria en el directorio
        // de datos. Solo se restauran piezas de un respaldo real.
        if !is_backup_candidate(&f.name)
            && !is_wal_sidecar(&f.name)
            && !is_shm_sidecar(&f.name)
        {
            return Err(format!("Archivo no permitido en el respaldo: {:?}", f.name));
        }

        // Compatibilidad con respaldos viejos que incluían `-shm`: es un
        // archivo efímero que cambia con solo abrir la DB. No se valida ni
        // se restaura; SQLite lo recrea.
        if is_shm_sidecar(&f.name) {
            continue;
        }

        if f.name == DB_FILENAME {
            has_db = true;
        }
        let path = src.join(&f.name);
        let bytes = fs::read(&path).map_err(|_| {
            format!("Falta el archivo '{}' dentro del respaldo.", f.name)
        })?;
        if bytes.len() as u64 != f.bytes {
            return Err(format!(
                "El archivo '{}' no coincide en tamaño con el manifest.",
                f.name
            ));
        }
        if sha256_hex(&bytes) != f.sha256 {
            return Err(format!(
                "El archivo '{}' está corrupto o alterado (hash no coincide).",
                f.name
            ));
        }
    }

    if !has_db {
        return Err("El respaldo no incluye la base de datos.".to_string());
    }

    // Ancla de auditoría (2.3): si el manifest la trae, la DB restaurada
    // tiene que verificar y terminar en ese head. Los respaldos viejos
    // (sin `audit_head_hash`) se aceptan como antes.
    if let Some(expected) = &manifest.audit_head_hash {
        let conn = Connection::open_with_flags(
            src.join(DB_FILENAME),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| {
            format!(
                "No se pudo abrir la DB del respaldo para verificar auditoría: {}",
                e
            )
        })?;
        verify_audit_head(&conn, expected)?;
    }

    Ok(manifest)
}

// =======================================================================
// FIRMA DEL MANIFEST
// =======================================================================

/// Verifica la firma del manifest contra la llave pública del firmante
/// vigente en `signing_keys` al momento de `created_at` (histórico: un
/// respaldo viejo sigue verificándose después de una rotación).
///
/// La pública NUNCA se toma del propio manifest: una clave embebida ahí
/// la puede forjar quienquiera con acceso de escritura al respaldo. El
/// ancla es el histórico local de esta instalación.
pub fn verify_manifest_signature(
    manifest: &Manifest,
    conn: &rusqlite::Connection,
) -> SignatureStatus {
    if manifest.signature.is_empty() {
        return SignatureStatus::Unverifiable(
            "el manifest no tiene firma (creado por una versión anterior de la app)".to_string(),
        );
    }

    let author = manifest.signer_user_id.trim();
    if author.is_empty() {
        return SignatureStatus::Unverifiable("el manifest no identifica a quién lo firmó".to_string());
    }

    let public_key = match public_key_at(conn, author, &manifest.created_at) {
        Ok(pk) => pk,
        Err(_) => {
            return SignatureStatus::Unverifiable(format!(
                "el firmante '{}' no es conocido en esta instalación",
                author
            ));
        }
    };

    let material_hash: [u8; 32] = Sha256::digest(manifest.signing_material()).into();
    match crypto::verify_signature(&material_hash, &manifest.signature, &public_key) {
        Ok(_) => SignatureStatus::Verified,
        Err(e) => SignatureStatus::Forged(format!(
            "la firma del manifest no coincide con la llave de '{}' ({})",
            author, e
        )),
    }
}

// =======================================================================
// RESTAURAR
// =======================================================================

/// Valida y copia los archivos del respaldo sobre `app_dir`.
/// No borra archivos que no estén en el manifest. El caller debe cerrar
/// la conexión a la DB antes y reabrirla (con migraciones) después.
pub fn restore_backup(src: &Path, app_dir: &Path) -> Result<Manifest, String> {
    let manifest = validate_backup(src)?;

    // El directorio de datos es local: acá los permisos son estrictos.
    fs_guard::ensure_private_dir(app_dir)
        .map_err(|e| format!("No se pudo preparar el directorio de datos: {}", e))?;

    for f in &manifest.files {
        // `-shm` no se restaura: SQLite lo recrea al abrir la DB.
        if is_shm_sidecar(&f.name) {
            continue;
        }
        let bytes = fs::read(src.join(&f.name))
            .map_err(|e| format!("No se pudo leer '{}': {}", f.name, e))?;
        fs_guard::write_private(&app_dir.join(&f.name), &bytes)
            .map_err(|e| format!("No se pudo restaurar '{}': {}", f.name, e))?;
    }

    println!(
        "♻️  [Backup] Restauración completada desde {:?} ({} archivos)",
        src,
        manifest.files.len()
    );

    Ok(manifest)
}

// =======================================================================
// TESTS
// =======================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Llave de firma de prueba para el admin `u1` de `make_installation`.
    const TEST_SK: [u8; 32] = [7u8; 32];

    /// Directorio de datos de una "instalación" real: DB con una fila + wraps de prueba.
    fn make_installation() -> (TempDir, rusqlite::Connection) {
        let dir = TempDir::new().unwrap();
        let conn = crate::db::database::init_db(dir.path().to_path_buf()).unwrap();
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES ('u1', 'admin', 'hash', 'administrador', '2026-01-01')",
            [],
        )
        .unwrap();
        // Llave de firma vigente de u1 (lo que firma create_backup en tests)
        conn.execute(
            "INSERT INTO signing_keys (user_id, public_key, valid_from)
             VALUES ('u1', ?1, '2000-01-01T00:00:00+00:00')",
            rusqlite::params![crypto::public_key_hex(&TEST_SK)],
        )
        .unwrap();
        crate::core::api::record_audit_at(
            &conn,
            "u1",
            "backup_created",
            None,
            "fixture",
            "2026-01-01T00:00:00+00:00",
        )
        .unwrap();
        fs::write(dir.path().join(".data_key.master"), b"wrap-master-bytes").unwrap();
        fs::write(dir.path().join(".data_key.u1"), b"wrap-user-bytes").unwrap();
        fs::write(dir.path().join("vault_u1.bin"), b"vault-bytes").unwrap();
        fs::write(dir.path().join("vault_u1.salt"), b"vault-salt").unwrap();
        fs::write(
            dir.path().join(seed::SEED_META_FILENAME),
            br#"{"word_count":6,"format":"fichio-6","created_at":"2026-01-01T00:00:00+00:00"}"#,
        )
        .unwrap();
        // Archivos que NO deben ir al respaldo
        fs::write(dir.path().join("preferencias.tmp"), b"no respaldar").unwrap();
        (dir, conn)
    }

    #[test]
    fn test_create_backup_writes_manifest_and_files() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();

        let (path, manifest) =
            create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        assert!(path.starts_with(dest_parent.path()));
        assert!(path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(BACKUP_PREFIX));
        assert_eq!(manifest.schema_version, MIGRATIONS.len() as u32);
        assert!(!manifest.app_version.is_empty());

        // Manifest firmado por el admin con su llave vigente
        assert_eq!(manifest.signer_user_id, "u1");
        assert_eq!(manifest.signer_public_key, crypto::public_key_hex(&TEST_SK));
        assert!(!manifest.signature.is_empty());
        assert_eq!(
            manifest.audit_head_hash.as_deref(),
            Some(audit_chain::head_hash(&conn).unwrap().as_str())
        );
        assert_eq!(
            verify_manifest_signature(&manifest, &conn),
            SignatureStatus::Verified
        );

        // Todos los archivos candidatos, y solo ellos
        let names: Vec<&str> = manifest.files.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&DB_FILENAME));
        // El blind index ya no tiene sal que respaldar.
        assert!(!names.contains(&".installation_salt"));
        assert!(names.contains(&".data_key.master"));
        assert!(names.contains(&".data_key.u1"));
        assert!(names.contains(&seed::SEED_META_FILENAME));
        assert!(names.contains(&"vault_u1.bin"));
        assert!(names.contains(&"vault_u1.salt"));
        assert!(!names.contains(&"preferencias.tmp"));
        assert!(
            !names.iter().any(|name| name.ends_with("-shm")),
            "el -shm es efímero y no debe respaldarse"
        );

        // Copias idénticas + manifest legible
        assert!(path.join(MANIFEST_FILENAME).exists());
        for f in &manifest.files {
            let copied = fs::read(path.join(&f.name)).unwrap();
            assert_eq!(copied.len() as u64, f.bytes);
            assert_eq!(sha256_hex(&copied), f.sha256);
        }
        assert_eq!(read_manifest(&path).unwrap(), manifest);
    }

    #[test]
    fn test_create_backup_includes_zero_one_and_multiple_module_dbs() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();

        // 0 DBs de módulo
        let (_, m0) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();
        assert!(!m0.files.iter().any(|f| f.name.starts_with("fichio-")));

        // 1 DB de módulo
        fs::write(app.path().join("fichio-solicitudes.db"), b"sqlite-mod-1").unwrap();
        let (p1, m1) =
            create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();
        let sol = m1
            .files
            .iter()
            .find(|f| f.name == "fichio-solicitudes.db")
            .expect("fichio-solicitudes.db en manifest");
        assert_eq!(sol.sha256, sha256_hex(b"sqlite-mod-1"));
        assert_eq!(
            fs::read(p1.join("fichio-solicitudes.db")).unwrap(),
            b"sqlite-mod-1"
        );

        // N DBs de módulo (+ un archivo que empieza con fichio- pero no es .db)
        fs::write(app.path().join("fichio-teleconsulta.db"), b"sqlite-mod-2").unwrap();
        fs::write(app.path().join("fichio-.db"), b"nombre vacio invalido").unwrap();
        fs::write(app.path().join("fichio-notas.txt"), b"no es db").unwrap();
        let (_, mn) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();
        let mod_names: Vec<&str> = mn
            .files
            .iter()
            .map(|f| f.name.as_str())
            .filter(|n| n.starts_with("fichio-"))
            .collect();
        assert_eq!(
            mod_names,
            vec!["fichio-solicitudes.db", "fichio-teleconsulta.db"]
        );
    }

    #[test]
    fn test_validate_detects_tampered_file() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        // Alterar un byte del .db copiado (mismo tamaño → falla solo el hash)
        let db_path = path.join(DB_FILENAME);
        let mut bytes = fs::read(&db_path).unwrap();
        bytes[10] ^= 0xFF;
        fs::write(&db_path, &bytes).unwrap();

        let err = validate_backup(&path).unwrap_err();
        assert!(err.contains("corrupto o alterado"), "error: {}", err);
    }

    #[test]
    fn test_validate_rejects_missing_file() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        fs::remove_file(path.join(".data_key.master")).unwrap();

        let err = validate_backup(&path).unwrap_err();
        assert!(err.contains("Falta el archivo"), "error: {}", err);
    }

    #[test]
    fn test_validate_rejects_newer_schema() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        let mut manifest = read_manifest(&path).unwrap();
        manifest.schema_version = MIGRATIONS.len() as u32 + 5;
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let err = validate_backup(&path).unwrap_err();
        assert!(err.contains("más nueva"), "error: {}", err);
    }

    #[test]
    fn test_validate_rejects_path_traversal() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        let mut manifest = read_manifest(&path).unwrap();
        manifest.files.push(FileEntry {
            name: "../fuera.txt".to_string(),
            sha256: "00".to_string(),
            bytes: 0,
        });
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let err = validate_backup(&path).unwrap_err();
        assert!(err.contains("inválido"), "error: {}", err);
    }

    #[test]
    fn test_validate_rejects_non_backup_file() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        // Archivo con nombre plano pero ajeno a un respaldo (ej. un payload
        // que el manifest querría depositar en app_dir al restaurar).
        let bytes = b"contenido ajeno";
        fs::write(path.join("malicioso.txt"), bytes).unwrap();

        let mut manifest = read_manifest(&path).unwrap();
        manifest.files.push(FileEntry {
            name: "malicioso.txt".to_string(),
            sha256: sha256_hex(bytes),
            bytes: bytes.len() as u64,
        });
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let err = validate_backup(&path).unwrap_err();
        assert!(err.contains("no permitido"), "error: {}", err);
    }

    #[test]
    fn test_restore_roundtrip_recovers_installation() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();
        drop(conn);

        // Nueva instalación vacía (otra carpeta)
        let fresh = TempDir::new().unwrap();
        let manifest = restore_backup(&path, fresh.path()).unwrap();
        assert!(!manifest.files.is_empty());

        // La DB restaurada abre, migra y conserva los datos
        let conn2 = crate::db::database::init_db(fresh.path().to_path_buf()).unwrap();
        let (n, username): (i64, String) = conn2
            .query_row("SELECT COUNT(*), username FROM users", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(username, "admin");

        // Wraps tal cual; la sal de blind index ya no existe ni se respalda.
        assert_eq!(
            fs::read(fresh.path().join(".data_key.master")).unwrap(),
            b"wrap-master-bytes"
        );
        assert!(!fresh.path().join(".installation_salt").exists());
        assert!(fresh.path().join("vault_u1.bin").exists());
        assert!(fresh.path().join(seed::SEED_META_FILENAME).exists());

        // El archivo que no estaba en el respaldo no aparece
        assert!(!fresh.path().join("preferencias.tmp").exists());
    }

    #[test]
    fn test_signature_detects_tampered_manifest_fields() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        // Atacante que altera un campo del manifest sin poder firmar.
        let mut manifest = read_manifest(&path).unwrap();
        manifest.app_version = "99.0.0".to_string();
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        // Los hashes y la cadena de la DB siguen bien…
        let checked = validate_backup(&path).unwrap();
        // …pero la firma del manifest la delata.
        assert!(matches!(
            verify_manifest_signature(&checked, &conn),
            SignatureStatus::Forged(_)
        ));
    }

    #[test]
    fn test_validate_detects_tampered_audit_chain() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        // Atacante con escritura en el respaldo: rompe la cadena de auditoría
        // y recalcula el hash del archivo del manifest.
        let db_path = path.join(DB_FILENAME);
        {
            let backup_conn = Connection::open(&db_path).unwrap();
            backup_conn
                .execute_batch(
                    "DROP TRIGGER audit_log_no_update;
                     UPDATE audit_log SET detail = 'alterado' WHERE id = 1;",
                )
                .unwrap();
        }
        let bytes = fs::read(&db_path).unwrap();
        let mut manifest = read_manifest(&path).unwrap();
        // Al abrir la DB en modo WAL se recrean/borran los sidecars. El
        // respaldo checkpointed no los necesita; se sacan del manifest para
        // que la validación llegue a la cadena (que es lo que se testea).
        for sidecar in ["historia_clinica.db-wal", "historia_clinica.db-shm"] {
            let _ = fs::remove_file(path.join(sidecar));
        }
        manifest
            .files
            .retain(|f| !f.name.ends_with("-wal") && !f.name.ends_with("-shm"));
        let entry = manifest
            .files
            .iter_mut()
            .find(|f| f.name == DB_FILENAME)
            .unwrap();
        entry.sha256 = sha256_hex(&bytes);
        entry.bytes = bytes.len() as u64;
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let err = validate_backup(&path).unwrap_err();
        assert!(
            err.contains(AUDIT_CHAIN_ERROR_PREFIX) || err.contains("cadena de auditoría"),
            "error: {}",
            err
        );
    }

    #[test]
    fn test_validate_detects_audit_head_mismatch() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        let mut manifest = read_manifest(&path).unwrap();
        manifest.audit_head_hash = Some("0".repeat(64));
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let err = validate_backup(&path).unwrap_err();
        assert!(err.contains("head de auditoría"), "error: {}", err);
    }

    #[test]
    fn test_shm_sidecar_names() {
        assert!(is_wal_sidecar("historia_clinica.db-wal"));
        assert!(!is_wal_sidecar("historia_clinica.db-shm"));
        assert!(is_shm_sidecar("historia_clinica.db-shm"));
    }

    #[test]
    fn test_validate_ignores_legacy_shm_entry() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        // Respaldo viejo: listaba el -shm (que puede cambiar con solo abrir
        // la DB). Simulamos que su contenido ya no coincide.
        let shm = path.join("historia_clinica.db-shm");
        fs::write(&shm, b"shm-viejo").unwrap();
        let mut manifest = read_manifest(&path).unwrap();
        manifest.files.push(FileEntry {
            name: "historia_clinica.db-shm".to_string(),
            sha256: "00".to_string(),
            bytes: 9,
        });
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        // La validación ignora el -shm y llega a la cadena (válida).
        assert!(validate_backup(&path).is_ok());
    }

    #[test]
    fn test_validate_accepts_legacy_manifest_without_audit_head() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        let mut manifest = read_manifest(&path).unwrap();
        manifest.audit_head_hash = None;
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        // Sin ancla no se puede verificar la cadena, pero el respaldo sigue
        // siendo válido por hashes (la firma se controla por separado).
        assert!(validate_backup(&path).is_ok());
    }

    #[test]
    fn test_signature_rejects_garbage_signature() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        let mut manifest = read_manifest(&path).unwrap();
        manifest.signature = "zz-no-hex".to_string();
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let manifest = validate_backup(&path).unwrap();
        assert!(matches!(
            verify_manifest_signature(&manifest, &conn),
            SignatureStatus::Forged(_)
        ));
    }

    #[test]
    fn test_signature_unknown_signer_is_unverifiable() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        let mut manifest = read_manifest(&path).unwrap();
        manifest.signer_user_id = "admin-de-otra-instalacion".to_string();
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let manifest = validate_backup(&path).unwrap();
        match verify_manifest_signature(&manifest, &conn) {
            SignatureStatus::Unverifiable(w) => assert!(w.contains("no es conocido"), "{}", w),
            other => panic!("esperaba Unverifiable, got {:?}", other),
        }
    }

    #[test]
    fn test_signature_legacy_manifest_without_signature_is_unverifiable() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        // Manifest legítmo (pre-firma): los campos de firma quedan vacíos
        let mut manifest = read_manifest(&path).unwrap();
        manifest.signer_user_id = String::new();
        manifest.signer_public_key = String::new();
        manifest.signature = String::new();
        fs::write(
            path.join(MANIFEST_FILENAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let manifest = validate_backup(&path).unwrap();
        match verify_manifest_signature(&manifest, &conn) {
            SignatureStatus::Unverifiable(w) => assert!(w.contains("no tiene firma"), "{}", w),
            other => panic!("esperaba Unverifiable, got {:?}", other),
        }
    }

    #[test]
    fn test_signature_verifies_after_key_rotation() {
        let (app, conn) = make_installation();
        let dest_parent = TempDir::new().unwrap();
        // Respaldo creado con la llave vigente de u1
        let (path, _) = create_backup(&conn, app.path(), dest_parent.path(), "u1", &TEST_SK).unwrap();

        // Rotación posterior: la vieja queda cerrada, entra una nueva
        let new_sk = [9u8; 32];
        conn.execute(
            "UPDATE signing_keys SET valid_to = '2099-12-31T23:59:59+00:00'
             WHERE user_id = 'u1' AND valid_to IS NULL",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO signing_keys (user_id, public_key, valid_from)
             VALUES ('u1', ?1, '2099-12-31T23:59:59+00:00')",
            rusqlite::params![crypto::public_key_hex(&new_sk)],
        )
        .unwrap();

        // El respaldo se verifica contra la llave vigente a su created_at
        let manifest = validate_backup(&path).unwrap();
        assert_eq!(
            verify_manifest_signature(&manifest, &conn),
            SignatureStatus::Verified
        );
    }
}

#[cfg(test)]
mod zip_tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    #[test]
    fn zip_backup_dir_y_extract_hacen_roundtrip() {
        let src = TempDir::new().expect("tempdir src");
        let dest = TempDir::new().expect("tempdir dest");
        std::fs::write(src.path().join(MANIFEST_FILENAME), b"{\"fake\":true}").unwrap();
        std::fs::write(src.path().join(DB_FILENAME), b"db-bytes").unwrap();
        std::fs::write(src.path().join("vault_u1.bin"), b"vault-bytes").unwrap();
        std::fs::write(src.path().join("vault_u1.salt"), b"salt-bytes").unwrap();

        let bytes = zip_backup_dir(src.path()).expect("zip");
        extract_backup_zip(&bytes, dest.path()).expect("extract");

        assert_eq!(
            std::fs::read(dest.path().join(MANIFEST_FILENAME)).unwrap(),
            b"{\"fake\":true}"
        );
        assert_eq!(
            std::fs::read(dest.path().join(DB_FILENAME)).unwrap(),
            b"db-bytes"
        );
        assert_eq!(
            std::fs::read(dest.path().join("vault_u1.bin")).unwrap(),
            b"vault-bytes"
        );
        assert_eq!(
            std::fs::read(dest.path().join("vault_u1.salt")).unwrap(),
            b"salt-bytes"
        );
    }

    fn zip_con_entrada(name: &str, content: &[u8]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        w.start_file(name, opts).unwrap();
        w.write_all(content).unwrap();
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn extract_rechaza_traversal_y_archivos_desconocidos() {
        let dest = TempDir::new().expect("dest");
        let traversal = zip_con_entrada("../evil.txt", b"x");
        assert!(extract_backup_zip(&traversal, dest.path()).is_err());

        let unknown = zip_con_entrada("evil.txt", b"x");
        assert!(extract_backup_zip(&unknown, dest.path()).is_err());

        let missing_manifest = zip_con_entrada(DB_FILENAME, b"db");
        assert!(zip_backup_dir(
            &{
                let dir = TempDir::new().unwrap();
                std::fs::write(dir.path().join(DB_FILENAME), b"db").unwrap();
                dir.keep()
            }
        )
        .is_err());
        let _ = missing_manifest;
    }
}
