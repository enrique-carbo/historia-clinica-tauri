use crate::core::api::decrypt_entity_blob;
use crate::db::config_schema::SchemaConfig;
use crate::error::{
    CommandError, ERR_BLIND_INDEX_FIELD_MISSING, ERR_DUPLICATE_PATIENT,
    ERR_ENTITY_NOT_FOUND, ERR_NOT_PATIENT_ENTITY, ERR_PATIENT_ACCESS_EXISTS,
    ERR_PASSWORD_TOO_SHORT, ERR_USERNAME_EMPTY, ERR_USERNAME_TAKEN,
};
use crate::security::crypto;
use crate::types::{DataKey, DbState, SessionState}; // ← Cambiar CryptoState por DataKey
use rusqlite::params;
use rusqlite::OptionalExtension;
use serde::Serialize;
use std::collections::HashMap;
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{
    get_data_key, record_audit, require_admin_or_assistant, require_staff, with_conn,
}; // ← Usar get_data_key

pub type EntityData = HashMap<String, String>;

#[derive(Serialize, Debug)]
pub struct EntityCreated {
    pub id: i64,
    pub external_id: String,
    pub entity_type: String,
    pub blind_index_hex: String,
}

#[derive(Serialize, Debug)]
pub struct EntityRecord {
    pub id: i64,
    pub external_id: Option<String>,
    pub entity_type: String,
    pub data: EntityData,
    pub created_at: String,
    pub updated_at: String,
    pub updated_by_user_id: Option<String>,
    pub updated_by_username: Option<String>,
}

/// Misma normalización que usa el alta: alfanumérico en mayúsculas.
fn normalize_identity_doc(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

/// Índice ciego del documento si el campo de identidad viene en el payload.
/// `None` = el update no trae ese campo; se conserva el índice anterior.
fn blind_index_for(
    schema: &SchemaConfig,
    entity_type: &str,
    data: &EntityData,
    data_key: &[u8; 32],
) -> Result<Option<String>, CommandError> {
    let field = schema.get_blind_index_field(entity_type)?;
    Ok(data
        .get(&field)
        .map(|value| crypto::generate_blind_index(&normalize_identity_doc(value), data_key)))
}

/// UNIQUE de `entities.blind_index` → error de producto, no interno.
fn map_entity_write_error(err: rusqlite::Error) -> CommandError {
    let text = err.to_string();
    if text.contains("UNIQUE constraint failed: entities.blind_index") {
        CommandError::new(ERR_DUPLICATE_PATIENT)
    } else {
        CommandError::internal(text)
    }
}

#[tauri::command]
pub fn create_entity(
    entity_type: String,
    data: EntityData,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>, // ← Cambiar CryptoState por DataKey
    schema: State<'_, SchemaConfig>,
) -> Result<EntityCreated, CommandError> {
    let data_key = get_data_key(&data_key_state)?; // ← Usar data_key
    // Identidad desde la sesión y solo staff: el user_id nunca se confía en
    // el frontend y un paciente no escribe fichas.
    let created_by = require_staff(&session_state)?.user_id;
    schema.validate_entity_data(&entity_type, &data)?;

    let blind_index_field = schema.get_blind_index_field(&entity_type)?;
    let blind_index = data
        .get(&blind_index_field)
        .map(|value| {
            crypto::generate_blind_index(&normalize_identity_doc(value), &data_key)
        })
        .ok_or_else(|| {
            CommandError::new(ERR_BLIND_INDEX_FIELD_MISSING)
                .with_param("field", &blind_index_field)
        })?;
    let blind_index_hex = blind_index.clone();

    // Cifrar campos con DataKey (compartida)
    let mut encrypted_fields: HashMap<String, String> = HashMap::new();
    for (field_name, field_value) in &data {
        let enc = crypto::encrypt_text(field_value, &data_key)?; // ← Usar data_key
        let combined = format!("{}:{}", enc.ciphertext, enc.nonce);
        encrypted_fields.insert(field_name.clone(), combined);
    }

    let enc_data_json =
        serde_json::to_vec(&encrypted_fields).map_err(|e| format!("Error serializando: {}", e))?;

    let external_id = Uuid::new_v4().to_string();

    let entity_id = with_conn(&db_state, |conn| {
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| CommandError::internal(format!("No se pudo iniciar transacción: {}", e)))?;

        tx.execute(
            "INSERT INTO entities
                (external_id, entity_type, created_by_user_id, blind_index,
                 enc_data_blob, created_at, updated_at, updated_by_user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'),
                     strftime('%Y-%m-%dT%H:%M:%SZ','now'), ?3)",
            params![
                &external_id,
                &entity_type,
                &created_by,
                &blind_index,
                &enc_data_json
            ],
        )
        .map_err(map_entity_write_error)?;

        let id = tx.last_insert_rowid();
        record_audit(
            &tx,
            &created_by,
            "entity_created",
            None,
            &format!("entity_id={} entity_type={}", id, entity_type),
        )?;
        tx.commit()
            .map_err(|e| CommandError::internal(format!("No se pudo confirmar el alta: {}", e)))?;
        Ok(id)
    })?;

    Ok(EntityCreated {
        id: entity_id,
        external_id,
        entity_type,
        blind_index_hex,
    })
}

