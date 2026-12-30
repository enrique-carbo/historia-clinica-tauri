use crate::error::{
    CommandError, ERR_INVALID_CATEGORY, ERR_INVALID_STATUS, ERR_PROFILE_INCOMPLETE,
    ERR_SIGNING_KEY_MISSING,
};
use crate::security::crypto;
use crate::types::{DataKey, DbState, SessionState, SigningState};
use rusqlite::params;
use serde::Serialize;
use std::collections::HashMap;
use tauri::State;
use uuid::Uuid;

use super::{get_data_key, require_staff, with_conn};

pub type EntryPayload = HashMap<String, String>;

/// Descifra un campo opcional de professional_profiles (vacío si no existe).
fn decrypt_profile_field(ct: Option<String>, nonce: Option<String>, data_key: &[u8; 32]) -> String {
    match (ct, nonce) {
        (Some(ct), Some(nonce)) if !ct.is_empty() => {
            let enc = crypto::EncryptedData { ciphertext: ct, nonce };
            crypto::decrypt_text(&enc, data_key).unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// Exige un perfil profesional completo (nombre, profesión y matrícula) antes
/// de crear entries: la card y el export muestran la identidad del firmante.
fn require_complete_profile(
    conn: &rusqlite::Connection,
    author_id: &str,
    data_key: &[u8; 32],
) -> Result<(), CommandError> {
    #[derive(serde::Deserialize)]
    struct LicenseNum {
        number: String,
    }

    /// (ciphertext, nonce) × {nombre, profesión, matrículas}
    type ProfileRowFields = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );

    let row: Option<ProfileRowFields> = conn
        .query_row(
            "SELECT full_name_ciphertext, full_name_nonce,
                    profession_ciphertext, profession_nonce,
                    licenses_ciphertext, licenses_nonce
             FROM professional_profiles WHERE user_id = ?1",
            params![author_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .ok();

    let Some((fn_ct, fn_n, pr_ct, pr_n, li_ct, li_n)) = row else {
        return Err(CommandError::new(ERR_PROFILE_INCOMPLETE));
    };

    let full_name = decrypt_profile_field(fn_ct, fn_n, data_key);
    let profession = decrypt_profile_field(pr_ct, pr_n, data_key);
    let licenses_json = decrypt_profile_field(li_ct, li_n, data_key);
    let licenses: Vec<LicenseNum> = if licenses_json.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&licenses_json).map_err(|e| {
            CommandError::internal(format!("No se pudieron leer las matrículas del perfil: {}", e))
        })?
    };
    let has_license = licenses.iter().any(|l| !l.number.trim().is_empty());

    if full_name.trim().is_empty() || profession.trim().is_empty() || !has_license {
        return Err(CommandError::new(ERR_PROFILE_INCOMPLETE));
    }
    Ok(())
}

#[derive(Serialize, Debug)]
pub struct EntryRecord {
    pub id: String,
    pub category: String,
    pub subject_id: i64,
    pub author_id: String,
    pub author_name: String,
    pub author_profession: String,
    pub title: String,
    pub status: String,
    pub timestamp: String,
    pub payload: EntryPayload,
    pub signature: String,
    pub is_verified: bool,
    pub created_at: String,
}

/// Crea una nueva entry inmutable (append-only).
/// NO existe update ni delete para entries.
// Los `State<...>` los inyecta Tauri: la firma no es deuda del contrato interno.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn create_entry(
    category: String,
    subject_id: i64,
    session_state: State<'_, SessionState>,
    title: String,
    status: String,
    payload: EntryPayload,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>,
    signing_state: State<'_, SigningState>,
) -> Result<String, CommandError> {
    let data_key = get_data_key(&data_key_state)?;
    // Autor desde la sesión y solo staff: mantiene author_id y llave de
    // firma del mismo usuario por construcción (el parámetro no existe para
    // suplantar) y un paciente no escribe entries.
    let author_id = require_staff(&session_state)?.user_id;

    // Validar categoría
    let valid_categories = ["SOAP_NOTE", "MEDICATION", "ALLERGY", "CONDITION"];
    if !valid_categories.contains(&category.as_str()) {
        return Err(CommandError::new(ERR_INVALID_CATEGORY)
            .with_param("category", &category)
            .with_param("valid", valid_categories.join(", ")));
    }

    // Validar status
    let valid_statuses = ["ACTIVE", "RESOLVED", "COMPLETED"];
    if !valid_statuses.contains(&status.as_str()) {
        return Err(CommandError::new(ERR_INVALID_STATUS)
            .with_param("status", &status)
            .with_param("valid", valid_statuses.join(", ")));
    }

    // Perfil profesional completo: identidad del firmante en cards/export.
    with_conn(&db_state, |conn| require_complete_profile(conn, &author_id, &data_key))?;

    // Cifrar cada campo del payload con DataKey
    let mut encrypted_payload: HashMap<String, String> = HashMap::new();
    for (field_name, field_value) in &payload {
        let enc = crypto::encrypt_text(field_value, &data_key)?;
        let combined = format!("{}:{}", enc.ciphertext, enc.nonce);
        encrypted_payload.insert(field_name.clone(), combined);
    }

    let payload_json = serde_json::to_vec(&encrypted_payload)
        .map_err(|e| format!("Error serializando payload: {}", e))?;

    // FIRMA DIGITAL con la llave privada del usuario
    let sign_guard = signing_state.0.lock().unwrap();
    let private_key_bytes = sign_guard
        .as_ref()
        .ok_or_else(|| CommandError::new(ERR_SIGNING_KEY_MISSING))?;

    // id y created_at se generan ANTES de firmar: ambos entran en el material.
    let entry_id = Uuid::new_v4().to_string();
    let timestamp = chrono::Utc::now().to_rfc3339();
    // Mismo formato que producía `datetime('now')` de SQLite (UTC, sin offset)
    // para no romper el parsing del frontend.
    let created_at = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();

    let hash = signed_hash(
        &category,
        subject_id,
        &title,
        &status,
        &timestamp,
        &author_id,
        &entry_id,
        &created_at,
        &payload_json,
    );
    let signature_hex = crypto::sign_hash(&hash, private_key_bytes)?;

    let entry_id_clone = entry_id.clone();

    with_conn(&db_state, |conn| {
        conn.execute(
            "INSERT INTO entries (id, category, subject_id, author_id, title, status, timestamp, payload, signature, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                entry_id,
                category,
                subject_id,
                author_id,
                title,
                status,
                timestamp,
                payload_json,
                signature_hex,
                created_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })?;

    println!("✅ [Entry] Nueva entry creada: {}", entry_id_clone);
    Ok(entry_id_clone)
}

/// Obtiene una entry por ID (con verificación de firma)
#[tauri::command]
pub fn get_entry(
    id: String,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>,
) -> Result<EntryRecord, CommandError> {
    require_staff(&session_state)?;
    let data_key = get_data_key(&data_key_state)?;

    let row = with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT e.id, e.category, e.subject_id, e.author_id, e.title, e.status, e.timestamp,
                    e.payload, e.signature, e.created_at,
                    pp.full_name_ciphertext, pp.full_name_nonce,
                    pp.profession_ciphertext, pp.profession_nonce
                 FROM entries e
                 LEFT JOIN professional_profiles pp ON pp.user_id = e.author_id
                 WHERE e.id = ?1",
            )
            .map_err(|e| e.to_string())?;

        let result = stmt
            .query_row(params![id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Vec<u8>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, Option<String>>(10)?, // full_name_ciphertext
                    row.get::<_, Option<String>>(11)?, // full_name_nonce
                    row.get::<_, Option<String>>(12)?, // profession_ciphertext
                    row.get::<_, Option<String>>(13)?, // profession_nonce
                ))
            })
            .map_err(|e| e.to_string())?;

        Ok(result)
    })?;

    let (
        id,
        category,
        subject_id,
        author_id,
        title,
        status,
        timestamp,
        payload_blob,
        signature_hex,
        created_at,
        name_ct,
        name_nonce,
        profession_ct,
        profession_nonce,
    ) = row;

    // Descifrar nombre del autor
    let author_name = match (name_ct, name_nonce) {
        (Some(ct), Some(nonce)) if !ct.is_empty() => {
            let enc = crypto::EncryptedData {
                ciphertext: ct,
                nonce,
            };
            crypto::decrypt_text(&enc, &data_key)
                .unwrap_or_else(|_| "Autor desconocido".to_string())
        }
        _ => "Autor desconocido".to_string(),
    };
    let author_profession =
        decrypt_profile_field(profession_ct, profession_nonce, &data_key);

    let payload = decrypt_payload(&payload_blob, &data_key)?;

    // Verificar firma
    let hash = signed_hash(
        &category,
        subject_id,
        &title,
        &status,
        &timestamp,
        &author_id,
        &id,
        &created_at,
        &payload_blob,
    );

    // Obtener la llave pública del autor vigente en la fecha de la entry
    let pub_key_result = with_conn(&db_state, |conn| {
        Ok(public_key_at(conn, &author_id, &timestamp)?)
    });

    let is_verified = match pub_key_result {
        Ok(pk) => crypto::verify_signature(&hash, &signature_hex, &pk).unwrap_or(false),
        Err(_) => false,
    };

    Ok(EntryRecord {
        id,
        category,
        subject_id,
        author_id,
        author_name,
        author_profession,
        title,
        status,
        timestamp,
        payload,
        signature: signature_hex,
        is_verified,
        created_at,
    })
}

