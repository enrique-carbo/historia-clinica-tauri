use crate::security::audit_chain;
use rusqlite::{Connection, Transaction};

/// Migración de esquema: append-only. Nunca editar una versión ya
/// aplicada — siempre agregar una nueva al final de `MIGRATIONS`.
pub struct Migration {
    pub version: u32,
    pub description: &'static str,
    pub up: fn(&Connection) -> Result<(), String>,
}

// =======================================================================
// CATÁLOGO DE MIGRACIONES
// =======================================================================
//
// Convención:
//  - Las versiones son contiguas y arrancan en 1 (user_version 0 = sin migrar).
//  - Cada migración corre en SU propia transacción; si falla, rollback total.
//  - `PRAGMA user_version` se actualiza en la misma transacción.
//  - Si la DB tiene un user_version MAYOR al último conocido, la app no
//    arranca (una versión más nueva de la app creó esa base).

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        description: "baseline: esquema inicial (users, profiles, signing_keys, audit_log, entities, entries, sync)",
        up: v001_baseline,
    },
    Migration {
        version: 2,
        description: "módulos: registro de activación y acceso (modules, module_access)",
        up: v002_modules,
    },
    Migration {
        version: 3,
        description: "auditoría: cadena de hashes + triggers append-only",
        up: v003_audit_chain,
    },
    Migration {
        version: 4,
        description: "entities: updated_at/updated_by para trazabilidad de filiación",
        up: v004_entity_update_metadata,
    },
];