#[tauri::command]
pub fn get_entity(
    id: i64,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>, // ← Cambiar
) -> Result<EntityRecord, CommandError> {
    require_staff(&session_state)?;
    let data_key = get_data_key(&data_key_state)?; // ← Usar data_key

    let record = with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT e.external_id, e.entity_type, e.enc_data_blob, e.created_at,
                        e.updated_at, e.updated_by_user_id, u.username
                 FROM entities e
                 LEFT JOIN users u ON u.id = e.updated_by_user_id
                 WHERE e.id = ?1",
            )
            .map_err(|e| e.to_string())?;

        let row = stmt
            .query_row(params![id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        Ok(row)
    })?;

    let (
        external_id,
        entity_type,
        enc_data_blob,
        created_at,
        updated_at,
        updated_by_user_id,
        updated_by_username,
    ) = record;
    let data = decrypt_entity_blob(&enc_data_blob, &data_key)?;

    Ok(EntityRecord {
        id,
        external_id,
        entity_type,
        data,
        created_at,
        updated_at,
        updated_by_user_id,
        updated_by_username,
    })
}

#[tauri::command]
pub fn find_entity_by_blind_index(
    entity_type: String,
    dni: String,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>,
) -> Result<Option<i64>, CommandError> {
    require_staff(&session_state)?;
    // El índice es HMAC con clave derivada de la DataKey: sin bóveda
    // abierta no hay clave con que calcularlo (mismo requisito que
    // `search_entities` y `create_entity`).
    let data_key = get_data_key(&data_key_state)?;
    // Normalización en Rust: quita todo lo que no sea alfanumérico y pone en mayúsculas
    // Esto compatibiliza con formatos internacionales: "12.345.678", "12345678", "12345678A"
    let dni_normalized = normalize_identity_doc(&dni);
    let blind_index = crypto::generate_blind_index(&dni_normalized, &data_key);

    let found_id = with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare("SELECT id FROM entities WHERE entity_type = ?1 AND blind_index = ?2 LIMIT 1")
            .map_err(|e| e.to_string())?;
        let result = stmt
            .query_row(params![entity_type, blind_index], |row| {
                row.get::<_, i64>(0)
            })
            .ok();
        Ok(result)
    })?;

    Ok(found_id)
}

#[tauri::command]
pub fn list_entities(
    entity_type: String,
    limit: i64,
    offset: i64,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>, // ← Cambiar
) -> Result<Vec<EntityRecord>, CommandError> {
    require_staff(&session_state)?;
    let data_key = get_data_key(&data_key_state)?; // ← Usar data_key

    let rows = with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT e.id, e.external_id, e.entity_type, e.enc_data_blob,
                        e.created_at, e.updated_at, e.updated_by_user_id, u.username
                 FROM entities e
                 LEFT JOIN users u ON u.id = e.updated_by_user_id
                 WHERE e.entity_type = ?1
                 ORDER BY e.created_at DESC
                 LIMIT ?2 OFFSET ?3",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![entity_type, limit, offset], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Vec<u8>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row.map_err(|e| e.to_string())?);
        }
        Ok(results)
    })?;

    let mut entities = Vec::new();
    for (
        id,
        external_id,
        entity_type,
        enc_data_blob,
        created_at,
        updated_at,
        updated_by_user_id,
        updated_by_username,
    ) in rows
    {
        let data = decrypt_entity_blob(&enc_data_blob, &data_key)?; // ← Usar data_key

        entities.push(EntityRecord {
            id,
            external_id,
            entity_type,
            data,
            created_at,
            updated_at,
            updated_by_user_id,
            updated_by_username,
        });
    }

    Ok(entities)
}

