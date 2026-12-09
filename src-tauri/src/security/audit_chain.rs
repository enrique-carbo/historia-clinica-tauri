//! Cadena de hashes de `audit_log`.
//!
//! Cada evento se encadena al anterior:
//!
//! ```text
//! hash_n = SHA-256("fichio/audit-chain/v1" || prev_hash || campos canónicos)
//! ```
//!
//! Los campos se serializan con longitud-prefijo (no JSON) para que no haya
//! ambigüedad entre, por ejemplo, `actor="a" action="bc"` y `actor="ab"
//! action="c"`. La cadena permite detectar ediciones y borrados en el medio;
//! el truncamiento por el final se detecta con el ancla firmada de los
//! respaldos (fase 2.3).
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const CHAIN_DOMAIN: &[u8] = b"fichio/audit-chain/v1";
pub const GENESIS_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ChainStatus {
    pub ok: bool,
    pub count: i64,
    pub head: String,
    pub broken_at: Option<i64>,
    pub reason: Option<String>,
}

/// Hash del evento. `prev_hash` es el hex del hash anterior (64 chars).
pub fn hash_for(
    prev_hash: &str,
    actor: Option<&str>,
    action: &str,
    target: Option<&str>,
    detail: Option<&str>,
    created_at: &str,
) -> Result<String, String> {
    let prev_bytes =
        hex::decode(prev_hash).map_err(|_| "prev_hash inválido (no es hex)".to_string())?;
    if prev_bytes.len() != 32 {
        return Err("prev_hash inválido (debe tener 32 bytes)".to_string());
    }

    let mut material = Vec::with_capacity(128);
    material.extend_from_slice(CHAIN_DOMAIN);
    material.extend_from_slice(&prev_bytes);
    put_opt(&mut material, actor);
    put_str(&mut material, action);
    put_opt(&mut material, target);
    put_opt(&mut material, detail);
    put_str(&mut material, created_at);

    Ok(hex::encode(Sha256::digest(&material)))
}

/// Inserta un evento encadenado al último. Devuelve el hash nuevo.
pub fn append(
    conn: &Connection,
    actor: Option<&str>,
    action: &str,
    target: Option<&str>,
    detail: Option<&str>,
    created_at: &str,
) -> Result<String, String> {
    let prev: Option<String> = conn
        .query_row(
            "SELECT hash FROM audit_log ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("No se pudo leer el último hash de auditoría: {}", e))?;

    let prev_hash = prev.unwrap_or_else(|| GENESIS_HASH.to_string());
    let hash = hash_for(&prev_hash, actor, action, target, detail, created_at)?;

    conn.execute(
        "INSERT INTO audit_log
            (actor_user_id, action, target_user_id, detail, created_at, prev_hash, hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7);",
        params![actor, action, target, detail, created_at, prev_hash, hash],
    )
    .map_err(|e| format!("Error registrando evento de auditoría: {}", e))?;

    Ok(hash)
}

/// Recorre la cadena y devuelve el primer punto roto (si existe).
pub fn verify(conn: &Connection) -> Result<ChainStatus, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, actor_user_id, action, target_user_id, detail, created_at,
                    prev_hash, hash
             FROM audit_log
             ORDER BY id ASC;",
        )
        .map_err(|e| format!("No se pudo preparar la verificación de auditoría: {}", e))?;

    let rows = stmt
        .query_map([], |row| {
            Ok(AuditRow {
                id: row.get(0)?,
                actor: row.get(1)?,
                action: row.get(2)?,
                target: row.get(3)?,
                detail: row.get(4)?,
                created_at: row.get(5)?,
                prev_hash: row.get(6)?,
                hash: row.get(7)?,
            })
        })
        .map_err(|e| format!("No se pudo leer la auditoría: {}", e))?;

    let mut expected_prev = GENESIS_HASH.to_string();
    let mut count = 0i64;

    for row in rows {
        let row = row.map_err(|e| format!("No se pudo leer un evento de auditoría: {}", e))?;
        count += 1;

        if row.prev_hash != expected_prev {
            return Ok(broken(
                count,
                row.id,
                "prev_hash no coincide con el evento anterior".to_string(),
            ));
        }

        match hash_for(
            &row.prev_hash,
            row.actor.as_deref(),
            &row.action,
            row.target.as_deref(),
            row.detail.as_deref(),
            &row.created_at,
        ) {
            Ok(computed) if computed == row.hash => expected_prev = computed,
            Ok(_) => {
                return Ok(broken(
                    count,
                    row.id,
                    "el hash del evento no coincide con su contenido".to_string(),
                ))
            }
            Err(e) => return Ok(broken(count, row.id, e)),
        }
    }

    Ok(ChainStatus {
        ok: true,
        count,
        head: expected_prev,
        broken_at: None,
        reason: None,
    })
}

