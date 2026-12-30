//! Módulos compilados en el binario (Ruta 1, `docs/module-contract.md`).
//!
//! En Ruta 1 el módulo vive como módulo interno del crate `fichio-care`
//! (paywall build-time por feature de Cargo). Cuando `core` se extraiga a un
//! crate propio, se mueve a `modules/solicitudes` sin cambiar el trait
//! `Module` (§14).

#[cfg(feature = "module-solicitudes")]
pub mod solicitudes;

#[cfg(feature = "module-dictado")]
pub mod dictado;

use crate::core::module::Module;

/// Registro de composición de los módulos compilados.
pub fn compiled_modules() -> Vec<Box<dyn Module>> {
    #[cfg(all(feature = "module-solicitudes", feature = "module-dictado"))]
    let modules: Vec<Box<dyn Module>> = vec![
        Box::new(solicitudes::SolicitudesModule),
        Box::new(dictado::DictadoModule),
    ];
    #[cfg(all(feature = "module-solicitudes", not(feature = "module-dictado")))]
    let modules: Vec<Box<dyn Module>> = vec![Box::new(solicitudes::SolicitudesModule)];
    #[cfg(all(not(feature = "module-solicitudes"), feature = "module-dictado"))]
    let modules: Vec<Box<dyn Module>> = vec![Box::new(dictado::DictadoModule)];
    #[cfg(all(not(feature = "module-solicitudes"), not(feature = "module-dictado")))]
    let modules: Vec<Box<dyn Module>> = Vec::new();
    modules
}