#[tauri::command]
pub fn search_entities(
    entity_type: String,
    query: String,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>, // ← Cambiar
) -> Result<Vec<EntityRecord>, CommandError> {
    require_staff(&session_state)?;
    let data_key = get_data_key(&data_key_state)?; // ← Usar data_key

    let rows = with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT e.id, e.external_id, e.entity_type, e.enc_data_blob,
                        e.created_at, e.updated_at, e.updated_by_user_id, u.username
                 FROM entities e
                 LEFT JOIN users u ON u.id = e.updated_by_user_id
                 WHERE e.entity_type = ?1
                 ORDER BY e.created_at DESC
                 LIMIT 200",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![entity_type], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Vec<u8>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row.map_err(|e| e.to_string())?);
        }
        Ok(results)
    })?;

    let mut matches = Vec::new();
    for (
        id,
        external_id,
        entity_type,
        enc_data_blob,
        created_at,
        updated_at,
        updated_by_user_id,
        updated_by_username,
    ) in rows
    {
        let data = decrypt_entity_blob(&enc_data_blob, &data_key)?; // ← Usar data_key

        let mut found = false;
        for value in data.values() {
            if value.to_lowercase().contains(&query.to_lowercase()) {
                found = true;
                break;
            }
        }

        if found {
            matches.push(EntityRecord {
                id,
                external_id,
                entity_type,
                data,
                created_at,
                updated_at,
                updated_by_user_id,
                updated_by_username,
            });
        }
    }

    Ok(matches)
}

#[tauri::command]
pub fn update_entity(
    id: i64,
    data: EntityData,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>,
    schema: State<'_, SchemaConfig>,
) -> Result<(), CommandError> {
    let data_key = get_data_key(&data_key_state)?;
    // Identidad de la sesión para `updated_by_user_id`; created_by conserva
    // al creador original.
    let actor = require_staff(&session_state)?;

    // 1. Validar que la entidad existe y leer el blob anterior (para auditar
    //    qué campos cambiaron, no sus valores).
    let (entity_type, old_blob) = with_conn(&db_state, |conn| {
        conn.query_row(
            "SELECT entity_type, enc_data_blob FROM entities WHERE id = ?1",
            params![id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?)),
        )
        .map_err(|e| {
            if e.to_string().contains("QueryReturnedNoRows") {
                CommandError::new(ERR_ENTITY_NOT_FOUND)
            } else {
                CommandError::internal(format!("Error leyendo la entidad: {}", e))
            }
        })
    })?;

    // 2. Validar los datos contra el schema
    schema.validate_entity_data(&entity_type, &data)?;

    let old_data = decrypt_entity_blob(&old_blob, &data_key)?;
    let blind_index = blind_index_for(&schema, &entity_type, &data, &data_key)?;

    let mut changed: Vec<String> = data
        .iter()
        .filter(|(key, value)| old_data.get(*key) != Some(*value))
        .map(|(key, _)| key.clone())
        .collect();
    for key in old_data.keys() {
        if !data.contains_key(key) {
            changed.push(key.clone());
        }
    }
    changed.sort();
    changed.dedup();
    let changed_fields = if changed.is_empty() {
        "-".to_string()
    } else {
        changed.join(",")
    };

    // 3. Cifrar los nuevos datos con DataKey (mismo patrón que create_entity)
    let mut encrypted_fields: HashMap<String, String> = HashMap::new();
    for (field_name, field_value) in &data {
        let enc = crypto::encrypt_text(field_value, &data_key)?;
        let combined = format!("{}:{}", enc.ciphertext, enc.nonce);
        encrypted_fields.insert(field_name.clone(), combined);
    }

    let enc_data_json =
        serde_json::to_vec(&encrypted_fields).map_err(|e| format!("Error serializando: {}", e))?;

    // 4. Update + auditoría en una transacción.
    with_conn(&db_state, |conn| {
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| CommandError::internal(format!("No se pudo iniciar transacción: {}", e)))?;

        tx.execute(
            "UPDATE entities
             SET enc_data_blob = ?1,
                 blind_index = COALESCE(?2, blind_index),
                 updated_at = strftime('%Y-%m-%dT%H:%M:%SZ','now'),
                 updated_by_user_id = ?3
             WHERE id = ?4",
            params![
                &enc_data_json,
                blind_index.as_deref(),
                &actor.user_id,
                id
            ],
        )
        .map_err(map_entity_write_error)?;

        if tx.changes() == 0 {
            return Err(CommandError::new(ERR_ENTITY_NOT_FOUND));
        }

        record_audit(
            &tx,
            &actor.user_id,
            "entity_updated",
            None,
            &format!("entity_id={} fields={}", id, changed_fields),
        )?;
        tx.commit().map_err(|e| {
            CommandError::internal(format!("No se pudo confirmar la actualización: {}", e))
        })?;
        Ok(())
    })
}

