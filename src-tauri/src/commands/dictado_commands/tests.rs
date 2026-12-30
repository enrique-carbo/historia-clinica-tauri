use super::*;
use crate::core::host::PluginHost;
use crate::db::database::init_db;
use crate::error::{
    ERR_DICTADO_FIELD_INVALID, ERR_DICTADO_MODEL_MISSING, ERR_MODULE_NOT_ACTIVE,
    ERR_MODULE_ROLE_DENIED, ERR_STAFF_REQUIRED,
};
use crate::modules::compiled_modules;
use crate::modules::dictado::DictadoState;
use crate::types::{DbState, SessionState, SessionUser};
use std::sync::Mutex;
use tauri::Manager;

fn setup(role: &str, active: bool) -> (tempfile::TempDir, tauri::App<tauri::test::MockRuntime>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let conn = init_db(dir.path().to_path_buf()).expect("init_db");
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO users (id, username, password_hash, role, created_at)
         VALUES ('user-1', 'user.test', 'hash', ?1, ?2)",
        rusqlite::params![role, now],
    )
    .expect("insert user");

    let app = tauri::test::mock_app();
    app.manage(DbState(Mutex::new(Some(conn))));
    app.manage(SessionState(Mutex::new(Some(SessionUser {
        user_id: "user-1".into(),
        username: "user.test".into(),
        role: role.into(),
    }))));
    app.manage(PluginHost::new(dir.path().to_path_buf(), compiled_modules()));
    // Directorio de modelos vacío: el test cubre la ausencia de modelo sin
    // requerir el binario de ~31 MiB ni un micrófono.
    app.manage(DictadoState::new(vec![dir.path().join("sin-modelos")]));

    if active {
        let host = app.state::<PluginHost>();
        let db = app.state::<DbState>();
        let guard = db.0.lock().expect("db lock");
        let conn = guard.as_ref().expect("conn");
        host.activate(conn, "dictado", "user-1").expect("activate");
    }
    (dir, app)
}

#[test]
fn start_exige_modulo_activo() {
    let (_dir, app) = setup("profesional", false);
    let err = dictado_start(
        "subjetivo".into(),
        app.handle().clone(),
        app.state::<SessionState>(),
        app.state::<DbState>(),
        app.state::<PluginHost>(),
        app.state::<DictadoState>(),
    )
    .expect_err("módulo inactivo");
    assert_eq!(err.code, ERR_MODULE_NOT_ACTIVE);
}

#[test]
fn start_exige_rol_profesional_y_rechaza_paciente() {
    let (_dir, app) = setup("administrador", true);
    let err = dictado_start(
        "subjetivo".into(),
        app.handle().clone(),
        app.state::<SessionState>(),
        app.state::<DbState>(),
        app.state::<PluginHost>(),
        app.state::<DictadoState>(),
    )
    .expect_err("admin no es profesional");
    assert_eq!(err.code, ERR_MODULE_ROLE_DENIED);

    let (_dir, app) = setup("paciente", true);
    let err = dictado_start(
        "subjetivo".into(),
        app.handle().clone(),
        app.state::<SessionState>(),
        app.state::<DbState>(),
        app.state::<PluginHost>(),
        app.state::<DictadoState>(),
    )
    .expect_err("paciente no es staff");
    assert_eq!(err.code, ERR_STAFF_REQUIRED);
}

#[test]
fn start_valida_campo_soap_y_presencia_de_modelo() {
    let (_dir, app) = setup("profesional", true);

    let err = dictado_start(
        "title".into(),
        app.handle().clone(),
        app.state::<SessionState>(),
        app.state::<DbState>(),
        app.state::<PluginHost>(),
        app.state::<DictadoState>(),
    )
    .expect_err("campo fuera de SOAP");
    assert_eq!(err.code, ERR_DICTADO_FIELD_INVALID);

    let err = dictado_start(
        "subjetivo".into(),
        app.handle().clone(),
        app.state::<SessionState>(),
        app.state::<DbState>(),
        app.state::<PluginHost>(),
        app.state::<DictadoState>(),
    )
    .expect_err("sin modelo");
    assert_eq!(err.code, ERR_DICTADO_MODEL_MISSING);
    assert!(!app.state::<DictadoState>().is_active());
}

#[test]
fn stop_y_cancel_son_idempotentes_sin_sesion() {
    let (_dir, app) = setup("profesional", true);
    dictado_stop(app.state::<DictadoState>()).expect("stop");
    dictado_cancel(app.state::<DictadoState>()).expect("cancel");
    assert!(!app.state::<DictadoState>().is_active());
}

#[test]
fn modulo_compilado_aparece_en_list_modules() {
    let (_dir, app) = setup("profesional", true);
    let host = app.state::<PluginHost>();
    let db = app.state::<DbState>();
    let guard = db.0.lock().expect("db lock");
    let conn = guard.as_ref().expect("conn");
    let modules = host.list_modules(conn).expect("list_modules");
    let dictado = modules
        .iter()
        .find(|m| m.id == "dictado")
        .expect("dictado compilado");
    assert_eq!(dictado.state, "active");
    assert_eq!(dictado.allowed_roles, vec![crate::core::dto::ActorRole::Profesional]);
}
