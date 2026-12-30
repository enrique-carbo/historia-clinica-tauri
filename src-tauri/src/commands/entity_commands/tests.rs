    use super::*;
    use crate::db::database::init_db;
    use crate::error::{
        ERR_ADMIN_OR_ASSISTANT_REQUIRED, ERR_DUPLICATE_PATIENT, ERR_STAFF_REQUIRED,
        ERR_VAULT_LOCKED,
    };
    use crate::types::SessionUser;
    use std::sync::Mutex;
    use tauri::Manager;
    use tempfile::TempDir;

    struct AccessEnv {
        app: tauri::App<tauri::test::MockRuntime>,
        entity_id: i64,
        _dir: tempfile::TempDir,
    }

    /// DB temporal + sesión con el rol dado + una ficha `patient` válida
    /// (con su creador, porque foreign_keys está ON).
    fn setup(role: &str) -> AccessEnv {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = init_db(dir.path().to_path_buf()).expect("init_db");
        let now = chrono::Utc::now().to_rfc3339();

        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES ('actor-1', 'actor.test', 'hash', ?1, ?2)",
            params![role, &now],
        )
        .expect("insert actor");
        conn.execute(
            "INSERT INTO entities (entity_type, created_by_user_id, enc_data_blob, created_at)
             VALUES ('patient', 'actor-1', x'00', ?1)",
            params![&now],
        )
        .expect("insert entity");
        let entity_id = conn.last_insert_rowid();

        let app = tauri::test::mock_app();
        app.manage(DbState(Mutex::new(Some(conn))));
        app.manage(SessionState(Mutex::new(Some(SessionUser {
            user_id: "actor-1".into(),
            username: "actor".into(),
            role: role.into(),
        }))));

        AccessEnv {
            app,
            entity_id,
            _dir: dir,
        }
    }

    fn grant(env: &AccessEnv, username: &str) -> Result<PatientAccess, CommandError> {
        grant_patient_access(
            env.entity_id,
            username.to_string(),
            Zeroizing::new("secreto123".to_string()),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
        )
    }

    fn q<T>(env: &AccessEnv, f: impl FnOnce(&rusqlite::Connection) -> T) -> T {
        let state = env.app.state::<DbState>();
        let guard = state.0.lock().unwrap();
        f(guard.as_ref().unwrap())
    }

    #[test]
    fn test_grant_patient_access_ok_admin() {
        let env = setup("administrador");
        let access = grant(&env, "paciente.uno").expect("grant");

        assert_eq!(access.entity_id, env.entity_id);
        assert!(access.is_active);

        q(&env, |conn| {
            let (role, entity, active): (String, i64, i64) = conn
                .query_row(
                    "SELECT role, entity_id, is_active FROM users WHERE id = ?1",
                    params![access.user_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(role, "paciente");
            assert_eq!(entity, env.entity_id);
            assert_eq!(active, 1);

            // Auditoría: solo nombres de campos, nunca valores.
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM audit_log
                     WHERE action = 'patient_access_grant' AND target_user_id = ?1",
                    params![access.user_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1);
        });
    }

    #[test]
    fn test_grant_patient_access_ok_asistente() {
        let env = setup("asistente");
        grant(&env, "paciente.dos").expect("asistente puede otorgar acceso");
    }

    #[test]
    fn test_grant_patient_access_requires_admin_or_assistant() {
        for role in ["profesional", "paciente"] {
            let env = setup(role);
            let err = grant(&env, "paciente.tres").expect_err("debe rechazar");
            assert_eq!(
                err.code, ERR_ADMIN_OR_ASSISTANT_REQUIRED,
                "role {}: {}",
                role, err
            );
        }
    }

    #[test]
    fn test_grant_patient_access_duplicate_active_rejected() {
        let env = setup("administrador");
        grant(&env, "paciente.uno").unwrap();
        let err = grant(&env, "paciente.otro").expect_err("segundo grant");
        assert_eq!(err.code, ERR_PATIENT_ACCESS_EXISTS, "err: {}", err);
    }

    #[test]
    fn test_grant_patient_access_wrong_entity_type_rejected() {
        let env = setup("administrador");
        q(&env, |conn| {
            conn.execute(
                "INSERT INTO entities (entity_type, created_by_user_id, enc_data_blob, created_at)
                 VALUES ('staff', 'actor-1', x'00', datetime('now'))",
                [],
            )
            .unwrap();
        });
        let other_id = q(&env, |conn| conn.last_insert_rowid());
        let wrong = grant_patient_access(
            other_id,
            "paciente.cuatro".into(),
            Zeroizing::new("secreto123".to_string()),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
        )
        .expect_err("tipo incorrecto");
        assert_eq!(wrong.code, ERR_NOT_PATIENT_ENTITY, "err: {}", wrong);
    }

    #[test]
    fn test_grant_patient_access_duplicate_username_rejected() {
        let env = setup("administrador");
        grant(&env, "mismo.username").unwrap();
        // Otra ficha, mismo username → UNIQUE de users.
        q(&env, |conn| {
            conn.execute(
                "INSERT INTO entities (entity_type, created_by_user_id, enc_data_blob, created_at)
                 VALUES ('patient', 'actor-1', x'00', datetime('now'))",
                [],
            )
            .unwrap();
        });
        let other_id = q(&env, |conn| conn.last_insert_rowid());
        let err = grant_patient_access(
            other_id,
            "mismo.username".into(),
            Zeroizing::new("secreto123".to_string()),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
        )
        .expect_err("username duplicado");
        assert_eq!(err.code, ERR_USERNAME_TAKEN, "err: {}", err);
    }

    #[test]
    fn test_get_entity_access_requires_admin_or_assistant() {
        // Un paciente no debe poder sondear accesos de otras fichas
        // (el resultado es un username → leak evitable).
        let env = setup("paciente");
        let err = get_entity_access(
            env.entity_id,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
        )
        .expect_err("debe rechazar");
        assert_eq!(err.code, ERR_ADMIN_OR_ASSISTANT_REQUIRED, "err: {}", err);
    }

    #[test]
    fn test_clinical_entity_reads_require_staff() {
        let env = setup("paciente");
        // Aun con DataKey en RAM (sesión previa), el rol paciente no lee.
        env.app
            .manage(DataKey(Mutex::new(Some(Zeroizing::new([7u8; 32])))));

        let err = get_entity(
            env.entity_id,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .expect_err("paciente no lee fichas");
        assert_eq!(err.code, ERR_STAFF_REQUIRED, "err: {}", err);

        let err = list_entities(
            "patient".into(),
            10,
            0,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .expect_err("paciente no lista fichas");
        assert_eq!(err.code, ERR_STAFF_REQUIRED, "err: {}", err);

        let err = find_entity_by_blind_index(
            "patient".into(),
            "12345678".into(),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .expect_err("paciente no busca por DNI");
        assert_eq!(err.code, ERR_STAFF_REQUIRED, "err: {}", err);
    }

    #[test]
    fn test_find_entity_by_blind_index_requires_open_vault() {
        let env = setup("administrador");
        let key = [7u8; 32];

        // Fila con el índice que produce la misma clave que se inyectará.
        let idx = crate::security::crypto::generate_blind_index("12345678", &key);
        q(&env, |conn| {
            conn.execute(
                "UPDATE entities SET blind_index = ?1 WHERE id = ?2",
                params![idx, env.entity_id],
            )
            .unwrap();
        });

        // Bóveda cerrada → sin DataKey no hay clave con que calcular el índice.
        env.app.manage(DataKey(Mutex::new(None)));
        let err = find_entity_by_blind_index(
            "patient".into(),
            "12.345.678".into(),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .expect_err("debe exigir bóveda abierta");
        assert_eq!(err.code, ERR_VAULT_LOCKED, "err: {}", err);

        // Bóveda abierta con la clave correcta → lo encuentra
        // (la normalización "12.345.678" → "12345678" se mantiene).
        *env.app.state::<DataKey>().0.lock().unwrap() = Some(Zeroizing::new(key));
        let found = find_entity_by_blind_index(
            "patient".into(),
            "12.345.678".into(),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .unwrap();
        assert_eq!(found, Some(env.entity_id));

        // Otra clave → índices distintos: ni otro equipo ni el servidor
        // (sin la DataKey) aciertan la búsqueda.
        *env.app.state::<DataKey>().0.lock().unwrap() = Some(Zeroizing::new([9u8; 32]));
        let wrong_key = find_entity_by_blind_index(
            "patient".into(),
            "12.345.678".into(),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .unwrap();
        assert!(wrong_key.is_none());
    }

    #[test]
    fn test_get_entity_access_states() {
        let env = setup("asistente");

        // Sin acceso → None
        let before = get_entity_access(
            env.entity_id,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
        )
        .unwrap();
        assert!(before.is_none());

        // Con acceso → Some, activo
        let access = grant(&env, "paciente.uno").unwrap();
        let after = get_entity_access(
            env.entity_id,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
        )
        .unwrap()
        .expect("debe existir");
        assert_eq!(after.user_id, access.user_id);
        assert!(after.is_active);

        // Desactivado → sigue visible, is_active = false
        q(&env, |conn| {
            conn.execute(
                "UPDATE users SET is_active = 0 WHERE id = ?1",
                params![access.user_id],
            )
            .unwrap();
        });
        let inactive = get_entity_access(
            env.entity_id,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
        )
        .unwrap()
        .expect("sigue visible");
        assert!(!inactive.is_active);
    }

    // --- create/update: metadata de actualización, auditoría y blind index ---

    struct ClinicalEnv {
        app: tauri::App<tauri::test::MockRuntime>,
        _dir: TempDir,
    }

    fn setup_clinical(role: &str) -> ClinicalEnv {
        let dir = TempDir::new().unwrap();
        let conn = init_db(dir.path().to_path_buf()).unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES ('actor-1', 'actor.test', 'hash', ?1, ?2)",
            params![role, &now],
        )
        .unwrap();

        let app = tauri::test::mock_app();
        app.manage(DbState(Mutex::new(Some(conn))));
        app.manage(SessionState(Mutex::new(Some(SessionUser {
            user_id: "actor-1".into(),
            username: "actor.test".into(),
            role: role.into(),
        }))));
        app.manage(DataKey(Mutex::new(Some(Zeroizing::new([7u8; 32])))));
        app.manage(crate::db::config_schema::from_embedded().expect("schema"));

        ClinicalEnv { app, _dir: dir }
    }

    fn qc<T>(env: &ClinicalEnv, f: impl FnOnce(&rusqlite::Connection) -> T) -> T {
        let state = env.app.state::<DbState>();
        let guard = state.0.lock().unwrap();
        f(guard.as_ref().unwrap())
    }

    /// Datos válidos para el perfil activo (Med o Vet): llena todos los
    /// campos del schema para no acoplarse a los nombres de un perfil.
    fn patient_data(env: &ClinicalEnv, dni: &str) -> EntityData {
        let schema = env.app.state::<SchemaConfig>();
        let mut data = HashMap::new();
        for (name, _) in schema.field_labels("patient").expect("patient schema") {
            data.insert(name, "x".to_string());
        }
        let blind_field = schema
            .get_blind_index_field("patient")
            .expect("blind index field");
        data.insert(blind_field, dni.to_string());
        data
    }

    fn create_patient(env: &ClinicalEnv, dni: &str) -> EntityCreated {
        create_entity(
            "patient".to_string(),
            patient_data(env, dni),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
            env.app.state::<SchemaConfig>(),
        )
        .expect("create patient")
    }

    #[test]
    fn test_create_and_update_entity_tracks_metadata_and_blind_index() {
        let env = setup_clinical("profesional");
        let created = create_patient(&env, "12.345.678");
        let schema = env.app.state::<SchemaConfig>();
        let blind_field = schema.get_blind_index_field("patient").unwrap();
        let other_field = schema
            .field_labels("patient")
            .unwrap()
            .into_iter()
            .map(|(name, _)| name)
            .find(|name| name != &blind_field)
            .expect("otro campo");

        let old_idx: String = qc(&env, |conn| {
            conn.query_row(
                "SELECT blind_index FROM entities WHERE id = ?1",
                params![created.id],
                |r| r.get(0),
            )
            .unwrap()
        });

        let mut data = patient_data(&env, "87.654.321");
        data.insert(other_field.clone(), "nuevo".to_string());
        update_entity(
            created.id,
            data,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
            env.app.state::<SchemaConfig>(),
        )
        .expect("update");

        let record = get_entity(
            created.id,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .expect("get");
        assert_eq!(
            record.data.get(&blind_field).map(String::as_str),
            Some("87.654.321")
        );
        assert_eq!(record.updated_by_user_id.as_deref(), Some("actor-1"));
        assert_eq!(record.updated_by_username.as_deref(), Some("actor.test"));
        assert!(!record.updated_at.is_empty());

        let new_idx: String = qc(&env, |conn| {
            conn.query_row(
                "SELECT blind_index FROM entities WHERE id = ?1",
                params![created.id],
                |r| r.get(0),
            )
            .unwrap()
        });
        assert_ne!(old_idx, new_idx);
        assert_eq!(
            new_idx,
            crypto::generate_blind_index("87654321", &[7u8; 32])
        );

        let (action, detail): (String, String) = qc(&env, |conn| {
            conn.query_row(
                "SELECT action, detail FROM audit_log ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        });
        assert_eq!(action, "entity_updated");
        assert!(detail.contains("fields="), "detail: {}", detail);
        assert!(detail.contains(blind_field.as_str()), "detail: {}", detail);
        assert!(
            !detail.contains("87.654.321"),
            "la auditoría no debe guardar valores: {}",
            detail
        );
    }

    #[test]
    fn test_update_entity_rejects_duplicate_dni_and_keeps_previous_data() {
        let env = setup_clinical("profesional");
        let _a = create_patient(&env, "11111111");
        let b = create_patient(&env, "22222222");
        let blind_field = env
            .app
            .state::<SchemaConfig>()
            .get_blind_index_field("patient")
            .unwrap();

        let err = update_entity(
            b.id,
            patient_data(&env, "11111111"),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
            env.app.state::<SchemaConfig>(),
        )
        .expect_err("DNI duplicado");
        assert_eq!(err.code, ERR_DUPLICATE_PATIENT, "err: {}", err);

        let record = get_entity(
            b.id,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
        .unwrap();
        assert_eq!(
            record.data.get(&blind_field).map(String::as_str),
            Some("22222222"),
            "el update fallido no debe pisar la ficha"
        );
    }

    #[test]
    fn test_create_entity_rejects_duplicate_dni() {
        let env = setup_clinical("profesional");
        let _first = create_patient(&env, "33333333");

        let err = create_entity(
            "patient".to_string(),
            patient_data(&env, "33333333"),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
            env.app.state::<SchemaConfig>(),
        )
        .expect_err("DNI duplicado en alta");
        assert_eq!(err.code, ERR_DUPLICATE_PATIENT, "err: {}", err);
    }
