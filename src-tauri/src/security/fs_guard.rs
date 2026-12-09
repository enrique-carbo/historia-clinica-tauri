//! Permisos de archivos sensibles (defensa en profundidad a nivel OS).
//!
//! El contenido clínico ya viaja cifrado, pero la DB, los wraps de la
//! DataKey, los vaults y los exports descifrados no deben quedar legibles
//! para otros usuarios locales. En Unix se aplican `0700` al directorio y
//! `0600` a cada archivo; en Windows `%LOCALAPPDATA%` ya tiene ACL por
//! usuario, así que las funciones son no-op.
//!
//! `harden_existing` corrige instalaciones creadas antes de este módulo
//! (directorios 0755 y archivos 0644) en el arranque.

use std::path::Path;

/// `true` si `user_id` es seguro para interpolarse en un nombre de archivo
/// (`vault_{user_id}.bin`, `.data_key.{user_id}`). Los ids propios son UUID,
/// pero la validación protege ante callers futuros o datos restaurados.
pub fn validate_user_id(user_id: &str) -> Result<(), String> {
    if user_id.is_empty()
        || user_id == "."
        || user_id == ".."
        || user_id.contains('/')
        || user_id.contains('\\')
        || user_id.contains('\0')
    {
        return Err("Identificador de usuario inválido".to_string());
    }
    Ok(())
}

/// Crea el directorio (si falta) y le aplica `0700`.
pub fn ensure_private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|e| format!("No se pudo crear {}: {}", path.display(), e))?;
    restrict_dir(path)
}

/// Igual que `ensure_private_dir`, pero no falla si el filesystem no soporta
/// permisos (ej. un pendrive exFAT elegido como destino de respaldo).
pub fn ensure_private_dir_best_effort(path: &Path) {
    if let Err(e) = ensure_private_dir(path) {
        eprintln!("⚠️ [FS] No se pudieron restringir permisos de {}: {}", path.display(), e);
    }
}

/// Escribe un archivo con `0600`, corrigiendo también archivos previos.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_private_impl(path, bytes, true)
}

/// Igual que `write_private`, pero el fallo de permisos no aborta la
/// escritura (destinos externos elegidos por el usuario).
pub fn write_private_best_effort(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_private_impl(path, bytes, false)
}

/// Restringe recursivamente un directorio ya existente y sus archivos.
/// Best-effort: una instalación en un filesystem raro no debe impedir abrir
/// la app; se loguea y se sigue.
pub fn harden_existing(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        if let Err(e) = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)) {
            eprintln!("⚠️ [FS] No se pudo restringir {}: {}", dir.display(), e);
        }

        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) => {
                eprintln!("⚠️ [FS] No se pudo leer {}: {}", dir.display(), e);
                return;
            }
        };

        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => harden_existing(&path),
                Ok(t) if t.is_file() => {
                    if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
                        eprintln!("⚠️ [FS] No se pudo restringir {}: {}", path.display(), e);
                    }
                }
                _ => {}
            }
        }
    }

    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

fn write_private_impl(path: &Path, bytes: &[u8], strict: bool) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("No se pudo escribir {}: {}", path.display(), e))?;
        file.write_all(bytes)
            .map_err(|e| format!("No se pudo escribir {}: {}", path.display(), e))?;

        // `mode` solo aplica al crear: corrige archivos que ya existían 0644.
        if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
            if strict {
                return Err(format!(
                    "No se pudieron restringir los permisos de {}: {}",
                    path.display(),
                    e
                ));
            }
            eprintln!("⚠️ [FS] No se pudo restringir {}: {}", path.display(), e);
        }
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let _ = strict;
        std::fs::write(path, bytes)
            .map_err(|e| format!("No se pudo escribir {}: {}", path.display(), e))
    }
}

fn restrict_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("No se pudieron restringir los permisos de {}: {}", path.display(), e))
    }

    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn validate_user_id_accepts_uuid_and_rejects_paths() {
        assert!(validate_user_id("550e8400-e29b-41d4-a716-446655440000").is_ok());
        for bad in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
            assert!(validate_user_id(bad).is_err(), "debe rechazar {:?}", bad);
        }
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn mode(path: &Path) -> u32 {
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777
        }

        #[test]
        fn ensure_private_dir_sets_0700() {
            let dir = TempDir::new().unwrap();
            let nested = dir.path().join("data");
            ensure_private_dir(&nested).unwrap();
            assert_eq!(mode(&nested), 0o700);
        }

        #[test]
        fn write_private_creates_0600() {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("vault.bin");
            write_private(&path, b"secreto").unwrap();
            assert_eq!(mode(&path), 0o600);
        }

        #[test]
        fn write_private_fixes_existing_0644() {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("vault.bin");
            std::fs::write(&path, b"viejo").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            write_private(&path, b"nuevo").unwrap();
            assert_eq!(mode(&path), 0o600);
            assert_eq!(std::fs::read(&path).unwrap(), b"nuevo");
        }

        #[test]
        fn harden_existing_fixes_dir_files_and_subdirs() {
            let dir = TempDir::new().unwrap();
            let sub = dir.path().join("exports");
            std::fs::create_dir_all(&sub).unwrap();
            let file = dir.path().join("historia_clinica.db");
            let exported = sub.join("historia.md");
            std::fs::write(&file, b"db").unwrap();
            std::fs::write(&exported, b"phi").unwrap();
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::fs::set_permissions(&exported, std::fs::Permissions::from_mode(0o644)).unwrap();

            harden_existing(dir.path());

            assert_eq!(mode(dir.path()), 0o700);
            assert_eq!(mode(&sub), 0o700);
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(&exported), 0o600);
        }
    }
}