/// v001: esquema inicial completo (movido desde init_db sin cambios).
/// Usa IF NOT EXISTS → idempotente para DBs de desarrollo creadas antes
/// del harness (user_version 0 con tablas ya presentes).
fn v001_baseline(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        -- ============================================================
        -- TABLAS PADRE (se crean primero, son referenciadas por hijas)
        -- ============================================================

        -- 1. Usuarios (administrador, asistente, profesional, paciente)
        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            username TEXT UNIQUE NOT NULL,
            password_hash TEXT NOT NULL,
            role TEXT CHECK(role IN ('administrador', 'asistente', 'profesional', 'paciente')) NOT NULL,
            entity_id INTEGER,
            created_at TEXT NOT NULL,
            is_active INTEGER NOT NULL DEFAULT 1 CHECK(is_active IN (0, 1)),
            last_login_at TEXT,
            FOREIGN KEY(entity_id) REFERENCES entities(id)
        );

        -- 2. Perfiles profesionales (datos + llave pública vigente de firma)
        CREATE TABLE IF NOT EXISTS professional_profiles (
            user_id TEXT PRIMARY KEY,
            full_name_ciphertext TEXT NOT NULL,
            full_name_nonce TEXT NOT NULL,
            specialty_ciphertext TEXT NOT NULL,
            specialty_nonce TEXT NOT NULL,
            profession_ciphertext TEXT NOT NULL DEFAULT '',
            profession_nonce TEXT NOT NULL DEFAULT '',
            licenses_ciphertext TEXT NOT NULL DEFAULT '',
            licenses_nonce TEXT NOT NULL DEFAULT '',
            city_ciphertext TEXT NOT NULL DEFAULT '',
            city_nonce TEXT NOT NULL DEFAULT '',
            country_ciphertext TEXT NOT NULL DEFAULT '',
            country_nonce TEXT NOT NULL DEFAULT '',
            public_key TEXT NOT NULL,
            address_ciphertext TEXT NOT NULL DEFAULT '',
            address_nonce TEXT NOT NULL DEFAULT '',
            phone_ciphertext TEXT NOT NULL DEFAULT '',
            phone_nonce TEXT NOT NULL DEFAULT '',
            email_ciphertext TEXT NOT NULL DEFAULT '',
            email_nonce TEXT NOT NULL DEFAULT '',
            website_ciphertext TEXT NOT NULL DEFAULT '',
            website_nonce TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL,
            FOREIGN KEY(user_id) REFERENCES users(id)
        );

        -- 3. Histórico de llaves públicas de firma (Ed25519) por usuario.
        --    valid_to NULL = clave vigente.
        CREATE TABLE IF NOT EXISTS signing_keys (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            public_key TEXT NOT NULL,
            valid_from TEXT NOT NULL,
            valid_to TEXT,
            FOREIGN KEY(user_id) REFERENCES users(id) ON DELETE RESTRICT
        );

        CREATE INDEX IF NOT EXISTS idx_signing_keys_lookup
            ON signing_keys(user_id, valid_from DESC);

        -- 4. Auditoría: acciones sensibles del rol administrador
        CREATE TABLE IF NOT EXISTS audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            actor_user_id TEXT,
            action TEXT NOT NULL,
            target_user_id TEXT,
            detail TEXT,
            created_at TEXT NOT NULL,
            FOREIGN KEY(actor_user_id) REFERENCES users(id) ON DELETE SET NULL,
            FOREIGN KEY(target_user_id) REFERENCES users(id) ON DELETE SET NULL
        );

        CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_log(created_at DESC);

        -- ============================================================
        -- TABLAS GENÉRICAS (Template v1)
        -- ============================================================

        -- Entidades genéricas: pacientes humanos o animales
        CREATE TABLE IF NOT EXISTS entities (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            external_id TEXT UNIQUE,
            entity_type TEXT NOT NULL,
            created_by_user_id TEXT NOT NULL,
            blind_index TEXT UNIQUE,
            enc_data_blob BLOB NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_entities_type ON entities(entity_type);

        -- Claves de datos por entidad (telemedicina)
        CREATE TABLE IF NOT EXISTS entity_keys (
            entity_id INTEGER PRIMARY KEY,
            entity_data_key_ciphertext TEXT NOT NULL,
            entity_data_key_nonce TEXT NOT NULL,
            created_at TEXT NOT NULL,
            FOREIGN KEY(entity_id) REFERENCES entities(id)
        );

        -- Cola de sincronización FIFO
        CREATE TABLE IF NOT EXISTS sync_queue (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            table_name TEXT NOT NULL,
            local_record_id INTEGER NOT NULL,
            external_record_id TEXT,
            operation TEXT NOT NULL,
            created_at TEXT NOT NULL
        );

        -- ============================================================
        -- TABLA CORE ENTITY-ENTRY (Append-Only)
        -- ============================================================

        -- Entries: hechos clínicos inmutables
        CREATE TABLE IF NOT EXISTS entries (
            id TEXT PRIMARY KEY NOT NULL,
            category TEXT NOT NULL CHECK(category IN ('SOAP_NOTE', 'MEDICATION', 'ALLERGY', 'CONDITION')),
            subject_id INTEGER NOT NULL,
            author_id TEXT NOT NULL,
            title TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('ACTIVE', 'RESOLVED', 'COMPLETED')),
            timestamp TEXT NOT NULL,
            payload BLOB NOT NULL,
            signature TEXT NOT NULL,
            created_at TEXT NOT NULL,
            is_synced INTEGER NOT NULL DEFAULT 0 CHECK(is_synced IN (0, 1)),
            FOREIGN KEY(subject_id) REFERENCES entities(id) ON DELETE RESTRICT,
            FOREIGN KEY(author_id) REFERENCES users(id) ON DELETE RESTRICT
        );

        CREATE INDEX IF NOT EXISTS idx_entries_subject ON entries(subject_id, timestamp DESC);
        CREATE INDEX IF NOT EXISTS idx_entries_category ON entries(category);
        CREATE INDEX IF NOT EXISTS idx_entries_sync ON entries(is_synced) WHERE is_synced = 0;
        CREATE INDEX IF NOT EXISTS idx_sync_queue_table ON sync_queue(table_name);
        "#,
    )
    .map_err(|e| format!("v001_baseline falló: {}", e))
}

// =======================================================================
// RUNNER
// =======================================================================

/// Aplica las migraciones pendientes de `MIGRATIONS`. Devuelve la versión final.
/// v002: registro de módulos en la DB del Core.
///
/// **No** son tablas de datos de módulos: cada módulo guarda lo suyo en su
/// propia `fichio-<id>.db` (§7). Acá vive solo la gobernanza del host:
/// activación (`modules.state`) y acceso por profesional (`module_access`).
fn v002_modules(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS modules (
            id TEXT PRIMARY KEY NOT NULL,
            state TEXT NOT NULL DEFAULT 'inactive'
                CHECK(state IN ('inactive','active','uninstalled')),
            activated_at TEXT,
            activated_by TEXT,
            FOREIGN KEY(activated_by) REFERENCES users(id) ON DELETE SET NULL
        );

        CREATE TABLE IF NOT EXISTS module_access (
            module_id TEXT NOT NULL,
            user_id   TEXT NOT NULL,
            granted_at TEXT NOT NULL,
            granted_by TEXT NOT NULL,
            PRIMARY KEY (module_id, user_id),
            FOREIGN KEY(module_id) REFERENCES modules(id) ON DELETE CASCADE,
            FOREIGN KEY(user_id)   REFERENCES users(id)   ON DELETE CASCADE,
            FOREIGN KEY(granted_by) REFERENCES users(id)  ON DELETE RESTRICT
        );
        "#,
    )
    .map_err(|e| format!("v002 falló: {}", e))
}

