    use super::*;
    use crate::security::{crypto, data_key, vault};
    use tempfile::TempDir;

    const PHRASE: &str = "abaco abrir acero acida actas acuna";
    const OLD_PASSWORD: &str = "ContraseñaVieja123!";
    const NEW_PASSWORD: &str = "ContraseñaNueva456!";

    /// `unwrap_err` exige `Debug` en el Ok; RecoveryOutcome contiene material
    /// de clave que no queremos derivar/imprimir, así que lo extraemos a mano.
    fn expect_err<T>(result: Result<T, CommandError>) -> CommandError {
        match result {
            Ok(_) => panic!("se esperaba un error"),
            Err(e) => e,
        }
    }

    /// Instalación de prueba: admin con vault propio, data_key y master wrap.
    fn setup_installation() -> (TempDir, rusqlite::Connection, Zeroizing<[u8; 32]>, String) {
        let dir = TempDir::new().unwrap();
        let conn = crate::db::database::init_db(dir.path().to_path_buf()).unwrap();

        let admin_id = "admin-1".to_string();
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES (?1, 'admin', ?2, 'administrador', ?3)",
            rusqlite::params![
                &admin_id,
                auth::hash_password(OLD_PASSWORD).unwrap(),
                &now
            ],
        )
        .unwrap();

        // Vault con keypair viejo (como si hubiera hecho login antes)
        let (_, old_priv, _) =
            vault::unlock_user_vault(dir.path().to_path_buf(), &admin_id, OLD_PASSWORD).unwrap();

        // Llave vieja registrada en signing_keys
        conn.execute(
            "INSERT INTO signing_keys (user_id, public_key, valid_from)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![
                &admin_id,
                &crypto::public_key_from_private(&old_priv),
                &now
            ],
        )
        .unwrap();

        // data_key + master wrap con la frase
        let data_key_val = {
            let mut dk = Zeroizing::new([0u8; 32]);
            rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut *dk);
            dk
        };
        data_key::save_master_wrap(dir.path(), &data_key_val, PHRASE).unwrap();
        // Wrap personal como si el admin ya se hubiera logueado alguna vez
        let (old_master, _, _) =
            vault::unlock_user_vault(dir.path().to_path_buf(), &admin_id, OLD_PASSWORD).unwrap();
        data_key::save_user_wrap(dir.path(), &admin_id, &data_key_val, &old_master).unwrap();

        (dir, conn, data_key_val, admin_id)
    }

    /// Usuario de prueba con rol dado, en directorio/tempdir propio (sin
    /// vault ni wraps — recién creado).
    fn setup_role_user(role: &str) -> (TempDir, rusqlite::Connection, String) {
        let dir = TempDir::new().unwrap();
        let conn = crate::db::database::init_db(dir.path().to_path_buf()).unwrap();
        let uid = format!("user-{}", role);
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES (?1, ?2, 'hash_test', ?3, ?4)",
            rusqlite::params![&uid, &uid, role, &now],
        )
        .unwrap();
        (dir, conn, uid)
    }

    // ---- unlock_vault_core: ausencia estructural de DataKey en paciente ----

    #[test]
    fn test_unlock_vault_patient_skips_data_key() {
        let (dir, conn, uid) = setup_role_user("paciente");
        let (_master, _signing, dk_opt) =
            unlock_vault_core(dir.path().to_path_buf(), &uid, "Pass-1234", None, &conn).unwrap();

        // Sin DataKey: la defensa es la arquitectura, no un ACL.
        assert!(dk_opt.is_none(), "el paciente no debe recibir data_key");

        // La identidad de firma sí se registra (es de la cuenta).
        let sk: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM signing_keys WHERE user_id = ?1",
                rusqlite::params![&uid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sk, 1);

        // No es staff: no toca professional_profiles.
        let pp: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM professional_profiles WHERE user_id = ?1",
                rusqlite::params![&uid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(pp, 0);
    }

    #[test]
    fn test_unlock_vault_staff_fresh_install_gets_data_key() {
        let (dir, conn, uid) = setup_role_user("profesional");
        let (_m, _s, dk_opt) =
            unlock_vault_core(dir.path().to_path_buf(), &uid, "Pass-1234", None, &conn).unwrap();
        // Primera instalación sin wraps → se genera data_key nueva (path staff).
        assert!(dk_opt.is_some(), "staff debe recibir data_key");
    }

    #[test]
    fn test_unlock_vault_core_rejects_inactive_user_before_creating_vault() {
        let (dir, conn, uid) = setup_role_user("profesional");
        conn.execute(
            "UPDATE users SET is_active = 0 WHERE id = ?1",
            rusqlite::params![&uid],
        )
        .unwrap();

        let err = expect_err(unlock_vault_core(
            dir.path().to_path_buf(),
            &uid,
            "Pass-1234",
            None,
            &conn,
        ));
        assert_eq!(err.code, ERR_USER_DISABLED, "err: {}", err);

        // No debe haber creado un vault para una cuenta desactivada.
        assert!(!dir.path().join(format!("vault_{}.bin", uid)).exists());
        assert!(!dir.path().join(format!("vault_{}.salt", uid)).exists());
    }

    #[test]
    fn test_unlock_vault_core_rejects_unknown_user() {
        let (dir, conn, _uid) = setup_role_user("profesional");
        let err = expect_err(unlock_vault_core(
            dir.path().to_path_buf(),
            "usuario-inexistente",
            "Pass-1234",
            None,
            &conn,
        ));
        assert_eq!(err.code, crate::error::ERR_INTERNAL, "err: {}", err);
        assert!(!dir
            .path()
            .join("vault_usuario-inexistente.bin")
            .exists());
    }

    #[test]
    fn test_unlock_vault_staff_seed_required_without_seed() {
        let (dir, conn, _dk, admin_id) = setup_installation();
        // Sin wrap personal → cae al bootstrap con master wrap; sin frase → SEED_REQUIRED.
        std::fs::remove_file(dir.path().join(format!(".data_key.{}", admin_id))).unwrap();
        let err = expect_err(unlock_vault_core(
            dir.path().to_path_buf(),
            &admin_id,
            OLD_PASSWORD,
            None,
            &conn,
        ));
        assert_eq!(err.code, data_key::SEED_REQUIRED, "err: {}", err);
    }

    #[test]
    fn test_unlock_vault_staff_with_seed_resolves_data_key() {
        let (dir, conn, original_dk, admin_id) = setup_installation();
        std::fs::remove_file(dir.path().join(format!(".data_key.{}", admin_id))).unwrap();
        let (_m, _s, dk_opt) = unlock_vault_core(
            dir.path().to_path_buf(),
            &admin_id,
            OLD_PASSWORD,
            Some(PHRASE),
            &conn,
        )
        .unwrap();
        assert_eq!(*dk_opt.unwrap(), *original_dk);
    }

    // ---- change_password_core: paciente sin wrap, staff con data_key ----

    #[test]
    fn test_change_password_patient_without_data_key() {
        let (dir, conn, uid) = setup_role_user("paciente");
        // Vault creado como si hubiera hecho su primer login.
        let _ = vault::unlock_user_vault(dir.path().to_path_buf(), &uid, OLD_PASSWORD).unwrap();

        let new_master =
            change_password_core(dir.path().to_path_buf(), &uid, OLD_PASSWORD, NEW_PASSWORD, None, &conn)
                .unwrap();
        assert_eq!(new_master.len(), 32);

        // Hash actualizado: la contraseña nueva verifica.
        let hash: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                rusqlite::params![&uid],
                |r| r.get(0),
            )
            .unwrap();
        assert!(auth::verify_password(NEW_PASSWORD, &hash).unwrap());

        // No existe wrap personal: no hay data_key que re-envolver.
        assert!(!dir.path().join(format!(".data_key.{}", uid)).exists());
    }

    #[test]
    fn test_change_password_staff_requires_data_key_in_ram() {
        let (dir, conn, uid) = setup_role_user("profesional");
        let _ = vault::unlock_user_vault(dir.path().to_path_buf(), &uid, OLD_PASSWORD).unwrap();
        let old_hash: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                rusqlite::params![&uid],
                |r| r.get(0),
            )
            .unwrap();

        // Sin data_key en RAM (bóveda cerrada) → error, sin efectos.
        let err = expect_err(change_password_core(
            dir.path().to_path_buf(),
            &uid,
            OLD_PASSWORD,
            NEW_PASSWORD,
            None,
            &conn,
        ));
        assert_eq!(err.code, ERR_VAULT_LOCKED, "err: {}", err);
        let hash_after: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                rusqlite::params![&uid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_hash, hash_after, "no debe cambiar la contraseña");
    }

    #[test]
    fn test_change_password_staff_rewraps_data_key() {
        let (dir, conn, uid) = setup_role_user("administrador");
        let _ = vault::unlock_user_vault(dir.path().to_path_buf(), &uid, OLD_PASSWORD).unwrap();
        let dk = Zeroizing::new([5u8; 32]);

        change_password_core(
            dir.path().to_path_buf(),
            &uid,
            OLD_PASSWORD,
            NEW_PASSWORD,
            Some(dk),
            &conn,
        )
        .unwrap();

        // Wrap personal re-envuelto con la nueva master y hash actualizado.
        assert!(dir.path().join(format!(".data_key.{}", uid)).exists());
        let hash: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                rusqlite::params![&uid],
                |r| r.get(0),
            )
            .unwrap();
        assert!(auth::verify_password(NEW_PASSWORD, &hash).unwrap());
    }

    #[test]
    fn test_seed_recovery_happy_path() {
        let (dir, conn, original_data_key, admin_id) = setup_installation();
        let old_hash: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                [&admin_id],
                |r| r.get(0),
            )
            .unwrap();
        let old_pub: String = conn
            .query_row(
                "SELECT public_key FROM signing_keys WHERE user_id = ?1 AND valid_to IS NULL",
                [&admin_id],
                |r| r.get(0),
            )
            .unwrap();

        let outcome =
            seed_recovery_core(dir.path(), &conn, PHRASE, NEW_PASSWORD).unwrap();

        // Sesión devuelta
        assert_eq!(outcome.role, "administrador");
        assert_eq!(outcome.username, "admin");

        // La contraseña vieja ya no abre el vault; la nueva sí, con keypair NUEVO
        assert!(
            vault::unlock_user_vault(dir.path().to_path_buf(), &admin_id, OLD_PASSWORD).is_err(),
            "la contraseña vieja debe morir"
        );
        let (_, priv_after, _) =
            vault::unlock_user_vault(dir.path().to_path_buf(), &admin_id, NEW_PASSWORD).unwrap();
        assert_eq!(priv_after, outcome.private_signing_key);

        // password_hash verificable con la contraseña nueva y muerto con la vieja
        let new_hash: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                [&admin_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_ne!(new_hash, old_hash);
        assert!(auth::verify_password(NEW_PASSWORD, &new_hash).unwrap());
        assert!(!auth::verify_password(OLD_PASSWORD, &new_hash).unwrap());

        // La data_key NO cambió: el master wrap desenvuelve exactamente la
        // misma clave que estaba envuelta antes del recovery
        let seed_key = seed::derive_key_from_seed(PHRASE).unwrap();
        let master_wrap_blob = std::fs::read(dir.path().join(".data_key.master")).unwrap();
        let master_wrap_key = data_key::unwrap_key(&master_wrap_blob, &seed_key).unwrap();
        assert_eq!(master_wrap_key, original_data_key);

        // signing_keys: la vieja quedó cerrada y hay una vigente nueva
        let closed: Option<String> = conn
            .query_row(
                "SELECT public_key FROM signing_keys WHERE user_id = ?1 AND valid_to IS NOT NULL",
                [&admin_id],
                |r| r.get(0),
            )
            .ok();
        assert_eq!(closed.as_deref(), Some(old_pub.as_str()));
        let current: String = conn
            .query_row(
                "SELECT public_key FROM signing_keys WHERE user_id = ?1 AND valid_to IS NULL",
                [&admin_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_ne!(current, old_pub);

        // Auditoría registrada
        let (action, detail): (String, String) = conn
            .query_row(
                "SELECT action, detail FROM audit_log ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(action, "seed_recovery");
        assert!(detail.contains("semilla"));
    }

    #[test]
    fn test_seed_recovery_wrong_phrase_fails_without_side_effects() {
        let (dir, conn, _, admin_id) = setup_installation();
        let old_hash: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                [&admin_id],
                |r| r.get(0),
            )
            .unwrap();

        let err = expect_err(seed_recovery_core(
            dir.path(),
            &conn,
            "palabras que no son la frase correcta",
            NEW_PASSWORD,
        ));
        assert_eq!(err.code, ERR_SEED_INVALID, "error: {}", err);

        // Nada cambió: hash y vault intactos
        let hash_now: String = conn
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                [&admin_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hash_now, old_hash);
        assert!(
            vault::unlock_user_vault(dir.path().to_path_buf(), &admin_id, OLD_PASSWORD).is_ok(),
            "el vault original debe seguir intacto"
        );
        let audit_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(audit_count, 0, "no debe auditar un intento fallido");
    }

    #[test]
    fn test_seed_recovery_weak_password_rejected() {
        let (dir, conn, _, _) = setup_installation();
        let err = expect_err(seed_recovery_core(dir.path(), &conn, PHRASE, "corta"));
        assert_eq!(err.code, ERR_PASSWORD_TOO_SHORT, "error: {}", err);
        assert_eq!(err.params.get("min").map(String::as_str), Some("8"));
    }

    #[test]
    fn test_seed_recovery_no_active_admin_rejected() {
        let (dir, conn, _, admin_id) = setup_installation();
        conn.execute(
            "UPDATE users SET is_active = 0 WHERE id = ?1",
            [&admin_id],
        )
        .unwrap();

        let err = expect_err(seed_recovery_core(dir.path(), &conn, PHRASE, NEW_PASSWORD));
        assert_eq!(err.code, ERR_NO_ACTIVE_ADMIN, "error: {}", err);
    }

    #[test]
    fn test_seed_recovery_without_master_wrap_rejected() {
        let (dir, conn, _, _) = setup_installation();
        std::fs::remove_file(dir.path().join(".data_key.master")).unwrap();

        let err = expect_err(seed_recovery_core(dir.path(), &conn, PHRASE, NEW_PASSWORD));
        assert_eq!(err.code, ERR_SEED_NOT_CONFIGURED, "error: {}", err);
    }

    // ---- login_user: throttle, auditoría y limpieza de estado ----

    fn login_app(password: &str) -> (tauri::App<tauri::test::MockRuntime>, TempDir) {
        use std::sync::Mutex;
        use tauri::Manager;

        let dir = TempDir::new().unwrap();
        let conn = crate::db::database::init_db(dir.path().to_path_buf()).unwrap();
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES ('u-login', 'admin.login', ?1, 'administrador', ?2)",
            rusqlite::params![
                auth::hash_password(password).unwrap(),
                chrono::Utc::now().to_rfc3339()
            ],
        )
        .unwrap();

        let app = tauri::test::mock_app();
        app.manage(DbState(Mutex::new(Some(conn))));
        app.manage(SessionState(Mutex::new(None)));
        app.manage(StepUpState(Mutex::new(None)));
        app.manage(CryptoState(Mutex::new(Some(Zeroizing::new([1u8; 32])))));
        app.manage(crate::types::SigningState(Mutex::new(Some(
            Zeroizing::new([2u8; 32]),
        ))));
        app.manage(DataKey(Mutex::new(Some(Zeroizing::new([3u8; 32])))));
        app.manage(LoginThrottleState(Mutex::new(LoginThrottle::new())));
        (app, dir)
    }

    fn login(
        app: &tauri::App<tauri::test::MockRuntime>,
        username: &str,
        password: &str,
    ) -> Result<AuthResponse, CommandError> {
        use tauri::Manager;

        login_user(
            LoginInput {
                username: username.to_string(),
                password_plain: Zeroizing::new(password.to_string()),
            },
            app.state::<DbState>(),
            app.state::<SessionState>(),
            app.state::<StepUpState>(),
            app.state::<CryptoState>(),
            app.state::<crate::types::SigningState>(),
            app.state::<DataKey>(),
            app.state::<LoginThrottleState>(),
        )
    }

    #[test]
    fn test_login_success_sets_session_clears_keys_and_audits() {
        let (app, _dir) = login_app("Password123");

        let response = login(&app, "admin.login", "Password123").expect("login");
        assert_eq!(response.user_id, "u-login");
        assert!(app.state::<SessionState>().0.lock().unwrap().is_some());
        assert!(app.state::<CryptoState>().0.lock().unwrap().is_none());
        assert!(app
            .state::<crate::types::SigningState>()
            .0
            .lock()
            .unwrap()
            .is_none());
        assert!(app.state::<DataKey>().0.lock().unwrap().is_none());

        let db = app.state::<DbState>();
        let guard = db.0.lock().unwrap();
        let (action, actor): (String, Option<String>) = guard
            .as_ref()
            .unwrap()
            .query_row(
                "SELECT action, actor_user_id FROM audit_log ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(action, "login_success");
        assert_eq!(actor.as_deref(), Some("u-login"));
    }

    #[test]
    fn test_login_failure_audits_without_actor() {
        let (app, _dir) = login_app("Password123");

        let err = login(&app, "admin.login", "Password-mal").expect_err("debe fallar");
        assert_eq!(err.code, ERR_WRONG_PASSWORD, "err: {}", err);

        let db = app.state::<DbState>();
        let guard = db.0.lock().unwrap();
        let (action, actor, target): (String, Option<String>, Option<String>) = guard
            .as_ref()
            .unwrap()
            .query_row(
                "SELECT action, actor_user_id, target_user_id
                 FROM audit_log ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(action, "login_failed");
        assert!(actor.is_none(), "un login fallido no tiene actor");
        assert_eq!(target.as_deref(), Some("u-login"));
    }

    #[test]
    fn test_login_blocks_after_five_failures() {
        let (app, _dir) = login_app("Password123");

        for _ in 0..5 {
            let err = login(&app, "admin.login", "Password-mal").expect_err("falla");
            assert_eq!(err.code, ERR_WRONG_PASSWORD);
        }

        // Incluso con la contraseña correcta, el throttle bloquea.
        let err = login(&app, "admin.login", "Password123").expect_err("bloqueado");
        assert_eq!(err.code, ERR_LOGIN_THROTTLED, "err: {}", err);
        assert!(err.params.contains_key("retry_after"));
    }

    #[test]
    fn test_login_unknown_user_audits_without_target() {
        let (app, _dir) = login_app("Password123");

        let err = login(&app, "no.existe", "cualquiera").expect_err("falla");
        assert_eq!(err.code, ERR_USER_NOT_FOUND, "err: {}", err);

        let db = app.state::<DbState>();
        let guard = db.0.lock().unwrap();
        let (action, actor, target): (String, Option<String>, Option<String>) = guard
            .as_ref()
            .unwrap()
            .query_row(
                "SELECT action, actor_user_id, target_user_id
                 FROM audit_log ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(action, "login_failed");
        assert!(actor.is_none());
        assert!(target.is_none());
    }

    // ---- register_user (bootstrap): validación server-side ----

    fn register_app() -> (tauri::App<tauri::test::MockRuntime>, TempDir) {
        use std::sync::Mutex;
        use tauri::Manager;

        let dir = TempDir::new().unwrap();
        let conn = crate::db::database::init_db(dir.path().to_path_buf()).unwrap();
        let app = tauri::test::mock_app();
        app.manage(DbState(Mutex::new(Some(conn))));
        (app, dir)
    }

    fn register(
        app: &tauri::App<tauri::test::MockRuntime>,
        username: &str,
        password: &str,
    ) -> Result<String, CommandError> {
        use tauri::Manager;
        register_user(
            RegisterInput {
                username: username.to_string(),
                password_plain: Zeroizing::new(password.to_string()),
            },
            app.state::<DbState>(),
        )
    }

    #[test]
    fn test_register_user_rejects_short_password() {
        let (app, _dir) = register_app();
        let err = expect_err(register(&app, "admin", "corta"));
        assert_eq!(err.code, ERR_PASSWORD_TOO_SHORT, "err: {}", err);
    }

    #[test]
    fn test_register_user_rejects_empty_username() {
        let (app, _dir) = register_app();
        let err = expect_err(register(&app, "   ", "Password123"));
        assert_eq!(err.code, ERR_USERNAME_EMPTY, "err: {}", err);
    }

    #[test]
    fn test_register_user_bootstrap_and_closes_registration() {
        use tauri::Manager;

        let (app, _dir) = register_app();
        let uid = register(&app, "admin", "Password123").expect("bootstrap");
        assert!(!uid.is_empty());

        {
            let db = app.state::<DbState>();
            let guard = db.0.lock().unwrap();
            let (username, role): (String, String) = guard
                .as_ref()
                .unwrap()
                .query_row("SELECT username, role FROM users", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .unwrap();
            assert_eq!(username, "admin");
            assert_eq!(role, "administrador");
        }

        // Segundo alta libre → cerrada.
        let err = expect_err(register(&app, "otro", "Password123"));
        assert_eq!(err.code, ERR_REGISTRATION_CLOSED, "err: {}", err);
    }

    #[test]
    fn test_setup_seed_master_wrap_refuses_overwrite() {
        let dir = TempDir::new().unwrap();
        let dk = [3u8; 32];
        data_key::save_master_wrap(dir.path(), &dk, "abaco abrir acero acida actas acuna")
            .unwrap();

        let err = expect_err(setup_seed_master_wrap_core(dir.path(), "otra frase", &dk));
        assert_eq!(err.code, ERR_SEED_ALREADY_CONFIGURED, "err: {}", err);
    }

    #[test]
    fn test_setup_seed_master_wrap_requires_generated_phrase() {
        let dir = TempDir::new().unwrap();
        let err = expect_err(setup_seed_master_wrap_core(
            dir.path(),
            "frase que no fue generada",
            &[4u8; 32],
        ));
        assert_eq!(err.code, ERR_SEED_INVALID, "err: {}", err);
        assert!(!data_key::master_wrap_exists(dir.path()));
    }

    #[test]
    fn test_verify_current_password_grants_step_up() {
        use std::sync::Mutex;
        use tauri::Manager;

        let dir = TempDir::new().unwrap();
        let conn = crate::db::database::init_db(dir.path().to_path_buf()).unwrap();
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES ('u-step', 'admin.step', ?1, 'administrador', ?2)",
            rusqlite::params![
                auth::hash_password("Password123").unwrap(),
                chrono::Utc::now().to_rfc3339()
            ],
        )
        .unwrap();

        let app = tauri::test::mock_app();
        app.manage(DbState(Mutex::new(Some(conn))));
        app.manage(SessionState(Mutex::new(Some(SessionUser {
            user_id: "u-step".into(),
            username: "admin.step".into(),
            role: "administrador".into(),
        }))));
        app.manage(StepUpState(Mutex::new(None)));

        let ok = verify_current_password(
            Zeroizing::new("Password123".to_string()),
            app.state::<SessionState>(),
            app.state::<StepUpState>(),
            app.state::<DbState>(),
        )
        .unwrap();
        assert!(ok);
        assert!(crate::commands::require_step_up(&app.state::<StepUpState>()).is_ok());

        // Contraseña incorrecta: no concede (ni extiende) el step-up.
        *app.state::<StepUpState>().0.lock().unwrap() = None;
        let ok = verify_current_password(
            Zeroizing::new("Password-mal".to_string()),
            app.state::<SessionState>(),
            app.state::<StepUpState>(),
            app.state::<DbState>(),
        )
        .unwrap();
        assert!(!ok);
        assert!(crate::commands::require_step_up(&app.state::<StepUpState>()).is_err());
    }

    #[test]
    fn test_lock_vault_clears_all_keys() {
        use std::sync::Mutex;
        use tauri::Manager;

        let app = tauri::test::mock_app();
        app.manage(CryptoState(Mutex::new(Some(Zeroizing::new([9u8; 32])))));
        app.manage(crate::types::SigningState(Mutex::new(Some(
            Zeroizing::new([8u8; 32]),
        ))));
        app.manage(DataKey(Mutex::new(Some(Zeroizing::new([7u8; 32])))));
        app.manage(SessionState(Mutex::new(Some(SessionUser {
            user_id: "u1".into(),
            username: "admin".into(),
            role: "administrador".into(),
        }))));
        app.manage(StepUpState(Mutex::new(Some(
            std::time::Instant::now() + std::time::Duration::from_secs(60),
        ))));

        // Bóveda abierta → las llaves están presentes
        assert!(app.state::<CryptoState>().0.lock().unwrap().is_some());
        assert!(crate::commands::get_data_key(&app.state::<DataKey>()).is_ok());
        assert!(is_vault_unlocked(app.state::<CryptoState>()));

        lock_vault(
            app.state::<CryptoState>(),
            app.state::<crate::types::SigningState>(),
            app.state::<DataKey>(),
            app.state::<SessionState>(),
            app.state::<StepUpState>(),
        )
        .unwrap();

        // Tras lock_vault ninguna llave es extraíble y la sesión está limpia
        assert!(app.state::<CryptoState>().0.lock().unwrap().is_none());
        let err = crate::commands::get_data_key(&app.state::<DataKey>()).unwrap_err();
        assert_eq!(err.code, ERR_VAULT_LOCKED, "err: {}", err);
        assert!(!is_vault_unlocked(app.state::<CryptoState>()));
        assert!(app.state::<SessionState>().0.lock().unwrap().is_none());
        assert!(app.state::<StepUpState>().0.lock().unwrap().is_none());
        assert!(app
            .state::<crate::types::SigningState>()
            .0
            .lock()
            .unwrap()
            .is_none());
    }