/// Obtiene entries de un paciente con paginación
#[tauri::command]
pub fn get_entries_by_subject(
    subject_id: i64,
    limit: i64,
    offset: i64,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>,
) -> Result<Vec<EntryRecord>, CommandError> {
    require_staff(&session_state)?;
    let data_key = get_data_key(&data_key_state)?;

    let rows = with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT e.id, e.category, e.subject_id, e.author_id, e.title, e.status, e.timestamp,
                    e.payload, e.signature, e.created_at,
                    pp.full_name_ciphertext, pp.full_name_nonce,
                    pp.profession_ciphertext, pp.profession_nonce
                 FROM entries e
                 LEFT JOIN professional_profiles pp ON pp.user_id = e.author_id
                 WHERE e.subject_id = ?1
                 ORDER BY e.timestamp DESC
                 LIMIT ?2 OFFSET ?3",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![subject_id, limit, offset], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Vec<u8>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<String>>(12)?,
                    row.get::<_, Option<String>>(13)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row.map_err(|e| e.to_string())?);
        }
        Ok(results)
    })?;

    let mut entries = Vec::new();
    for (
        id,
        category,
        subject_id,
        author_id,
        title,
        status,
        timestamp,
        payload_blob,
        signature_hex,
        created_at,
        name_ct,
        name_nonce,
        profession_ct,
        profession_nonce,
    ) in rows
    {
        // Descifrar nombre del autor
        let author_name = match (name_ct, name_nonce) {
            (Some(ct), Some(nonce)) if !ct.is_empty() => {
                let enc = crypto::EncryptedData {
                    ciphertext: ct,
                    nonce,
                };
                crypto::decrypt_text(&enc, &data_key)
                    .unwrap_or_else(|_| "Autor desconocido".to_string())
            }
            _ => "Autor desconocido".to_string(),
        };
        let author_profession =
            decrypt_profile_field(profession_ct, profession_nonce, &data_key);

        let payload = decrypt_payload(&payload_blob, &data_key)?;
        let hash = signed_hash(
            &category,
            subject_id,
            &title,
            &status,
            &timestamp,
            &author_id,
            &id,
            &created_at,
            &payload_blob,
        );

        let pub_key_result = with_conn(&db_state, |conn| {
            Ok(public_key_at(conn, &author_id, &timestamp)?)
        });

        let is_verified = match pub_key_result {
            Ok(pk) => crypto::verify_signature(&hash, &signature_hex, &pk).unwrap_or(false),
            Err(_) => false,
        };

        entries.push(EntryRecord {
            id,
            category,
            subject_id,
            author_id,
            author_name,
            author_profession,
            title,
            status,
            timestamp,
            payload,
            signature: signature_hex,
            is_verified,
            created_at,
        });
    }

    Ok(entries)
}

