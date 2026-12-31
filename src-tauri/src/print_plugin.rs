//! Impresión nativa de HTML en Android (`PrintManager` + WebView) para las
//! solicitudes de estudios.
//!
//! En desktop el frontend imprime con un iframe (`utils/print.ts`); en
//! Android `window.print()` no abre el diálogo del sistema, así que se
//! delega a `PrintPlugin.kt` del proyecto Android vía un plugin Tauri. El
//! HTML es PHI: se pasa a un WebView efímero y no se escribe a disco; el
//! usuario decide si guarda PDF o imprime.

use crate::error::CommandError;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, Runtime, State};

pub struct PrintState<R: Runtime>(Option<PluginHandle<R>>);

#[cfg(target_os = "android")]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PrintPayload {
    html: String,
    job_name: String,
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("fichio-print")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            {
                let handle =
                    api.register_android_plugin("ar.com.fichio.care", "PrintPlugin")?;
                app.manage(PrintState(Some(handle)));
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = (&app, &api);
                app.manage(PrintState::<R>(None));
            }
            Ok(())
        })
        .build()
}

/// Abre el diálogo nativo de impresión de Android con el HTML recibido
/// (el usuario puede elegir “Guardar como PDF” o una impresora).
#[tauri::command]
pub async fn print_html(
    state: State<'_, PrintState<tauri::Wry>>,
    html: String,
    job_name: String,
) -> Result<(), CommandError> {
    #[cfg(target_os = "android")]
    {
        let handle = state
            .0
            .as_ref()
            .ok_or_else(|| CommandError::internal("Impresión nativa no inicializada"))?;
        let job_name = if job_name.trim().is_empty() {
            "Solicitud de estudio".to_string()
        } else {
            job_name.trim().to_string()
        };
        handle
            .run_mobile_plugin::<serde_json::Value>(
                "printHtml",
                PrintPayload { html, job_name },
            )
            .map_err(|e| CommandError::internal(format!("No se pudo imprimir: {}", e)))?;
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (state, html, job_name);
        Err(CommandError::internal(
            "La impresión nativa solo está disponible en Android",
        ))
    }
}