/// v003: cadena de hashes de `audit_log` y triggers append-only.
///
/// El backfill corre antes de crear los triggers. La migración entera va en
/// la transacción del runner, así que un fallo deja la DB como estaba
/// (incluidos los `ALTER TABLE`, que SQLite también revierte).
fn v003_audit_chain(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "ALTER TABLE audit_log ADD COLUMN prev_hash TEXT NOT NULL DEFAULT '';
         ALTER TABLE audit_log ADD COLUMN hash TEXT NOT NULL DEFAULT '';",
    )
    .map_err(|e| format!("No se pudieron agregar columnas de cadena: {}", e))?;

    type BackfillRow = (i64, Option<String>, String, Option<String>, Option<String>, String);
    let rows: Vec<BackfillRow> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, actor_user_id, action, target_user_id, detail, created_at
                 FROM audit_log ORDER BY id ASC;",
            )
            .map_err(|e| format!("No se pudo leer auditoría para backfill: {}", e))?;
        let mapped = stmt
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .map_err(|e| format!("No se pudo recorrer auditoría para backfill: {}", e))?;
        mapped
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| format!("No se pudo leer una fila de auditoría: {}", e))?
    };

    let mut prev = audit_chain::GENESIS_HASH.to_string();
    for (id, actor, action, target, detail, created_at) in rows {
        let hash = audit_chain::hash_for(
            &prev,
            actor.as_deref(),
            &action,
            target.as_deref(),
            detail.as_deref(),
            &created_at,
        )?;
        conn.execute(
            "UPDATE audit_log SET prev_hash = ?1, hash = ?2 WHERE id = ?3;",
            rusqlite::params![&prev, &hash, id],
        )
        .map_err(|e| format!("No se pudo backfillear el evento {}: {}", id, e))?;
        prev = hash;
    }

    // `UPDATE OF` deja actualizar solo `is_synced` en entries, que el sync
    // necesita; cualquier columna clínica o de firma queda bloqueada.
    conn.execute_batch(
        r#"
        CREATE TRIGGER IF NOT EXISTS entries_no_update
        BEFORE UPDATE OF id, category, subject_id, author_id, title, status,
                         timestamp, payload, signature, created_at
        ON entries
        BEGIN SELECT RAISE(ABORT, 'entries es append-only'); END;

        CREATE TRIGGER IF NOT EXISTS entries_no_delete
        BEFORE DELETE ON entries
        BEGIN SELECT RAISE(ABORT, 'entries es append-only'); END;

        CREATE TRIGGER IF NOT EXISTS audit_log_no_update
        BEFORE UPDATE ON audit_log
        BEGIN SELECT RAISE(ABORT, 'audit_log es append-only'); END;

        CREATE TRIGGER IF NOT EXISTS audit_log_no_delete
        BEFORE DELETE ON audit_log
        BEGIN SELECT RAISE(ABORT, 'audit_log es append-only'); END;
        "#,
    )
    .map_err(|e| format!("No se pudieron crear los triggers append-only: {}", e))?;

    Ok(())
}

/// v004: trazabilidad de la filiación. `updated_at` se normaliza a UTC con
/// `Z` (parseable por el frontend); las filas viejas toman `created_at` y
/// `created_by_user_id`.
fn v004_entity_update_metadata(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "ALTER TABLE entities ADD COLUMN updated_at TEXT NOT NULL DEFAULT '';
         ALTER TABLE entities ADD COLUMN updated_by_user_id TEXT;",
    )
    .map_err(|e| format!("No se pudieron agregar columnas de actualización: {}", e))?;

    conn.execute(
        "UPDATE entities
         SET updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', created_at),
             updated_by_user_id = created_by_user_id;",
        [],
    )
    .map_err(|e| format!("No se pudo backfillear updated_at/updated_by: {}", e))?;

    Ok(())
}

pub fn run_migrations(conn: &mut Connection) -> Result<u32, String> {
    run_migrations_with(conn, MIGRATIONS)
}

