use std::sync::Mutex;
use tauri::Manager;

mod commands;
pub mod core;
mod db;
mod error;
mod export;
mod modules;
mod print_plugin;
mod security;
mod types;

use types::{
    CryptoState, DataKey, DbState, LoginThrottleState, SessionState, SigningState, StepUpState,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(print_plugin::init())
        .manage(DbState(Mutex::new(None)))
        .manage(CryptoState(Mutex::new(None)))
        .manage(SigningState(Mutex::new(None)))
        .manage(DataKey(Mutex::new(None)))
        .manage(SessionState(Mutex::new(None)))
        .manage(StepUpState(Mutex::new(None)))
        .manage(LoginThrottleState(Mutex::new(
            crate::security::throttle::LoginThrottle::new(),
        )))
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_local_data_dir()
                .map_err(|_| "No se pudo determinar la ruta de almacenamiento".to_string())?;

            // NOTA: La data_key YA NO se carga aquí en claro.
            // Se resuelve en unlock_vault() con la master_key del usuario
            // (o con la seed en el bootstrap de nuevos usuarios).

            let conn = db::database::init_db(app_data_dir.clone())
                .map_err(|e| format!("Fallo crítico de DB: {}", e))?;

            let state = app.state::<DbState>();
            *state.0.lock().unwrap() = Some(conn);

            // CARGAR SCHEMA EMPAQUETADO (entity_schema.json, fuente única)
            let schema = db::config_schema::from_embedded()?;

            app.manage(schema);

            #[cfg(all(feature = "module-dictado", not(target_os = "android")))]
            {
                let mut model_dirs: Vec<std::path::PathBuf> = Vec::new();
                if let Ok(dir) = std::env::var("FICHIO_DICTADO_MODEL_DIR") {
                    if !dir.trim().is_empty() {
                        model_dirs.push(std::path::PathBuf::from(dir));
                    }
                }
                if let Ok(resource_dir) = app.path().resource_dir() {
                    // `bundle.resources` preserva la ruta relativa al
                    // tauri.conf.json: $RESOURCE/resources/dictado/...
                    model_dirs.push(resource_dir.join("resources").join("dictado"));
                    model_dirs.push(resource_dir.join("dictado"));
                }
                model_dirs.push(app_data_dir.join("dictado"));
                if cfg!(debug_assertions) {
                    model_dirs.push(
                        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("resources")
                            .join("dictado"),
                    );
                }
                app.manage(modules::dictado::DictadoState::new(model_dirs));
            }

            app.manage(core::host::PluginHost::new(
                app_data_dir,
                modules::compiled_modules(),
            ));

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::register_user,
            commands::login_user,
            commands::count_users,
            commands::admin_create_user,
            commands::list_users,
            commands::set_user_active,
            commands::list_audit_log,
            commands::verify_audit_chain,
            commands::admin_reset_password,
            commands::admin_rotate_seed,
            commands::unlock_vault,
            commands::lock_vault,
            commands::change_password,
            commands::verify_current_password,
            commands::create_entity,
            commands::find_entity_by_blind_index,
            commands::get_entity,
            commands::update_entity,
            commands::grant_patient_access,
            commands::get_entity_access,
            commands::list_entities,
            commands::search_entities,
            commands::is_vault_unlocked,
            commands::get_my_profile,
            commands::update_my_profile,
            commands::setup_seed_master_wrap,
            commands::create_entry,
            commands::dictado_start,
            commands::dictado_stop,
            commands::dictado_cancel,
            commands::get_entry,
            commands::get_entries_by_subject,
            commands::get_entries_by_category,
            commands::search_entries,
            commands::export_history,
            commands::save_text_file,
            commands::generate_seed,
            commands::verify_seed,
            commands::seed_status,
            commands::create_backup,
            commands::create_backup_archive,
            commands::backup_status,
            commands::validate_backup,
            commands::validate_backup_archive,
            commands::restore_backup,
            commands::save_export_copy,
            print_plugin::print_html,
            commands::seed_recovery,
            commands::module_execute,
            commands::is_module_available,
            commands::list_modules,
            commands::module_activate,
            commands::module_deactivate,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