/// Acceso de paciente ligado a una ficha (username + estado).
#[derive(Serialize, Debug)]
pub struct PatientAccess {
    pub user_id: String,
    pub username: String,
    pub entity_id: i64,
    pub is_active: bool,
}

/// Otorga acceso de paciente a una ficha: crea el usuario
/// `role: 'paciente'` ligado con `users.entity_id` (**alta lazy** — el
/// usuario se crea solo cuando hace falta, nunca en create_entity).
/// Admin o asistente; no requiere DataKey (es información de cuenta).
#[tauri::command]
pub fn grant_patient_access(
    entity_id: i64,
    username: String,
    password_plain: Zeroizing<String>,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
) -> Result<PatientAccess, CommandError> {
    let actor = require_admin_or_assistant(&session_state)?;

    let username = username.trim().to_string();
    if username.is_empty() {
        return Err(CommandError::new(ERR_USERNAME_EMPTY));
    }
    if password_plain.len() < 8 {
        return Err(CommandError::new(ERR_PASSWORD_TOO_SHORT).with_param("min", "8"));
    }
    let hashed = crate::security::auth::hash_password(&password_plain)?;
    let user_id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();

    with_conn(&db_state, |conn| {
        let entity_type: String = conn
            .query_row(
                "SELECT entity_type FROM entities WHERE id = ?1",
                params![entity_id],
                |r| r.get(0),
            )
            .map_err(|_| CommandError::new(ERR_ENTITY_NOT_FOUND))?;
        if entity_type != "patient" {
            return Err(CommandError::new(ERR_NOT_PATIENT_ENTITY));
        }

        let active: Option<String> = conn
            .query_row(
                "SELECT username FROM users WHERE entity_id = ?1 AND is_active = 1 LIMIT 1",
                params![entity_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(existing) = active {
            return Err(CommandError::new(ERR_PATIENT_ACCESS_EXISTS).with_param("username", existing));
        }

        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, entity_id, created_at)
             VALUES (?1, ?2, ?3, 'paciente', ?4, ?5)",
            params![&user_id, &username, &hashed, entity_id, &now],
        )
        .map_err(|e| {
            if e.to_string().contains("UNIQUE") {
                CommandError::new(ERR_USERNAME_TAKEN)
            } else {
                CommandError::internal(format!("Error creando el acceso: {}", e))
            }
        })?;

        record_audit(
            conn,
            &actor.user_id,
            "patient_access_grant",
            Some(&user_id),
            &format!("username={} entity_id={}", username, entity_id),
        )?;

        println!("🎟️ [Access] Acceso de paciente otorgado: @{} → entity {}", username, entity_id);
        Ok(PatientAccess {
            user_id,
            username,
            entity_id,
            is_active: true,
        })
    })
}

/// Estado del acceso de paciente de una ficha, si existe (la última
/// cuenta ligada, priorizando activas). No requiere DataKey. Misma puerta
/// que `grant_patient_access`: un paciente no debe enumerar accesos.
#[tauri::command]
pub fn get_entity_access(
    entity_id: i64,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
) -> Result<Option<PatientAccess>, CommandError> {
    require_admin_or_assistant(&session_state)?;

    with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT id, username, is_active FROM users
                 WHERE entity_id = ?1
                 ORDER BY is_active DESC, created_at DESC
                 LIMIT 1",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_row(params![entity_id], |r| {
            Ok(PatientAccess {
                user_id: r.get(0)?,
                username: r.get(1)?,
                entity_id,
                is_active: r.get::<_, i64>(2)? == 1,
            })
        })
        .optional()
        .map_err(|e| CommandError::internal(e.to_string()))
    })
}

// =======================================================================
// TESTS
// =======================================================================

#[cfg(test)]
mod tests {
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
}