/// Obtiene entries filtradas por categoría con paginación
#[tauri::command]
pub fn get_entries_by_category(
    subject_id: i64,
    category: String,
    limit: i64,
    offset: i64,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>,
) -> Result<Vec<EntryRecord>, CommandError> {
    require_staff(&session_state)?;
    let data_key = get_data_key(&data_key_state)?;

    let rows = with_conn(&db_state, |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT e.id, e.category, e.subject_id, e.author_id, e.title, e.status, e.timestamp,
                    e.payload, e.signature, e.created_at,
                    pp.full_name_ciphertext, pp.full_name_nonce,
                    pp.profession_ciphertext, pp.profession_nonce
                 FROM entries e
                 LEFT JOIN professional_profiles pp ON pp.user_id = e.author_id
                 WHERE e.subject_id = ?1 AND e.category = ?2
                 ORDER BY e.timestamp DESC
                 LIMIT ?3 OFFSET ?4",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![subject_id, category, limit, offset], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Vec<u8>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<String>>(12)?,
                    row.get::<_, Option<String>>(13)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row.map_err(|e| e.to_string())?);
        }
        Ok(results)
    })?;

    let mut entries = Vec::new();
    for (
        id,
        category,
        subject_id,
        author_id,
        title,
        status,
        timestamp,
        payload_blob,
        signature_hex,
        created_at,
        name_ct,
        name_nonce,
        profession_ct,
        profession_nonce,
    ) in rows
    {
        // Descifrar nombre del autor
        let author_name = match (name_ct, name_nonce) {
            (Some(ct), Some(nonce)) if !ct.is_empty() => {
                let enc = crypto::EncryptedData {
                    ciphertext: ct,
                    nonce,
                };
                crypto::decrypt_text(&enc, &data_key)
                    .unwrap_or_else(|_| "Autor desconocido".to_string())
            }
            _ => "Autor desconocido".to_string(),
        };
        let author_profession =
            decrypt_profile_field(profession_ct, profession_nonce, &data_key);

        let payload = decrypt_payload(&payload_blob, &data_key)?;
        let hash = signed_hash(
            &category,
            subject_id,
            &title,
            &status,
            &timestamp,
            &author_id,
            &id,
            &created_at,
            &payload_blob,
        );

        let pub_key_result = with_conn(&db_state, |conn| {
            Ok(public_key_at(conn, &author_id, &timestamp)?)
        });

        let is_verified = match pub_key_result {
            Ok(pk) => crypto::verify_signature(&hash, &signature_hex, &pk).unwrap_or(false),
            Err(_) => false,
        };

        entries.push(EntryRecord {
            id,
            category,
            subject_id,
            author_id,
            author_name,
            author_profession,
            title,
            status,
            timestamp,
            payload,
            signature: signature_hex,
            is_verified,
            created_at,
        });
    }

    Ok(entries)
}

