//! Commands y eventos del módulo de dictado (`module-dictado`).
//!
//! Extensión documentada de la Ruta 1 (`docs/MODULES/module-dictado-v1.md`):
//! el streaming de audio usa commands/eventos Tauri propios en lugar de
//! `module_execute` JSON, pero el gate de módulo/rol sigue siendo el del
//! `PluginHost`. Sin la feature compilada, los commands devuelven
//! `ERR_MODULE_NOT_INSTALLED` (stubs) para que el handler de Tauri no cambie.

use crate::error::CommandError;

#[cfg(all(feature = "module-dictado", not(target_os = "android")))]
mod enabled {
    use super::*;
    use crate::core::dto::{Actor, ActorRole};
    use crate::core::host::PluginHost;
    use crate::error::ERR_MODULE_ROLE_DENIED;
    use crate::modules::dictado::{DictadoState, MODULE_ID};
    use crate::types::{DbState, SessionState};
    use tauri::State;

    use super::super::{require_staff, with_conn};

    /// Inicia una sesión de dictado sobre un campo SOAP (`subjetivo`,
    /// `objetivo`, `evaluacion`, `plan`). El texto parcial/final llega por
    /// eventos `dictado:partial` / `dictado:final`; los errores de modelo o
    /// micrófono por `dictado:error`. Solo staff `profesional` con el módulo
    /// activo.
    #[tauri::command]
    pub fn dictado_start<R: tauri::Runtime>(
        field: String,
        app_handle: tauri::AppHandle<R>,
        session_state: State<'_, SessionState>,
        db_state: State<'_, DbState>,
        host: State<'_, PluginHost>,
        dictado_state: State<'_, DictadoState>,
    ) -> Result<(), CommandError> {
        let session = require_staff(&session_state)?;
        let role = ActorRole::from_role(&session.role)
            .ok_or_else(|| CommandError::new(ERR_MODULE_ROLE_DENIED))?;
        let actor = Actor {
            user_id: session.user_id,
            role,
        };
        with_conn(&db_state, |conn| {
            host.ensure_available(conn, MODULE_ID, &actor)
        })?;
        dictado_state.start(app_handle, &field)
    }

    /// Cierra la captura y emite el texto final (`dictado:final`).
    /// Idempotente: sin sesión activa no hace nada.
    #[tauri::command]
    pub fn dictado_stop(dictado_state: State<'_, DictadoState>) -> Result<(), CommandError> {
        dictado_state.stop();
        Ok(())
    }

    /// Corta el dictado y descarta audio/parciales sin emitir texto.
    /// Idempotente: sin sesión activa no hace nada.
    #[tauri::command]
    pub fn dictado_cancel(dictado_state: State<'_, DictadoState>) -> Result<(), CommandError> {
        dictado_state.cancel();
        Ok(())
    }
}

#[cfg(all(feature = "module-dictado", not(target_os = "android")))]
pub use enabled::*;

#[cfg(not(all(feature = "module-dictado", not(target_os = "android"))))]
mod disabled {
    use super::*;
    use crate::error::ERR_MODULE_NOT_INSTALLED;

    #[tauri::command]
    pub fn dictado_start(field: String) -> Result<(), CommandError> {
        let _ = field;
        Err(CommandError::new(ERR_MODULE_NOT_INSTALLED))
    }

    #[tauri::command]
    pub fn dictado_stop() -> Result<(), CommandError> {
        Ok(())
    }

    #[tauri::command]
    pub fn dictado_cancel() -> Result<(), CommandError> {
        Ok(())
    }
}

#[cfg(not(all(feature = "module-dictado", not(target_os = "android"))))]
pub use disabled::*;

#[cfg(all(test, feature = "module-dictado", not(target_os = "android")))]
mod tests;
