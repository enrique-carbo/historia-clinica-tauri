    use super::*;
    use crate::db::database::init_db;
    use crate::error::{ERR_INTERNAL, ERR_VAULT_LOCKED};
    use crate::types::SessionUser;
    use std::sync::Mutex;
    use std::thread;
    use std::time::Duration;
    use tauri::Manager;
    use zeroize::Zeroizing;

    const DATA_KEY: [u8; 32] = [7u8; 32];

    /// Entorno de prueba: DB temporal real con schema completo, app mock de
    /// Tauri con los 3 states gestionados (DbState, DataKey, SigningState).
    struct TestEnv {
        app: tauri::App<tauri::test::MockRuntime>,
        author_id: String,
        entity_id: i64,
        _dir: tempfile::TempDir,
    }

    fn setup_with(data_key_present: bool, signing_present: bool) -> TestEnv {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = init_db(dir.path().to_path_buf()).expect("init_db");

        let (signing_key, verifying_key) = crypto::generate_keypair();
        let private_bytes = signing_key.to_bytes();
        let public_hex = hex::encode(verifying_key.to_bytes());

        let author_id = "author-test-1".to_string();
        let now = chrono::Utc::now().to_rfc3339();

        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES (?1, ?2, 'hash_test', 'profesional', ?3)",
            params![author_id, "dra.test", now],
        )
        .expect("insert user");

        let name_enc = crypto::encrypt_text("Dra. Test", &DATA_KEY).expect("encrypt name");
        let profession_enc = crypto::encrypt_text("Médica", &DATA_KEY).expect("encrypt profession");
        let licenses_enc = crypto::encrypt_text(
            r#"[{"number":"MP-12345","jurisdiction":"Córdoba"}]"#,
            &DATA_KEY,
        )
        .expect("encrypt licenses");
        conn.execute(
            "INSERT INTO professional_profiles
                (user_id, full_name_ciphertext, full_name_nonce,
                 profession_ciphertext, profession_nonce,
                 licenses_ciphertext, licenses_nonce,
                 specialty_ciphertext, specialty_nonce,
                 public_key, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '', '', ?8, ?9)",
            params![
                author_id,
                name_enc.ciphertext,
                name_enc.nonce,
                profession_enc.ciphertext,
                profession_enc.nonce,
                licenses_enc.ciphertext,
                licenses_enc.nonce,
                public_hex,
                now
            ],
        )
        .expect("insert profile");

        conn.execute(
            "INSERT INTO entities (entity_type, created_by_user_id, enc_data_blob, created_at)
             VALUES ('paciente', ?1, x'00', ?2)",
            params![author_id, now],
        )
        .expect("insert entity");
        let entity_id = conn.last_insert_rowid();

        let app = tauri::test::mock_app();
        app.manage(DbState(Mutex::new(Some(conn))));
        app.manage(SessionState(Mutex::new(Some(SessionUser {
            user_id: author_id.clone(),
            username: "dra.test".to_string(),
            role: "profesional".to_string(),
        }))));
        app.manage(DataKey(Mutex::new(if data_key_present {
            Some(Zeroizing::new(DATA_KEY))
        } else {
            None
        })));
        app.manage(SigningState(Mutex::new(if signing_present {
            Some(Zeroizing::new(private_bytes))
        } else {
            None
        })));

        TestEnv {
            app,
            author_id,
            entity_id,
            _dir: dir,
        }
    }

    fn setup() -> TestEnv {
        setup_with(true, true)
    }

    /// Simula un atacante con escritura en la DB: dropea el trigger
    /// append-only para poder alterar la fila. La firma debe detectarlo.
    fn allow_entry_tampering(conn: &rusqlite::Connection) {
        conn.execute("DROP TRIGGER IF EXISTS entries_no_update", [])
            .unwrap();
    }

    fn set_role(env: &TestEnv, role: &str) {
        let ss = env.app.state::<SessionState>();
        let mut guard = ss.0.lock().unwrap();
        if let Some(session) = guard.as_mut() {
            session.role = role.to_string();
        }
    }

    fn payload_sample() -> EntryPayload {
        let mut p = EntryPayload::new();
        p.insert("subjetivo".to_string(), "Dolor de cabeza".to_string());
        p.insert("objetivo".to_string(), "TA 120/80".to_string());
        p
    }

    fn create_with(
        env: &TestEnv,
        category: &str,
        status: &str,
        subject_id: i64,
        title: &str,
    ) -> Result<String, CommandError> {
        create_entry(
            category.to_string(),
            subject_id,
            env.app.state::<SessionState>(),
            title.to_string(),
            status.to_string(),
            payload_sample(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
            env.app.state::<SigningState>(),
        )
    }

    fn create(env: &TestEnv, subject_id: i64, title: &str) -> Result<String, CommandError> {
        create_with(env, "SOAP_NOTE", "ACTIVE", subject_id, title)
    }

    fn get(env: &TestEnv, id: &str) -> Result<EntryRecord, CommandError> {
        get_entry(
            id.to_string(),
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
    }

    fn list_subject(
        env: &TestEnv,
        subject_id: i64,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<EntryRecord>, CommandError> {
        get_entries_by_subject(
            subject_id,
            limit,
            offset,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
    }

    fn list_category(
        env: &TestEnv,
        subject_id: i64,
        category: &str,
    ) -> Result<Vec<EntryRecord>, CommandError> {
        get_entries_by_category(
            subject_id,
            category.to_string(),
            50,
            0,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
    }

    fn search(
        env: &TestEnv,
        subject_id: i64,
        query: &str,
        category: Option<&str>,
    ) -> Result<Vec<EntryRecord>, CommandError> {
        search_entries(
            subject_id,
            query.to_string(),
            category.map(|c| c.to_string()),
            50,
            0,
            env.app.state::<SessionState>(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
        )
    }

    fn insert_entity(env: &TestEnv) -> i64 {
        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            conn.execute(
                "INSERT INTO entities (entity_type, created_by_user_id, enc_data_blob, created_at)
                 VALUES ('paciente', ?1, x'00', ?2)",
                params![env.author_id, chrono::Utc::now().to_rfc3339()],
            )
            .map_err(|e| e.to_string())?;
            Ok(conn.last_insert_rowid())
        })
        .expect("insert entity")
    }

    // --- create_entry ---

    #[test]
    fn test_create_and_get_entry_roundtrip() {
        let env = setup();
        let id = create(&env, env.entity_id, "Control general").expect("create");

        let entry = get(&env, &id).expect("get");

        assert_eq!(entry.category, "SOAP_NOTE");
        assert_eq!(entry.subject_id, env.entity_id);
        assert_eq!(entry.author_id, env.author_id);
        assert_eq!(entry.title, "Control general");
        assert_eq!(entry.status, "ACTIVE");
        assert_eq!(entry.payload.len(), 2);
        assert_eq!(
            entry.payload.get("subjetivo").unwrap(),
            "Dolor de cabeza"
        );
        assert_eq!(entry.payload.get("objetivo").unwrap(), "TA 120/80");
        assert!(
            entry.is_verified,
            "la firma debió verificar con la pública registrada del autor"
        );
        assert_eq!(entry.author_name, "Dra. Test");
    }

    #[test]
    fn test_create_entry_persists_encrypted_payload() {
        let env = setup();
        let id = create_with(&env, "ALLERGY", "ACTIVE", env.entity_id, "Alergia penicilina")
            .expect("create");

        let raw: Vec<u8> = {
            let db = env.app.state::<DbState>();
            with_conn(&db, |conn| {
                conn.query_row(
                    "SELECT payload FROM entries WHERE id = ?1",
                    params![id],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .map_err(|e| CommandError::internal(e.to_string()))
            })
            .expect("select payload")
        };

        let as_text = String::from_utf8(raw).expect("payload utf8");
        assert!(
            !as_text.contains("Dolor de cabeza"),
            "el payload en DB no debe contener texto plano"
        );

        let map: HashMap<String, String> = serde_json::from_str(&as_text).expect("json");
        assert_eq!(map.len(), 2);
        for value in map.values() {
            let parts: Vec<&str> = value.split(':').collect();
            assert_eq!(parts.len(), 2, "formato debe ser ciphertext:nonce");
            assert!(hex::decode(parts[0]).is_ok(), "ciphertext hex");
            assert!(hex::decode(parts[1]).is_ok(), "nonce hex");
        }
    }

    #[test]
    fn test_create_entry_rejects_invalid_category() {
        let env = setup();
        let err = create_with(&env, "NOTES", "ACTIVE", env.entity_id, "x").unwrap_err();
        assert_eq!(err.code, ERR_INVALID_CATEGORY, "err: {}", err);
    }

    #[test]
    fn test_create_entry_rejects_invalid_status() {
        let env = setup();
        let err = create_with(&env, "SOAP_NOTE", "BORRADOR", env.entity_id, "x").unwrap_err();
        assert_eq!(err.code, ERR_INVALID_STATUS, "err: {}", err);
    }

    #[test]
    fn test_create_entry_requires_data_key() {
        let env = setup_with(false, true);
        let err = create(&env, env.entity_id, "x").unwrap_err();
        assert_eq!(err.code, ERR_VAULT_LOCKED, "err: {}", err);
    }

    #[test]
    fn test_create_entry_requires_signing_key() {
        let env = setup_with(true, false);
        let err = create(&env, env.entity_id, "x").unwrap_err();
        assert_eq!(err.code, ERR_SIGNING_KEY_MISSING, "err: {}", err);
    }

    // --- get_entry ---

    #[test]
    fn test_get_entry_not_found() {
        let env = setup();
        assert!(get(&env, "no-existe").is_err());
    }

    #[test]
    fn test_get_entry_tampered_title_breaks_signature() {
        let env = setup();
        let id = create(&env, env.entity_id, "Original").expect("create");

        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            allow_entry_tampering(conn);
            conn.execute(
                "UPDATE entries SET title = 'Manipulado' WHERE id = ?1",
                params![id],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect("update title");

        let entry = get(&env, &id).expect("get");
        assert_eq!(entry.title, "Manipulado");
        assert!(
            !entry.is_verified,
            "alterar el título debe romper la verificación de firma"
        );
    }

    #[test]
    fn test_get_entry_tampered_payload_breaks_signature() {
        let env = setup();
        let id = create(&env, env.entity_id, "Original").expect("create");

        // Re-cifrar un campo alterado con la MISMA DataKey: un atacante con la
        // DataKey puede producir un payload que descifra sin errores, pero la
        // firma debe romperse igual porque cubre los bytes persistidos.
        let enc = crypto::encrypt_text("Contenido manipulado", &DATA_KEY).expect("encrypt");
        let tampered = serde_json::json!({
            "subjetivo": format!("{}:{}", enc.ciphertext, enc.nonce),
            "objetivo": format!("{}:{}", enc.ciphertext, enc.nonce),
        });
        let blob = serde_json::to_vec(&tampered).expect("to_vec");

        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            allow_entry_tampering(conn);
            conn.execute(
                "UPDATE entries SET payload = ?1 WHERE id = ?2",
                params![blob, id],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect("update payload");

        let entry = get(&env, &id).expect("get");
        assert_eq!(
            entry.payload.get("subjetivo").unwrap(),
            "Contenido manipulado"
        );
        assert!(
            !entry.is_verified,
            "alterar el payload (aunque se descifre correctamente) debe romper la firma"
        );
    }

    #[test]
    fn test_get_entry_tampered_created_at_breaks_signature() {
        let env = setup();
        let id = create(&env, env.entity_id, "Original").expect("create");

        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            allow_entry_tampering(conn);
            conn.execute(
                "UPDATE entries SET created_at = '1999-01-01 00:00:00' WHERE id = ?1",
                params![id],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect("update created_at");

        let entry = get(&env, &id).expect("get");
        assert_eq!(entry.created_at, "1999-01-01 00:00:00");
        assert!(
            !entry.is_verified,
            "alterar created_at debe romper la firma (falla abierta antes de este cambio)"
        );
    }

    #[test]
    fn test_get_entry_tampered_id_breaks_signature() {
        let env = setup();
        let id = create(&env, env.entity_id, "Original").expect("create");

        // Re-identificar la fila: con el material viejo la firma seguía
        // validando y la entry aparecía "verificada" bajo otra identidad
        // (rompía la unión por id del sync).
        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            allow_entry_tampering(conn);
            conn.execute(
                "UPDATE entries SET id = 'id-reidentificado' WHERE id = ?1",
                params![id],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect("update id");

        let entry = get(&env, "id-reidentificado").expect("get");
        assert!(
            !entry.is_verified,
            "re-identificar la fila debe romper la firma"
        );
    }

    #[test]
    fn test_entries_append_only_trigger_blocks_update() {
        let env = setup();
        let id = create(&env, env.entity_id, "Original").expect("create");

        let db = env.app.state::<DbState>();
        let err = with_conn(&db, |conn| {
            conn.execute(
                "UPDATE entries SET title = 'Manipulado' WHERE id = ?1",
                params![id],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect_err("el trigger debe bloquear el update");

        assert!(err.to_string().contains("append-only"), "err: {}", err);
    }

    #[test]
    fn test_entries_sync_flag_update_allowed() {
        let env = setup();
        let id = create(&env, env.entity_id, "Original").expect("create");

        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            conn.execute(
                "UPDATE entries SET is_synced = 1 WHERE id = ?1",
                params![id],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect("is_synced debe poder actualizarse para el sync");
    }

    #[test]
    fn test_signed_hash_no_delimiter_ambiguity() {
        // Bajo el viejo formato `a|b|c` estas dos asignaciones producían la
        // MISMA cadena (title absorbía el pipe de status) → misma firma.
        // El JSON canónico las distingue.
        let h1 = signed_hash(
            "SOAP_NOTE", 1, "Nota|vieja", "ACTIVE", "t", "u", "i", "c", b"p",
        );
        let h2 = signed_hash(
            "SOAP_NOTE", 1, "Nota", "vieja|ACTIVE", "t", "u", "i", "c", b"p",
        );
        assert_ne!(
            h1, h2,
            "la frontera entre campos debe ser inequívoca sin importar pipes en los valores"
        );
    }

    #[test]
    fn test_signed_hash_covers_every_row_field() {
        // Cada campo de la fila debe alterar el hash individualmente: si uno
        // no está en el material, su alteración pasaría inadvertida.
        let base = |cat: &str, sid: i64, t: &str, st: &str, ts: &str, a: &str, id: &str, ca: &str, p: &[u8]| {
            signed_hash(cat, sid, t, st, ts, a, id, ca, p)
        };
        let reference = base("SOAP_NOTE", 1, "T", "ACTIVE", "ts", "au", "id", "ca", b"p");

        assert_ne!(reference, base("MEDICATION", 1, "T", "ACTIVE", "ts", "au", "id", "ca", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 2, "T", "ACTIVE", "ts", "au", "id", "ca", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 1, "X", "ACTIVE", "ts", "au", "id", "ca", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 1, "T", "RESOLVED", "ts", "au", "id", "ca", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 1, "T", "ACTIVE", "ts2", "au", "id", "ca", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 1, "T", "ACTIVE", "ts", "au2", "id", "ca", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 1, "T", "ACTIVE", "ts", "au", "id2", "ca", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 1, "T", "ACTIVE", "ts", "au", "id", "ca2", b"p"));
        assert_ne!(reference, base("SOAP_NOTE", 1, "T", "ACTIVE", "ts", "au", "id", "ca", b"q"));
    }

    #[test]
    fn test_get_entry_with_wrong_data_key_fails() {
        let env = setup();
        let id = create(&env, env.entity_id, "Secreta").expect("create");

        {
            let dk = env.app.state::<DataKey>();
            let mut guard = dk.0.lock().unwrap();
            *guard = Some(Zeroizing::new([0u8; 32]));
        }

        let err = get(&env, &id).unwrap_err();
        assert_eq!(err.code, ERR_INTERNAL, "err: {}", err);
        assert!(
            err.params.get("detail").map(String::as_str).unwrap_or_default().contains("descifrando"),
            "err: {}",
            err
        );
    }

    #[test]
    fn test_entry_without_profile_shows_unknown_author() {
        let env = setup();

        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            conn.execute(
                "INSERT INTO users (id, username, password_hash, role, created_at)
                 VALUES ('author-2', 'sin.perfil', 'hash', 'profesional', ?1)",
                params![chrono::Utc::now().to_rfc3339()],
            )
            .map_err(|e| e.to_string())?;

            // Insert directo (sin create_entry): entries huérfanas de un perfil
            // borrado o de un epoch anterior al gate de perfil completo.
            let mut enc_map = HashMap::new();
            for (k, v) in payload_sample() {
                let enc = crypto::encrypt_text(&v, &DATA_KEY).expect("encrypt");
                enc_map.insert(k, format!("{}:{}", enc.ciphertext, enc.nonce));
            }
            let payload_json = serde_json::to_vec(&enc_map).map_err(|e| e.to_string())?;
            conn.execute(
                "INSERT INTO entries (id, category, subject_id, author_id, title, status, timestamp, payload, signature, created_at)
                 VALUES ('entry-orphan-1', 'SOAP_NOTE', ?1, 'author-2', 'Nota sin perfil', 'ACTIVE', ?2, ?3, 'ff', ?2)",
                params![env.entity_id, chrono::Utc::now().to_rfc3339(), payload_json],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect("insert orphan entry");

        let entry = get(&env, "entry-orphan-1").expect("get");
        assert_eq!(entry.author_name, "Autor desconocido");
        assert!(!entry.is_verified, "sin pública registrada no verifica");
    }

    #[test]
    fn test_create_entry_requires_complete_profile() {
        let env = setup();

        let db = env.app.state::<DbState>();
        with_conn(&db, |conn| {
            conn.execute(
                "INSERT INTO users (id, username, password_hash, role, created_at)
                 VALUES ('author-incomplete', 'dra.nueva', 'hash', 'profesional', ?1)",
                params![chrono::Utc::now().to_rfc3339()],
            )
            .map_err(|e| e.to_string())?;
            // Nombre completo pero SIN profesión ni matrícula
            let name_enc = crypto::encrypt_text("Dra. Nueva", &DATA_KEY).expect("enc");
            conn.execute(
                "INSERT INTO professional_profiles
                    (user_id, full_name_ciphertext, full_name_nonce,
                     specialty_ciphertext, specialty_nonce,
                     public_key, updated_at)
                 VALUES ('author-incomplete', ?1, ?2, '', '', 'pk-x', ?3)",
                params![
                    name_enc.ciphertext,
                    name_enc.nonce,
                    chrono::Utc::now().to_rfc3339()
                ],
            )
            .map_err(|e| CommandError::internal(e.to_string()))
        })
        .expect("setup perfil incompleto");

        // La sesión simula a la usuaria con perfil incompleto
        {
            let ss = env.app.state::<SessionState>();
            let mut guard = ss.0.lock().unwrap();
            *guard = Some(SessionUser {
                user_id: "author-incomplete".to_string(),
                username: "dra.nueva".to_string(),
                role: "profesional".to_string(),
            });
        }

        let err = create_entry(
            "SOAP_NOTE".to_string(),
            env.entity_id,
            env.app.state::<SessionState>(),
            "Nota".to_string(),
            "ACTIVE".to_string(),
            payload_sample(),
            env.app.state::<DbState>(),
            env.app.state::<DataKey>(),
            env.app.state::<SigningState>(),
        )
        .expect_err("debe rechazar perfil incompleto");
        assert_eq!(err.code, ERR_PROFILE_INCOMPLETE, "err: {}", err);
    }

    #[test]
    fn test_create_entry_requires_staff() {
        let env = setup();
        set_role(&env, "paciente");

        let err = create(&env, env.entity_id, "Nota de paciente").expect_err("paciente no escribe");
        assert_eq!(err.code, crate::error::ERR_STAFF_REQUIRED, "err: {}", err);
    }

    #[test]
    fn test_clinical_reads_require_staff() {
        let env = setup();
        let id = create(&env, env.entity_id, "Nota clínica").expect("create");

        // Un paciente con DataKey en RAM (sesión previa) no debe leer nada.
        set_role(&env, "paciente");

        let err = get(&env, &id).expect_err("paciente no lee entries");
        assert_eq!(err.code, crate::error::ERR_STAFF_REQUIRED, "err: {}", err);

        let err = list_subject(&env, env.entity_id, 10, 0).expect_err("paciente no lista");
        assert_eq!(err.code, crate::error::ERR_STAFF_REQUIRED, "err: {}", err);

        let err = list_category(&env, env.entity_id, "SOAP_NOTE").expect_err("paciente no filtra");
        assert_eq!(err.code, crate::error::ERR_STAFF_REQUIRED, "err: {}", err);

        let err = search(&env, env.entity_id, "Nota", None).expect_err("paciente no busca");
        assert_eq!(err.code, crate::error::ERR_STAFF_REQUIRED, "err: {}", err);
    }

    // --- listados y paginación ---

    #[test]
    fn test_get_entries_by_subject_pagination_and_isolation() {
        let env = setup();

        let a = create(&env, env.entity_id, "Primera").expect("a");
        thread::sleep(Duration::from_millis(5));
        let b = create(&env, env.entity_id, "Segunda").expect("b");
        thread::sleep(Duration::from_millis(5));
        let c = create(&env, env.entity_id, "Tercera").expect("c");

        let other_entity = insert_entity(&env);
        let d = create(&env, other_entity, "De otro paciente").expect("d");

        let page1 = list_subject(&env, env.entity_id, 2, 0).expect("page1");
        let titles1: Vec<&str> = page1.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles1, vec!["Tercera", "Segunda"], "orden DESC por timestamp");

        let page2 = list_subject(&env, env.entity_id, 2, 2).expect("page2");
        assert_eq!(page2.len(), 1);
        assert_eq!(page2[0].id, a);

        let all = list_subject(&env, env.entity_id, 10, 0).expect("all");
        assert_eq!(all.len(), 3);
        let ids: Vec<&str> = all.iter().map(|e| e.id.as_str()).collect();
        assert!(ids.contains(&b.as_str()) && ids.contains(&c.as_str()));

        let other = list_subject(&env, other_entity, 10, 0).expect("other");
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].id, d);
    }

    #[test]
    fn test_get_entries_by_category_filters() {
        let env = setup();

        let soap = create(&env, env.entity_id, "Nota clínica").expect("soap");
        thread::sleep(Duration::from_millis(5));
        let allergy =
            create_with(&env, "ALLERGY", "ACTIVE", env.entity_id, "Alergia marisco").expect("alg");
        thread::sleep(Duration::from_millis(5));
        let med =
            create_with(&env, "MEDICATION", "COMPLETED", env.entity_id, "Analgesico").expect("med");

        let allergies = list_category(&env, env.entity_id, "ALLERGY").expect("allergies");
        assert_eq!(allergies.len(), 1);
        assert_eq!(allergies[0].id, allergy);
        assert_eq!(allergies[0].category, "ALLERGY");

        let soap_only = list_category(&env, env.entity_id, "SOAP_NOTE").expect("soap only");
        assert_eq!(soap_only.len(), 1);
        assert_eq!(soap_only[0].id, soap);

        let meds = list_category(&env, env.entity_id, "MEDICATION").expect("meds");
        assert_eq!(meds.len(), 1);
        assert_eq!(meds[0].id, med);
        assert_eq!(meds[0].status, "COMPLETED");
    }

    // --- búsqueda ---

    #[test]
    fn test_search_entries_case_insensitive_and_scoped() {
        let env = setup();

        let e1 = create(&env, env.entity_id, "Control mensual").expect("e1");
        thread::sleep(Duration::from_millis(5));
        let e2 =
            create_with(&env, "ALLERGY", "ACTIVE", env.entity_id, "Alergia a penicilina").expect("e2");

        let other_entity = insert_entity(&env);
        let e3 = create(&env, other_entity, "Control inicial").expect("e3");

        // case-insensitive + parcial
        let hits = search(&env, env.entity_id, "CONTROL", None).expect("control");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, e1);

        let hits = search(&env, env.entity_id, "penic", None).expect("penic");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, e2);

        // con filtro de categoría
        let hits = search(&env, env.entity_id, "control", Some("ALLERGY")).expect("cat miss");
        assert!(hits.is_empty(), "control es SOAP, no ALLERGY");

        let hits = search(&env, env.entity_id, "control", Some("SOAP_NOTE")).expect("cat hit");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, e1);

        // aislamiento por subject
        let hits = search(&env, other_entity, "control", None).expect("other subject");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, e3);

        // sin coincidencias
        let hits = search(&env, env.entity_id, "zzz-no-existe", None).expect("empty");
        assert!(hits.is_empty());
    }

    // --- decrypt_payload (unidad) ---

    #[test]
    fn test_decrypt_payload_roundtrip() {
        let enc = crypto::encrypt_text("valor sensible", &DATA_KEY).expect("encrypt");
        let map = serde_json::json!({ "campo": format!("{}:{}", enc.ciphertext, enc.nonce) });
        let blob = serde_json::to_vec(&map).expect("to_vec");

        let out = decrypt_payload(&blob, &DATA_KEY).expect("decrypt");
        assert_eq!(out.get("campo").unwrap(), "valor sensible");
    }

    #[test]
    fn test_decrypt_payload_rejects_bad_format() {
        let map = serde_json::json!({ "campo": "sin_delimitador" });
        let blob = serde_json::to_vec(&map).expect("to_vec");
        let err = decrypt_payload(&blob, &DATA_KEY).unwrap_err();
        assert!(err.contains("Formato inválido"), "err: {}", err);

        let err = decrypt_payload(b"no-es-json", &DATA_KEY).unwrap_err();
        assert!(err.contains("parseando"), "err: {}", err);
    }

    // --- Histórico de claves de firma (public_key_at) ---

    fn insert_user_with_profile(conn: &rusqlite::Connection, user_id: &str, public_key: &str) {
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES (?1, ?2, 'hash', 'profesional', ?3)",
            params![user_id, user_id, now],
        )
        .expect("insert user");
        conn.execute(
            "INSERT INTO professional_profiles
                (user_id, full_name_ciphertext, full_name_nonce,
                 specialty_ciphertext, specialty_nonce,
                 public_key, updated_at)
             VALUES (?1, '', '', '', '', ?2, ?3)",
            params![user_id, public_key, now],
        )
        .expect("insert profile");
    }

    #[test]
    fn test_public_key_at_returns_key_vigente_en_el_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        let conn = init_db(dir.path().to_path_buf()).unwrap();

        insert_user_with_profile(&conn, "u-hist", "PK_PROFILE_ACTUAL");

        // Historial: clave vieja hasta 2026-01-01, nueva desde entonces.
        conn.execute(
            "INSERT INTO signing_keys (user_id, public_key, valid_from, valid_to)
             VALUES ('u-hist', 'PK_VIEJA', '2025-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
            [],
        )
        .expect("insert key vieja");
        conn.execute(
            "INSERT INTO signing_keys (user_id, public_key, valid_from)
             VALUES ('u-hist', 'PK_NUEVA', '2026-01-01T00:00:00+00:00')",
            [],
        )
        .expect("insert key nueva");

        // Entry firmada en 2025 → la clave de esa época
        assert_eq!(
            public_key_at(&conn, "u-hist", "2025-06-15T10:00:00+00:00").unwrap(),
            "PK_VIEJA"
        );

        // Entry firmada hoy → la clave vigente
        assert_eq!(
            public_key_at(&conn, "u-hist", "2026-10-03T10:00:00+00:00").unwrap(),
            "PK_NUEVA"
        );

        // Exactamente en el instante del cierre → ya cuenta la nueva
        assert_eq!(
            public_key_at(&conn, "u-hist", "2026-01-01T00:00:00+00:00").unwrap(),
            "PK_NUEVA"
        );
    }

    #[test]
    fn test_public_key_at_falls_back_a_profile_sin_historico() {
        let dir = tempfile::tempdir().unwrap();
        let conn = init_db(dir.path().to_path_buf()).unwrap();

        insert_user_with_profile(&conn, "u-nuevo", "PK_PROFILE");

        // Sin filas en signing_keys → se usa professional_profiles
        assert_eq!(
            public_key_at(&conn, "u-nuevo", "2026-10-03T10:00:00+00:00").unwrap(),
            "PK_PROFILE"
        );
    }

    #[test]
    fn test_public_key_at_sin_usuario_devuelve_error() {
        let dir = tempfile::tempdir().unwrap();
        let conn = init_db(dir.path().to_path_buf()).unwrap();

        assert!(public_key_at(&conn, "no-existe", "2026-10-03T10:00:00+00:00").is_err());
    }