/// Busca entries por título (búsqueda parcial, case-insensitive)
// Tauri inyecta los State; agruparlos en un struct cambiaría el contrato del
// invoke. Mismo criterio que create_entry/unlock_vault/seed_recovery.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn search_entries(
    subject_id: i64,
    query: String,
    category: Option<String>,
    limit: i64,
    offset: i64,
    session_state: State<'_, SessionState>,
    db_state: State<'_, DbState>,
    data_key_state: State<'_, DataKey>,
) -> Result<Vec<EntryRecord>, CommandError> {
    require_staff(&session_state)?;
    let data_key = get_data_key(&data_key_state)?;
    let search_pattern = format!("%{}%", query.trim().to_lowercase());

    type RowTuple = (
        String,
        String,
        i64,
        String,
        String,
        String,
        String,
        Vec<u8>,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );

    let rows: Vec<RowTuple> = with_conn(&db_state, |conn| {
        let (sql, n_params) = match &category {
            Some(_) => (
                "SELECT e.id, e.category, e.subject_id, e.author_id, e.title, e.status, e.timestamp,
                    e.payload, e.signature, e.created_at,
                    pp.full_name_ciphertext, pp.full_name_nonce,
                    pp.profession_ciphertext, pp.profession_nonce
                 FROM entries e
                 LEFT JOIN professional_profiles pp ON pp.user_id = e.author_id
                 WHERE e.subject_id = ?1 AND e.category = ?2
                    AND LOWER(e.title) LIKE ?3
                 ORDER BY e.timestamp DESC
                 LIMIT ?4 OFFSET ?5",
                5,
            ),
            None => (
                "SELECT e.id, e.category, e.subject_id, e.author_id, e.title, e.status, e.timestamp,
                    e.payload, e.signature, e.created_at,
                    pp.full_name_ciphertext, pp.full_name_nonce,
                    pp.profession_ciphertext, pp.profession_nonce
                 FROM entries e
                 LEFT JOIN professional_profiles pp ON pp.user_id = e.author_id
                 WHERE e.subject_id = ?1
                    AND LOWER(e.title) LIKE ?2
                 ORDER BY e.timestamp DESC
                 LIMIT ?3 OFFSET ?4",
                4,
            ),
        };

        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;

        let row_mapper = |row: &rusqlite::Row| -> rusqlite::Result<RowTuple> {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
                row.get(12)?,
                row.get(13)?,
            ))
        };

        let mut results = Vec::new();
        if n_params == 5 {
            let cat = category.clone().unwrap_or_default();
            let rows_iter = stmt
                .query_map(
                    params![subject_id, cat, search_pattern, limit, offset],
                    row_mapper,
                )
                .map_err(|e| e.to_string())?;
            for row in rows_iter {
                results.push(row.map_err(|e| e.to_string())?);
            }
        } else {
            let rows_iter = stmt
                .query_map(params![subject_id, search_pattern, limit, offset], row_mapper)
                .map_err(|e| e.to_string())?;
            for row in rows_iter {
                results.push(row.map_err(|e| e.to_string())?);
            }
        }
        Ok(results)
    })?;

    let mut entries = Vec::new();
    for (
        id,
        category,
        subject_id,
        author_id,
        title,
        status,
        timestamp,
        payload_blob,
        signature_hex,
        created_at,
        name_ct,
        name_nonce,
        profession_ct,
        profession_nonce,
    ) in rows
    {
        let author_name = match (name_ct, name_nonce) {
            (Some(ct), Some(nonce)) if !ct.is_empty() => {
                let enc = crypto::EncryptedData {
                    ciphertext: ct,
                    nonce,
                };
                crypto::decrypt_text(&enc, &data_key)
                    .unwrap_or_else(|_| "Autor desconocido".to_string())
            }
            _ => "Autor desconocido".to_string(),
        };
        let author_profession =
            decrypt_profile_field(profession_ct, profession_nonce, &data_key);

        let payload = decrypt_payload(&payload_blob, &data_key)?;
        let hash = signed_hash(
            &category,
            subject_id,
            &title,
            &status,
            &timestamp,
            &author_id,
            &id,
            &created_at,
            &payload_blob,
        );

        let pub_key_result = with_conn(&db_state, |conn| {
            Ok(public_key_at(conn, &author_id, &timestamp)?)
        });

        let is_verified = match pub_key_result {
            Ok(pk) => crypto::verify_signature(&hash, &signature_hex, &pk).unwrap_or(false),
            Err(_) => false,
        };

        entries.push(EntryRecord {
            id,
            category,
            subject_id,
            author_id,
            author_name,
            author_profession,
            title,
            status,
            timestamp,
            payload,
            signature: signature_hex,
            is_verified,
            created_at,
        });
    }

    Ok(entries)
}