/// Último hash de la cadena (o génesis si está vacía). Lo usa el ancla de
/// respaldos en fase 2.3; hasta entonces solo lo ejercitan los tests.
#[allow(dead_code)]
pub fn head_hash(conn: &Connection) -> Result<String, String> {
    conn.query_row(
        "SELECT hash FROM audit_log ORDER BY id DESC LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
    .map(|value| value.unwrap_or_else(|| GENESIS_HASH.to_string()))
    .map_err(|e| format!("No se pudo leer el head de auditoría: {}", e))
}

struct AuditRow {
    id: i64,
    actor: Option<String>,
    action: String,
    target: Option<String>,
    detail: Option<String>,
    created_at: String,
    prev_hash: String,
    hash: String,
}

fn broken(count: i64, id: i64, reason: String) -> ChainStatus {
    ChainStatus {
        ok: false,
        count,
        head: String::new(),
        broken_at: Some(id),
        reason: Some(reason),
    }
}

fn put_str(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&(value.len() as u64).to_be_bytes());
    out.extend_from_slice(value.as_bytes());
}

fn put_opt(out: &mut Vec<u8>, value: Option<&str>) {
    match value {
        Some(value) => {
            out.push(1);
            put_str(out, value);
        }
        None => out.push(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE audit_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                actor_user_id TEXT,
                action TEXT NOT NULL,
                target_user_id TEXT,
                detail TEXT,
                created_at TEXT NOT NULL,
                prev_hash TEXT NOT NULL,
                hash TEXT NOT NULL
            );",
        )
        .unwrap();
        conn
    }

    #[test]
    fn hash_es_determinista_y_sensible_a_cada_campo() {
        let base = hash_for(GENESIS_HASH, Some("u1"), "user_create", None, Some("x"), "t")
            .unwrap();
        assert_eq!(
            base,
            hash_for(GENESIS_HASH, Some("u1"), "user_create", None, Some("x"), "t").unwrap()
        );
        assert_ne!(
            base,
            hash_for(GENESIS_HASH, Some("u2"), "user_create", None, Some("x"), "t").unwrap()
        );
        assert_ne!(
            base,
            hash_for(GENESIS_HASH, Some("u1"), "user_create", None, Some("y"), "t").unwrap()
        );
        assert_ne!(
            base,
            hash_for(GENESIS_HASH, Some("u1"), "user_create", None, Some("x"), "t2").unwrap()
        );
        assert_ne!(
            base,
            hash_for(&"1".repeat(64), Some("u1"), "user_create", None, Some("x"), "t").unwrap()
        );
    }

    #[test]
    fn rechaza_prev_hash_invalido() {
        assert!(hash_for("no-hex", None, "a", None, None, "t").is_err());
        assert!(hash_for("00", None, "a", None, None, "t").is_err());
    }

    #[test]
    fn cadena_vacia_verifica() {
        let conn = test_conn();
        let status = verify(&conn).unwrap();
        assert!(status.ok);
        assert_eq!(status.count, 0);
        assert_eq!(status.head, GENESIS_HASH);
    }

    #[test]
    fn append_y_verify_encadenan_incluyendo_anonimos() {
        let conn = test_conn();
        let h1 = append(&conn, Some("u1"), "login_success", None, Some("username=u1"), "t1").unwrap();
        let h2 = append(&conn, None, "login_failed", Some("u1"), Some("username=u1"), "t2").unwrap();
        let h3 = append(&conn, Some("u1"), "user_create", None, None, "t3").unwrap();

        let status = verify(&conn).unwrap();
        assert!(status.ok, "{:?}", status);
        assert_eq!(status.count, 3);
        assert_eq!(status.head, h3);
        assert_ne!(h1, h2);
        assert_eq!(head_hash(&conn).unwrap(), h3);
    }

    #[test]
    fn detecta_edicion_de_un_evento() {
        let conn = test_conn();
        append(&conn, Some("u1"), "a", None, Some("original"), "t1").unwrap();
        append(&conn, Some("u1"), "b", None, Some("original"), "t2").unwrap();
        append(&conn, Some("u1"), "c", None, Some("original"), "t3").unwrap();

        conn.execute("UPDATE audit_log SET detail = 'alterado' WHERE id = 2", [])
            .unwrap();

        let status = verify(&conn).unwrap();
        assert!(!status.ok);
        assert_eq!(status.broken_at, Some(2));
        assert!(status.reason.unwrap().contains("hash"));
    }

    #[test]
    fn detecta_borrado_en_el_medio() {
        let conn = test_conn();
        append(&conn, Some("u1"), "a", None, None, "t1").unwrap();
        append(&conn, Some("u1"), "b", None, None, "t2").unwrap();
        append(&conn, Some("u1"), "c", None, None, "t3").unwrap();

        conn.execute("DELETE FROM audit_log WHERE id = 2", []).unwrap();

        let status = verify(&conn).unwrap();
        assert!(!status.ok);
        assert_eq!(status.broken_at, Some(3));
        assert!(status.reason.unwrap().contains("prev_hash"));
    }

    #[test]
    fn truncar_el_final_no_rompe_la_cadena() {
        // Limitación conocida: el ancla firmada de 2.3 detecta el truncamiento.
        let conn = test_conn();
        append(&conn, Some("u1"), "a", None, None, "t1").unwrap();
        append(&conn, Some("u1"), "b", None, None, "t2").unwrap();

        conn.execute("DELETE FROM audit_log WHERE id = 2", []).unwrap();

        let status = verify(&conn).unwrap();
        assert!(status.ok);
        assert_eq!(status.count, 1);
    }
}
