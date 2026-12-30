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
mod tests;