fn run_migrations_with(conn: &mut Connection, migrations: &[Migration]) -> Result<u32, String> {
    let current: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| format!("No se pudo leer user_version: {}", e))?;

    let latest = migrations.len() as u32;

    if current > latest {
        return Err(format!(
            "La base de datos (versión {}) fue creada por una versión más nueva de la app (máx. {}). Actualizá la aplicación para usarla.",
            current, latest
        ));
    }

    for m in migrations.iter().filter(|m| m.version > current) {
        let tx: Transaction = conn
            .transaction()
            .map_err(|e| format!("No se pudo abrir transacción para v{}: {}", m.version, e))?;

        (m.up)(&tx).map_err(|e| {
            format!(
                "Migración v{} ({}) falló y fue revertida: {}",
                m.version, m.description, e
            )
        })?;

        tx.execute_batch(&format!("PRAGMA user_version = {}", m.version))
            .map_err(|e| format!("No se pudo fijar user_version a {}: {}", m.version, e))?;

        tx.commit()
            .map_err(|e| format!("No se pudo confirmar la migración v{}: {}", m.version, e))?;

        println!(
            "🧬 [DB] Migración aplicada: v{} — {}",
            m.version, m.description
        );
    }

    Ok(latest.max(current))
}

// =======================================================================
// TESTS
// =======================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn open_mem() -> Connection {
        Connection::open_in_memory().unwrap()
    }

    fn user_version(conn: &Connection) -> u32 {
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    fn table_exists(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            [name],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            > 0
    }

    fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
            [table, column],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            > 0
    }

    fn trigger_exists(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name=?1",
            [name],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            > 0
    }

    #[test]
    fn v004_backfillea_updated_at_y_updated_by() {
        let mut conn = open_mem();
        run_migrations_with(&mut conn, &MIGRATIONS[..3]).unwrap();

        conn.execute(
            "INSERT INTO entities
                (entity_type, created_by_user_id, enc_data_blob, created_at)
             VALUES ('patient', 'u', x'00', '2026-01-02 03:04:05')",
            [],
        )
        .unwrap();

        run_migrations_with(&mut conn, &MIGRATIONS[..4]).unwrap();

        let (updated_at, updated_by): (String, Option<String>) = conn
            .query_row(
                "SELECT updated_at, updated_by_user_id FROM entities",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(updated_at, "2026-01-02T03:04:05Z");
        assert_eq!(updated_by.as_deref(), Some("u"));
    }

    #[test]
    fn v003_crea_cadena_y_triggers_append_only() {
        let mut conn = open_mem();
        run_migrations(&mut conn).unwrap();

        assert!(column_exists(&conn, "audit_log", "prev_hash"));
        assert!(column_exists(&conn, "audit_log", "hash"));
        assert!(trigger_exists(&conn, "entries_no_update"));
        assert!(trigger_exists(&conn, "entries_no_delete"));
        assert!(trigger_exists(&conn, "audit_log_no_update"));
        assert!(trigger_exists(&conn, "audit_log_no_delete"));

        let hash = crate::security::audit_chain::append(
            &conn,
            None,
            "test",
            None,
            Some("detalle"),
            "2026-01-01T00:00:00+00:00",
        )
        .unwrap();
        let status = crate::security::audit_chain::verify(&conn).unwrap();
        assert!(status.ok, "{:?}", status);
        assert_eq!(status.count, 1);
        assert_eq!(status.head, hash);

        // Append-only: el UPDATE de auditoría falla.
        let err = conn
            .execute("UPDATE audit_log SET detail = 'alterado'", [])
            .unwrap_err();
        assert!(err.to_string().contains("append-only"), "err: {}", err);

        // Entries: bloquear columnas clínicas, permitir solo is_synced.
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES ('u', 'u', 'h', 'profesional', 't')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO entities (id, entity_type, created_by_user_id, enc_data_blob, created_at)
             VALUES (1, 'patient', 'u', x'00', 't')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO entries
                (id, category, subject_id, author_id, title, status, timestamp,
                 payload, signature, created_at)
             VALUES ('e1', 'SOAP_NOTE', 1, 'u', 't', 'ACTIVE', 't', x'00', 's', 't')",
            [],
        )
        .unwrap();
        let err = conn
            .execute("UPDATE entries SET title = 'alterado' WHERE id = 'e1'", [])
            .unwrap_err();
        assert!(err.to_string().contains("append-only"), "err: {}", err);
        conn.execute("UPDATE entries SET is_synced = 1 WHERE id = 'e1'", [])
            .expect("is_synced debe poder actualizarse para el sync");
    }

    #[test]
    fn migration_versions_are_contiguous() {
        // El runner usa `MIGRATIONS.len()` como última versión y el guard de
        // downgrade compara `user_version > latest`. Un hueco (ej. v001, v003)
        // haría que una DB en v003 se rechace como "más nueva".
        for (index, migration) in MIGRATIONS.iter().enumerate() {
            assert_eq!(
                migration.version,
                index as u32 + 1,
                "versión no contigua: {}",
                migration.description
            );
        }
    }

    #[test]
    fn v002_creates_module_registry_tables() {
        let mut conn = open_mem();
        run_migrations(&mut conn).unwrap();

        assert_eq!(user_version(&conn), MIGRATIONS.len() as u32);
        assert!(table_exists(&conn, "modules"));
        assert!(table_exists(&conn, "module_access"));
    }

    #[test]
    fn test_fresh_db_migrates_to_latest() {
        let mut conn = open_mem();
        assert_eq!(user_version(&conn), 0);

        let v = run_migrations(&mut conn).unwrap();
        assert_eq!(v, MIGRATIONS.len() as u32);
        assert_eq!(user_version(&conn), MIGRATIONS.len() as u32);

        // Las tablas del baseline existen
        assert!(table_exists(&conn, "users"));
        assert!(table_exists(&conn, "entries"));
        assert!(table_exists(&conn, "signing_keys"));
        assert!(table_exists(&conn, "audit_log"));
    }

    #[test]
    fn test_rerun_is_noop_and_preserves_data() {
        let mut conn = open_mem();
        run_migrations(&mut conn).unwrap();

        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at)
             VALUES ('u1', 'admin', 'hash', 'administrador', '2026-01-01')",
            [],
        )
        .unwrap();

        // Segunda pasada: no debe fallar ni borrar datos
        let v = run_migrations(&mut conn).unwrap();
        assert_eq!(v, MIGRATIONS.len() as u32);

        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn test_legacy_dev_db_without_version_migrates_idempotently() {
        // Simula una DB de desarrollo creada ANTES del harness:
        // tablas presentes pero user_version = 0.
        let mut conn = open_mem();
        conn.execute(
            "CREATE TABLE users (
                id TEXT PRIMARY KEY, username TEXT UNIQUE NOT NULL,
                password_hash TEXT NOT NULL,
                role TEXT CHECK(role IN ('administrador','asistente','medico','enfermeria','paciente')) NOT NULL,
                entity_id INTEGER, created_at TEXT NOT NULL,
                is_active INTEGER NOT NULL DEFAULT 1 CHECK(is_active IN (0,1)),
                last_login_at TEXT
            )",
            [],
        )
        .unwrap();

        let v = run_migrations(&mut conn).unwrap();
        assert_eq!(v, MIGRATIONS.len() as u32);
        assert!(table_exists(&conn, "entries"));
    }

    #[test]
    fn test_downgrade_rejected() {
        let mut conn = open_mem();
        run_migrations(&mut conn).unwrap();

        conn.execute_batch("PRAGMA user_version = 999").unwrap();

        let err = run_migrations(&mut conn).unwrap_err();
        assert!(err.contains("más nueva"), "error inesperado: {}", err);
        // La versión futura no se tocó
        assert_eq!(user_version(&conn), 999);
    }

    #[test]
    fn test_failed_migration_rolls_back() {
        fn up_ok(_conn: &Connection) -> Result<(), String> {
            Ok(())
        }
        fn up_fail(conn: &Connection) -> Result<(), String> {
            conn.execute_batch("CREATE TABLE temp_t (id INTEGER)")
                .map_err(|e| e.to_string())?;
            Err("boom".to_string())
        }

        let failing = [
            Migration {
                version: 1,
                description: "ok",
                up: up_ok,
            },
            Migration {
                version: 2,
                description: "falla a mitad",
                up: up_fail,
            },
        ];

        let mut conn = open_mem();
        let err = run_migrations_with(&mut conn, &failing).unwrap_err();
        assert!(err.contains("boom"), "error inesperado: {}", err);
        assert!(err.contains("revertida"), "debe indicar rollback: {}", err);

        // v1 quedó aplicada, v2 no (y su DDL intermedio se revirtió)
        assert_eq!(user_version(&conn), 1);
        assert!(!table_exists(&conn, "temp_t"));
    }
}