/// Material canónico que se firma/verifica con Ed25519.
///
/// Se serializa como JSON (campos en orden de declaración → determinista), lo
/// que elimina la ambigüedad de re-partición del viejo formato concatenado con
/// `|`: un title que contiene el delimitador ya no puede desplazar la frontera
/// con los campos vecinos. Cubre todos los atributos de la fila, no solo la
/// metadata clínica: `id`, `author_id` y `created_at` también quedan atados a
/// la firma.
///
/// `payload_hex` son los BYTES CRUDOS persistidos (JSON del mapa cifrado) en
/// hex: cualquier re-escritura del payload —incluso re-cifrado con la misma
/// DataKey— rompe la firma. Nunca se re-serializa el `HashMap` del payload
/// (su orden de claves no está garantizado).
#[derive(Serialize)]
struct SignedMaterial<'a> {
    category: &'a str,
    subject_id: i64,
    title: &'a str,
    status: &'a str,
    timestamp: &'a str,
    author_id: &'a str,
    id: &'a str,
    created_at: &'a str,
    payload_hex: String,
}

/// Hash SHA-256 del material canónico. Es la ÚNICA fuente de verdad del
/// formato firmado: creación y las 4 rutas de verificación pasan por acá.
/// `#[allow]` porque agrupa todos los campos de la fila en una sola firma
/// atómica — dispersarlos en call sites es lo que introduce divergencias.
#[allow(clippy::too_many_arguments)]
fn signed_hash(
    category: &str,
    subject_id: i64,
    title: &str,
    status: &str,
    timestamp: &str,
    author_id: &str,
    id: &str,
    created_at: &str,
    payload_blob: &[u8],
) -> [u8; 32] {
    let material = SignedMaterial {
        category,
        subject_id,
        title,
        status,
        timestamp,
        author_id,
        id,
        created_at,
        payload_hex: hex::encode(payload_blob),
    };
    // Serializar una struct de campos escalar no puede fallar en la práctica.
    let json = serde_json::to_string(&material)
        .expect("serialización de SignedMaterial no puede fallar");
    crypto::hash_document(&json)
}

