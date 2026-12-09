use crate::error::{CommandError, ERR_STORAGE_PATH};
use crate::security::{data_key, seed};
use crate::types::SessionState;
use tauri::{Manager, State};
use zeroize::Zeroizing;

// Solo comandos sin path de persistencia: la frase se compara contra la
// semilla en memoria. `hash_seed` y `derive_key_from_seed` (command) se
// eliminaron (2026-10-17) — exponer el hash o la clave derivada al frontend
// creaba un bypass dormido del KDF Argon2id (ataque barato por SHA-256 si
// alguien lo persistiera); el proof-of-possession contra el master wrap ya
// lo hace `seed_recovery`.

/// Genera una nueva mnemonic de 6 palabras.
/// Solo el administrador puede iniciar el setup/rotación de la seed.
#[tauri::command]
pub fn generate_seed(session_state: State<'_, SessionState>) -> Result<String, CommandError> {
    super::require_admin(&session_state)?;
    let phrase = seed::generate_mnemonic()?;
    println!("🌱 [Seed] Nueva mnemonic generada");
    Ok(phrase)
}

/// Verifica si una frase semilla coincide con la generada.
#[tauri::command]
pub fn verify_seed(
    phrase: Zeroizing<String>,
    session_state: State<'_, SessionState>,
) -> Result<bool, CommandError> {
    super::require_admin(&session_state)?;
    let is_valid = seed::verify_seed_phrase(&phrase)?;
    if is_valid {
        println!("🌱 [Seed] Frase verificada correctamente");
    } else {
        println!("⚠️ [Seed] Frase incorrecta");
    }
    Ok(is_valid)
}

/// Estado de la frase semilla de la instalación, leído del backend (no de
/// `localStorage`): la UI no debe adivinar si hay un master wrap ni de qué
/// formato. `word_count`/`format` son `None` si el master wrap es de una
/// versión anterior a `seed_meta.json`.
#[derive(serde::Serialize, Debug)]
pub struct SeedStatus {
    pub configured: bool,
    pub word_count: Option<u32>,
    pub format: Option<String>,
    pub created_at: Option<String>,
}

pub fn seed_status_core(app_dir: &std::path::Path) -> SeedStatus {
    let configured = data_key::master_wrap_exists(app_dir);
    if !configured {
        return SeedStatus {
            configured: false,
            word_count: None,
            format: None,
            created_at: None,
        };
    }

    let meta = seed::load_seed_meta(app_dir);
    SeedStatus {
        configured,
        word_count: meta.as_ref().map(|m| m.word_count),
        format: meta.as_ref().map(|m| m.format.clone()),
        created_at: meta.map(|m| m.created_at),
    }
}

#[tauri::command]
pub fn seed_status(
    app_handle: tauri::AppHandle,
    session_state: State<'_, SessionState>,
) -> Result<SeedStatus, CommandError> {
    super::require_session(&session_state)?;
    let app_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|_| CommandError::new(ERR_STORAGE_PATH))?;
    Ok(seed_status_core(&app_dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::SessionUser;
    use std::sync::Mutex;
    use tauri::Manager;
    use tempfile::TempDir;

    #[test]
    fn test_seed_commands_require_admin() {
        let app = tauri::test::mock_app();
        app.manage(SessionState(Mutex::new(Some(SessionUser {
            user_id: "u1".to_string(),
            username: "profesional".to_string(),
            role: "profesional".to_string(),
        }))));

        let err = generate_seed(app.state::<SessionState>()).expect_err("no admin");
        assert_eq!(err.code, crate::error::ERR_ADMIN_REQUIRED, "err: {}", err);

        let err = verify_seed(
            Zeroizing::new("frase".to_string()),
            app.state::<SessionState>(),
        )
        .expect_err("no admin");
        assert_eq!(err.code, crate::error::ERR_ADMIN_REQUIRED, "err: {}", err);
    }

    #[test]
    fn test_seed_status_not_configured() {
        let dir = TempDir::new().unwrap();
        let status = seed_status_core(dir.path());
        assert!(!status.configured);
        assert!(status.word_count.is_none());
        assert!(status.format.is_none());
        assert!(status.created_at.is_none());
    }

    #[test]
    fn test_seed_status_reads_meta() {
        let dir = TempDir::new().unwrap();
        let data_key = [7u8; 32];
        data_key::save_master_wrap(
            dir.path(),
            &data_key,
            "abaco abrir acero acida actas acuna",
        )
        .unwrap();

        let status = seed_status_core(dir.path());
        assert!(status.configured);
        assert_eq!(status.word_count, Some(6));
        assert_eq!(status.format.as_deref(), Some("fichio-6"));
        assert!(status.created_at.is_some());
    }

    #[test]
    fn test_seed_status_without_meta_is_configured_but_unknown() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(".data_key.master"), b"wrap").unwrap();

        let status = seed_status_core(dir.path());
        assert!(status.configured);
        assert!(status.word_count.is_none());
        assert!(status.format.is_none());
    }
}
