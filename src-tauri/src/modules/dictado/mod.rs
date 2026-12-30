//! Módulo de dictado por voz en notas SOAP
//! (`docs/MODULES/module-dictado-v1.md`, Fase 1).
//!
//! Ruta 1: se compila con la feature `module-dictado` (default on; el binario
//! Free con `--no-default-features` no lo incluye). Es un módulo especial:
//! no tiene DB propia (`migrate` no-op) ni pasa por `module_execute` JSON —
//! expone sus propios commands/eventos Tauri (borde documentado como
//! extensión de Ruta 1) porque el streaming de audio no encaja en JSON.
//! El gate de activación/rol sí reutiliza `PluginHost::ensure_available`.

mod capture;
mod engine;

use crate::core::dto::ActorRole;
use crate::core::module::{
    Module, ModuleContext, ModuleDb, ModuleDescriptor, ModuleError, ModuleRequest,
    ModuleResponse, ModuleScope,
};
use async_trait::async_trait;
use rusqlite::Connection;

pub use engine::DictadoState;

pub const MODULE_ID: &str = "dictado";
/// Español fijo en v1: sin selector ni detección de idioma (`tinylid`).
pub const LANGUAGE: &str = "es";
/// Modelo multilingüe de tinyasr que incluye español (~30.7 MiB gz).
pub const MODEL_FILE: &str = "en-es-it-pt.tzf";
pub const VAD_FILE: &str = "silero_vad.onnx";

/// Descriptor del módulo para el host/panel de administración. El dictado se
/// gatea a `profesional` (igual que `solicitudes`) y se activa por instalación.
pub struct DictadoModule;

#[async_trait]
impl Module for DictadoModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor {
            id: MODULE_ID.to_string(),
            name: "Dictado por voz (SOAP)".to_string(),
            version: "0.1.0".to_string(),
            scope: ModuleScope::Installation,
            allowed_roles: vec![ActorRole::Profesional],
        }
    }

    fn migrate(&self, _conn: &Connection) -> Result<(), ModuleError> {
        // Sin tablas: el dictado no persiste audio ni transcripciones.
        Ok(())
    }

    async fn handle(
        &self,
        _req: ModuleRequest,
        _db: &ModuleDb,
        _ctx: &dyn ModuleContext,
    ) -> Result<ModuleResponse, ModuleError> {
        // El dictado usa sus propios commands/eventos (streaming), no acciones
        // JSON de `module_execute`.
        Err(ModuleError::Unsupported)
    }
}

#[cfg(test)]
mod tests;