/// Llave pública del autor vigente en `entry_timestamp`, según el histórico
/// `signing_keys`. Permite verificar entries firmadas antes de un reset de
/// contraseña o una rotación de llave. Fallback a `professional_profiles`
/// para registros previos al histórico. `pub` porque la reusa la
/// verificación del manifest de respaldos (`security::backup`).
pub fn public_key_at(
    conn: &rusqlite::Connection,
    author_id: &str,
    entry_timestamp: &str,
) -> Result<String, String> {
    let historical: Option<String> = conn
        .query_row(
            "SELECT public_key FROM signing_keys
             WHERE user_id = ?1 AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to > ?2)
             ORDER BY valid_from DESC
             LIMIT 1",
            params![author_id, entry_timestamp],
            |r| r.get(0),
        )
        .ok();

    match historical {
        Some(pk) => Ok(pk),
        None => conn
            .query_row(
                "SELECT public_key FROM professional_profiles WHERE user_id = ?1",
                params![author_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string()),
    }
}

/// Descifra el payload de una entry
fn decrypt_payload(
    payload_blob: &[u8],
    data_key: &[u8; 32],
) -> Result<EntryPayload, String> {
    let encrypted_fields: HashMap<String, String> = serde_json::from_slice(payload_blob)
        .map_err(|e| format!("Error parseando payload cifrado: {}", e))?;

    let mut payload: EntryPayload = HashMap::new();
    for (field_name, combined) in encrypted_fields {
        let parts: Vec<&str> = combined.split(':').collect();
        if parts.len() != 2 {
            return Err(format!("Formato inválido en campo {}", field_name));
        }

        let enc = crypto::EncryptedData {
            ciphertext: parts[0].to_string(),
            nonce: parts[1].to_string(),
        };

        let decrypted =
            crypto::decrypt_text(&enc, data_key)
                .map_err(|e| format!("Error descifrando campo {}: {}", field_name, e))?;

        payload.insert(field_name, decrypted);
    }

    Ok(payload)
}

// =======================================================================
// TESTS
// =======================================================================

#[cfg(test)]
mod tests;
