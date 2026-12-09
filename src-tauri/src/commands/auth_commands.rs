use crate::error::{
    CommandError, ERR_LOGIN_THROTTLED, ERR_NO_ACTIVE_ADMIN, ERR_PASSWORD_SAME_AS_CURRENT,
    ERR_PASSWORD_TOO_SHORT, ERR_REGISTRATION_CLOSED, ERR_SEED_ALREADY_CONFIGURED, ERR_SEED_EMPTY,
    ERR_SEED_INVALID, ERR_SEED_NOT_CONFIGURED, ERR_STORAGE_PATH, ERR_USERNAME_EMPTY,
    ERR_USERNAME_TAKEN, ERR_USER_DISABLED, ERR_USER_NOT_FOUND, ERR_VAULT_LOCKED,
    ERR_WRONG_PASSWORD,
};
use crate::security::data_key;
use crate::security::throttle::{LoginThrottle, ThrottleStatus};
use crate::security::vault;
use crate::security::{auth, seed};
use crate::types::{
    CryptoState, DataKey, DbState, LoginThrottleState, SessionState, SessionUser, StepUpState,
};
use std::time::Instant;
use tauri::{Manager, State};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(serde::Deserialize)]
pub struct RegisterInput {
    pub username: String,
    // Zeroizing<String>: la contraseña se pone a cero al dropearse en vez de
    // quedar como bytes residuales en el heap (feature `serde` de zeroize).
    pub password_plain: Zeroizing<String>,
}

#[derive(serde::Deserialize)]
pub struct LoginInput {
    pub username: String,
    pub password_plain: Zeroizing<String>,
}

#[derive(serde::Serialize, Debug)]
pub struct AuthResponse {
    pub user_id: String,
    pub username: String,
    pub role: String,
}

/// Alta pública SOLO en bootstrap: crea el primer usuario de la instalación
/// y siempre con rol `administrador`. A partir de ahí, las altas las hace el
/// administrador desde su panel (`admin_create_user`).
#[tauri::command]
pub fn register_user(
    form: RegisterInput,
    db_state: State<'_, DbState>,
) -> Result<String, CommandError> {
    // Validación server-side: el `minLength` del HTML no es una garantía.
    let username = form.username.trim();
    if username.is_empty() {
        return Err(CommandError::new(ERR_USERNAME_EMPTY));
    }
    if form.password_plain.len() < 8 {
        return Err(CommandError::new(ERR_PASSWORD_TOO_SHORT).with_param("min", "8"));
    }

    let hashed = auth::hash_password(&form.password_plain)?;
    let user_id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();

    super::with_conn(&db_state, |conn| {
        let existing: i64 = conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;

        if existing > 0 {
            return Err(CommandError::new(ERR_REGISTRATION_CLOSED));
        }

        // 1. Insertamos el PRIMER usuario como administrador
        conn.execute(
            "INSERT INTO users (id, username, password_hash, role, created_at) VALUES (?1, ?2, ?3, 'administrador', ?4);",
            rusqlite::params![&user_id, &form.username, &hashed, &now],
        ).map_err(|e| {
            if e.to_string().contains("UNIQUE") {
                CommandError::new(ERR_USERNAME_TAKEN)
            } else {
                CommandError::internal(format!("Error al registrar usuario: {}", e))
            }
        })?;

        // 2. Insertamos un perfil profesional VACÍO (sin llaves todavía)
        conn.execute(
            "INSERT INTO professional_profiles (user_id, full_name_ciphertext, full_name_nonce, specialty_ciphertext, specialty_nonce, public_key, updated_at)
             VALUES (?1, '', '', '', '', '', ?2);",
            rusqlite::params![&user_id, &now],
        ).map_err(|e| CommandError::internal(format!("Error al crear el perfil: {}", e)))?;

        println!("🌱 [Auth] Primer usuario (administrador) creado: {}", form.username);
        Ok(user_id)
    })
}

// Tauri inyecta los State; agruparlos cambiaría el contrato del invoke.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn login_user(
    form: LoginInput,
    db_state: State<'_, DbState>,
    session_state: State<'_, SessionState>,
    step_up_state: State<'_, StepUpState>,
    crypto_state: State<'_, CryptoState>,
    signing_state: State<'_, crate::types::SigningState>,
    data_key_state: State<'_, DataKey>,
    throttle_state: State<'_, LoginThrottleState>,
) -> Result<AuthResponse, CommandError> {
    // Un login nuevo empieza de cero: no hereda sesión, llaves ni step-up
    // de un acceso anterior (aunque el frontend no haya bloqueado antes).
    *session_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = None;
    *crypto_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = None;
    *signing_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = None;
    *data_key_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = None;
    super::clear_step_up(&step_up_state)?;

    let key = LoginThrottle::key(&form.username);
    let now = Instant::now();
    {
        let mut throttle = throttle_state
            .0
            .lock()
            .map_err(|_| CommandError::internal("Lock poisoned"))?;
        if let ThrottleStatus::Blocked { retry_after } = throttle.check(&key, now) {
            return Err(CommandError::new(ERR_LOGIN_THROTTLED)
                .with_param("retry_after", retry_after.as_secs().max(1).to_string()));
        }
    }

    let username = form.username.clone();

    super::with_conn(&db_state, |conn| {
        // Se extraen las columnas y se cierra el statement antes de escribir
        // auditoría en la misma conexión.
        let user: Option<(String, String, String, i64)> = {
            let mut stmt = conn
                .prepare("SELECT id, password_hash, role, is_active FROM users WHERE username = ?1;")
                .map_err(|e| e.to_string())?;
            let mut rows = stmt.query([&username]).map_err(|e| e.to_string())?;
            match rows.next().map_err(|e| e.to_string())? {
                Some(row) => Some((
                    row.get(0).map_err(|e| e.to_string())?,
                    row.get(1).map_err(|e| e.to_string())?,
                    row.get(2).map_err(|e| e.to_string())?,
                    row.get(3).map_err(|e| e.to_string())?,
                )),
                None => None,
            }
        };

        let Some((user_id, hash_guardado, role, is_active)) = user else {
            record_login_failure(
                conn,
                &throttle_state,
                &key,
                &username,
                None,
                "user_not_found",
                now,
            )?;
            return Err(CommandError::new(ERR_USER_NOT_FOUND));
        };

        if is_active == 0 {
            record_login_failure(
                conn,
                &throttle_state,
                &key,
                &username,
                Some(&user_id),
                "disabled",
                now,
            )?;
            return Err(CommandError::new(ERR_USER_DISABLED));
        }

        let is_valid = auth::verify_password(&form.password_plain, &hash_guardado)?;
        if !is_valid {
            record_login_failure(
                conn,
                &throttle_state,
                &key,
                &username,
                Some(&user_id),
                "wrong_password",
                now,
            )?;
            return Err(CommandError::new(ERR_WRONG_PASSWORD));
        }

        let login_at = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE users SET last_login_at = ?1 WHERE id = ?2;",
            rusqlite::params![&login_at, &user_id],
        )
        .map_err(|e| e.to_string())?;

        {
            let mut throttle = throttle_state
                .0
                .lock()
                .map_err(|_| CommandError::internal("Lock poisoned"))?;
            throttle.record_success(&key);
        }
        super::record_audit(
            conn,
            &user_id,
            "login_success",
            None,
            &audit_detail(&username, None),
        )?;

        println!("🔓 [Auth] Login exitoso para el usuario: {}", username);

        // Registrar la sesión activa (los commands de administración
        // verifican el rol desde este estado, no desde el frontend).
        *session_state.0.lock().map_err(|_| "Lock poisoned")? = Some(SessionUser {
            user_id: user_id.clone(),
            username: username.clone(),
            role: role.clone(),
        });

        Ok(AuthResponse {
            user_id,
            username,
            role,
        })
    })
}

fn record_login_failure(
    conn: &rusqlite::Connection,
    throttle_state: &State<'_, LoginThrottleState>,
    key: &str,
    username: &str,
    target_user_id: Option<&str>,
    reason: &str,
    now: Instant,
) -> Result<(), CommandError> {
    let blocked = {
        let mut throttle = throttle_state
            .0
            .lock()
            .map_err(|_| CommandError::internal("Lock poisoned"))?;
        throttle.record_failure(key, now)
    };

    let detail = audit_detail(username, Some(reason));
    super::record_audit_anon(conn, "login_failed", target_user_id, &detail)?;

    if let Some(delay) = blocked {
        super::record_audit_anon(
            conn,
            "login_throttled",
            target_user_id,
            &format!("{} retry_after={}s", detail, delay.as_secs()),
        )?;
    }
    Ok(())
}

/// Metadata de auditoría: username acotado + motivo. Nunca la contraseña.
fn audit_detail(username: &str, reason: Option<&str>) -> String {
    let username: String = username.trim().chars().take(128).collect();
    match reason {
        Some(reason) => format!("username={} reason={}", username, reason),
        None => format!("username={}", username),
    }
}

/// Re-verifica la contraseña del usuario de la sesión y, si es correcta,
/// habilita por 2 minutos las acciones críticas (reset/rotación/restore).
#[tauri::command]
pub fn verify_current_password(
    password: Zeroizing<String>,
    session_state: State<'_, SessionState>,
    step_up_state: State<'_, StepUpState>,
    db_state: State<'_, DbState>,
) -> Result<bool, CommandError> {
    let session = super::require_session(&session_state)?;

    let is_valid = super::with_conn(&db_state, |conn| {
        let (hash, is_active): (String, i64) = conn
            .query_row(
                "SELECT password_hash, is_active FROM users WHERE id = ?1",
                rusqlite::params![&session.user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| format!("Usuario no encontrado: {}", e))?;
        if is_active == 0 {
            return Err(CommandError::new(ERR_USER_DISABLED));
        }
        Ok(auth::verify_password(&password, &hash)?)
    })?;

    if is_valid {
        super::grant_step_up(&step_up_state)?;
    }
    Ok(is_valid)
}

/// Desbloquea la bóveda: inyecta master + llave de firma en RAM y, **solo
/// para staff**, la DATA_KEY de la clínica.
///
/// Rol `paciente`: **ausencia estructural de DataKey** — no se llama a
/// `resolve_data_key` (no necesita seed ni wrap) y `professional_profiles`
/// no se toca (el paciente no es staff). Sin DataKey en RAM, todo command
/// clínico falla por arquitectura, no por ACL (teleconsulta §4).
#[tauri::command]
pub fn unlock_vault(
    password: Zeroizing<String>,
    seed_phrase: Option<Zeroizing<String>>,
    app_handle: tauri::AppHandle,
    session_state: State<'_, SessionState>,
    db_state: State<'_, crate::types::DbState>,
    crypto_state: State<'_, CryptoState>,
    signing_state: State<'_, crate::types::SigningState>,
    data_key_state: State<'_, DataKey>,
) -> Result<bool, CommandError> {
    // Identidad desde la sesión creada por `login_user`: el frontend no
    // elige qué bóveda abrir (ni puede inventar un user_id).
    let user_id = super::require_session(&session_state)?.user_id;

    // El unlock pertenece a la sesión nueva: las llaves viejas no deben
    // sobrevivir aunque el desbloqueo falle (ej. SEED_REQUIRED).
    *crypto_state.0.lock().map_err(|_| CommandError::internal("Lock poisoned"))? = None;
    *signing_state.0.lock().map_err(|_| CommandError::internal("Lock poisoned"))? = None;
    *data_key_state.0.lock().map_err(|_| CommandError::internal("Lock poisoned"))? = None;

    let app_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|_| CommandError::new(ERR_STORAGE_PATH))?;

    let (master_key, private_signing_key, data_key_opt) = super::with_conn(
        &db_state,
        |conn| {
            unlock_vault_core(
                app_dir,
                &user_id,
                &password,
                seed_phrase.as_deref().map(|s| s.as_str()),
                conn,
            )
        },
    )?;

    // Inyectar llaves en RAM solo si TODO tuvo éxito
    let mut key_guard = crypto_state.0.lock().unwrap();
    *key_guard = Some(master_key);

    let mut sign_guard = signing_state.0.lock().unwrap();
    *sign_guard = Some(private_signing_key);

    let mut dk_guard = data_key_state.0.lock().unwrap();
    *dk_guard = data_key_opt;

    println!("🔐 [Core] Bóveda desbloqueada. Llaves inyectadas en RAM.");
    Ok(true)
}

/// Lógica de desbloqueo sin estados de Tauri (testable con tempdir + conn).
/// Devuelve `(master, llave de firma, data_key opcional)`.
type UnlockedKeys = (
    Zeroizing<[u8; 32]>,
    Zeroizing<[u8; 32]>,
    Option<Zeroizing<[u8; 32]>>,
);

fn unlock_vault_core(
    app_dir: std::path::PathBuf,
    user_id: &str,
    password: &str,
    seed_phrase: Option<&str>,
    conn: &rusqlite::Connection,
) -> Result<UnlockedKeys, CommandError> {
    // Cuenta válida ANTES de tocar el vault: evita crear un vault para un
    // usuario inexistente o desactivado. `login_user` ya lo verifica, pero
    // `unlock_vault` es una superficie aparte y debe fallar cerrada.
    let (role, is_active): (String, i64) = conn
        .query_row(
            "SELECT role, is_active FROM users WHERE id = ?1",
            rusqlite::params![user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("Usuario no encontrado: {}", e))?;
    if is_active == 0 {
        return Err(CommandError::new(ERR_USER_DISABLED));
    }

    // El vault devuelve: llave maestra, llave privada de firma y pública opcional
    // (la pública solo viene en `Some` cuando el vault se crea en ESTA llamada).
    let (master_key, private_signing_key, public_key_opt) =
        vault::unlock_user_vault(app_dir.clone(), user_id, password)?;

    let public_key_hex = match public_key_opt {
        Some(pk) => pk,
        None => crate::security::crypto::public_key_from_private(&private_signing_key),
    };

    // 1. Sincronizar la llave pública en DB ANTES de resolve_data_key.
    //    Si el primer intento falla con SEED_REQUIRED, el vault ya quedó creado
    //    y el reintento (con seed) no recibiría `Some(...)` → la pública quedaría
    //    vacía y TODAS las firmas de ese usuario verificarían como false.
    //    `paciente`: sin fila de perfil — no es staff, no se toca.
    if role != "paciente" {
        conn.execute(
            "UPDATE professional_profiles SET public_key = ?1, updated_at = ?2 WHERE user_id = ?3;",
            rusqlite::params![&public_key_hex, &chrono::Utc::now().to_rfc3339(), user_id],
        )
        .map_err(|e| format!("Error al guardar llave pública: {}", e))?;
    }

    // Histórico de claves de firma: si esta es una clave nueva (reset de
    // contraseña, rotación), cerrar la vigente y abrir la nueva. Así las
    // entries firmadas antes siguen verificándose contra su clave de época.
    // Aplica a todos los roles: la identidad de firma es de la cuenta.
    let current: Option<String> = conn
        .query_row(
            "SELECT public_key FROM signing_keys WHERE user_id = ?1 AND valid_to IS NULL",
            rusqlite::params![user_id],
            |r| r.get(0),
        )
        .ok();

    let now = chrono::Utc::now().to_rfc3339();
    match current {
        None => {
            conn.execute(
                "INSERT INTO signing_keys (user_id, public_key, valid_from) VALUES (?1, ?2, ?3);",
                rusqlite::params![user_id, &public_key_hex, &now],
            )
            .map_err(|e| format!("Error registrando clave de firma: {}", e))?;
        }
        Some(pk) if pk != public_key_hex => {
            conn.execute(
                "UPDATE signing_keys SET valid_to = ?1 WHERE user_id = ?2 AND valid_to IS NULL;",
                rusqlite::params![&now, user_id],
            )
            .map_err(|e| format!("Error cerrando clave de firma: {}", e))?;
            conn.execute(
                "INSERT INTO signing_keys (user_id, public_key, valid_from) VALUES (?1, ?2, ?3);",
                rusqlite::params![user_id, &public_key_hex, &now],
            )
            .map_err(|e| format!("Error registrando clave de firma: {}", e))?;
            println!("🔄 [Auth] Rotación de llave de firma registrada para: {}", user_id);
        }
        _ => {}
    }
    println!("🔑 [Core] Llave pública sincronizada en DB para: {}", user_id);

    // 2. Data key de la clínica — solo staff:
    //    - Fast path: wrap personal .data_key.{user_id}
    //    - Bootstrap: seed + .data_key.master (nuevos usuarios / recovery)
    //    - Legacy: migración de .data_key hex en claro
    //    Puede fallar con SEED_REQUIRED → el caller no inyecta nada en RAM.
    //    Paciente: no se llama — queda sin DataKey en RAM (por diseño).
    let data_key_opt = if role == "paciente" {
        None
    } else {
        Some(
            data_key::resolve_data_key(&app_dir, user_id, &master_key, seed_phrase).map_err(
                |e| {
                    // Marcador de contrato con el frontend: pedir la frase semilla.
                    if CommandError::is_seed_required(&e) {
                        CommandError::new(data_key::SEED_REQUIRED)
                    } else {
                        CommandError::from(e)
                    }
                },
            )?,
        )
    };

    Ok((master_key, private_signing_key, data_key_opt))
}

/// Cambia la contraseña del usuario. El `user_id` se deriva de la sesión
/// (nunca del frontend).
///
/// Orden de persistencia (falla más probable primero → fs antes que sqlite;
/// verificación completa antes de la primera escritura):
/// 1. Vault: verifica contraseña actual y re-cifra (vault.rs).
/// 2. Staff: re-envuelve `.data_key.{user_id}` con la nueva master (requiere
///    data_key en RAM; si falla, el wrap huérfano se recupera con seed).
///    Paciente: **no tiene DataKey ni wrap** — se saltea (ausencia estructural).
/// 3. Actualiza `users.password_hash` en DB.
/// 4. Actualiza la master en RAM (la llave de firma no cambia: mismo keypair).
///
/// No toca `.data_key.master` (deriva de la seed, independiente de la contraseña).
// Tauri inyecta los State; agruparlos cambiaría el contrato del invoke.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn change_password(
    current_password: Zeroizing<String>,
    new_password: Zeroizing<String>,
    app_handle: tauri::AppHandle,
    session_state: State<'_, SessionState>,
    step_up_state: State<'_, StepUpState>,
    db_state: State<'_, DbState>,
    crypto_state: State<'_, CryptoState>,
    data_key_state: State<'_, DataKey>,
) -> Result<(), CommandError> {
    if new_password.len() < 8 {
        return Err(CommandError::new(ERR_PASSWORD_TOO_SHORT).with_param("min", "8"));
    }
    if new_password == current_password {
        return Err(CommandError::new(ERR_PASSWORD_SAME_AS_CURRENT));
    }

    // Identidad desde la sesión: el user_id nunca se confía en el frontend.
    let user_id = super::require_session(&session_state)?.user_id;

    let app_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|_| CommandError::new(ERR_STORAGE_PATH))?;

    // Data_key de RAM sin exigirla: el rol decide si es obligatoria
    // (staff) o se ignora (paciente — no existe por diseño).
    let data_key_ram: Option<Zeroizing<[u8; 32]>> = {
        let guard = data_key_state.0.lock().map_err(|_| "Lock poisoned")?;
        guard.as_ref().map(|k| k.clone())
    };

    let new_master = super::with_conn(&db_state, |conn| {
        change_password_core(
            app_dir,
            &user_id,
            &current_password,
            &new_password,
            data_key_ram,
            conn,
        )
    })?;

    // Actualizar master en RAM (sesión sigue abierta)
    let mut key_guard = crypto_state.0.lock().map_err(|_| "Lock poisoned")?;
    *key_guard = Some(new_master);

    // La contraseña cambió: cualquier step-up concedido con la anterior
    // deja de ser válido.
    super::clear_step_up(&step_up_state)?;

    println!("🔑 [Auth] Contraseña cambiada para: {}", user_id);
    Ok(())
}

/// Lógica de cambio de contraseña sin estados de Tauri (testable con
/// tempdir + conn). Devuelve la nueva master para que la inyección en RAM
/// la haga el caller.
fn change_password_core(
    app_dir: std::path::PathBuf,
    user_id: &str,
    current_password: &str,
    new_password: &str,
    data_key_ram: Option<Zeroizing<[u8; 32]>>,
    conn: &rusqlite::Connection,
) -> Result<Zeroizing<[u8; 32]>, CommandError> {
    let role: String = conn
        .query_row(
            "SELECT role FROM users WHERE id = ?1",
            rusqlite::params![user_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("Usuario no encontrado: {}", e))?;

    // 1. Staff: data_key en RAM ANTES de tocar disco — sin ella no se puede
    //    re-envolver el wrap personal. Paciente: no tiene wrap que re-envolver.
    let data_key = if role == "paciente" {
        None
    } else {
        Some(data_key_ram.ok_or_else(|| CommandError::new(ERR_VAULT_LOCKED))?)
    };

    // 2. Verifica contraseña actual + re-cifra vault → nueva master
    let new_master =
        vault::change_vault_password(app_dir.clone(), user_id, current_password, new_password)?;

    // 3. Re-envolver data_key con la nueva master (cura el fast path)
    if let Some(dk) = &data_key {
        data_key::save_user_wrap(&app_dir, user_id, dk, &new_master)?;
    }

    // 4. Actualizar hash de login en DB
    let hashed = auth::hash_password(new_password)?;
    conn.execute(
        "UPDATE users SET password_hash = ?1 WHERE id = ?2;",
        rusqlite::params![&hashed, user_id],
    )
    .map_err(|e| format!("Error actualizando contraseña en DB: {}", e))?;

    Ok(new_master)
}

#[tauri::command]
pub fn lock_vault(
    crypto_state: State<'_, CryptoState>,
    signing_state: State<'_, crate::types::SigningState>,
    data_key_state: State<'_, DataKey>,
    session_state: State<'_, SessionState>,
    step_up_state: State<'_, StepUpState>,
) -> Result<(), CommandError> {
    // Limpiamos la llave de cifrado
    let mut crypto_guard = crypto_state.0.lock().unwrap();
    *crypto_guard = None;

    // Limpiamos la llave de firma
    let mut sign_guard = signing_state.0.lock().unwrap();
    *sign_guard = None;

    // Limpiamos la data_key (datos médicos)
    let mut dk_guard = data_key_state.0.lock().unwrap();
    *dk_guard = None;

    // Limpiamos la sesión activa
    let mut session_guard = session_state.0.lock().map_err(|_| "Lock poisoned")?;
    *session_guard = None;

    // Si quedó una frase generada sin confirmar en el flujo de setup, se
    // borra al cerrar la bóveda.
    let _ = seed::clear_seed_phrase();
    super::clear_step_up(&step_up_state)?;

    println!("🔒 [Core] Bóveda bloqueada. Llaves borradas de la RAM.");
    Ok(())
}

/// Envuelve la data_key actual en memoria con la seed-derived key
/// y persiste `.data_key.master` para bootstrap/recovery.
/// Se llama desde SeedPhraseSetup después de verificar la frase.
#[tauri::command]
pub fn setup_seed_master_wrap(
    phrase: Zeroizing<String>,
    app_handle: tauri::AppHandle,
    session_state: State<'_, SessionState>,
    data_key_state: State<'_, DataKey>,
) -> Result<(), CommandError> {
    // Solo el administrador configura la recuperación de la instalación.
    super::require_admin(&session_state)?;

    let app_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|_| CommandError::new(ERR_STORAGE_PATH))?;

    let dk_guard = data_key_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))?;
    let data_key = dk_guard
        .as_ref()
        .cloned()
        .ok_or_else(|| CommandError::new(ERR_VAULT_LOCKED))?;

    setup_seed_master_wrap_core(&app_dir, &phrase, &data_key)?;
    println!("🌱 [Seed] Master wrap creado (.data_key.master)");
    Ok(())
}

/// Setup inicial de la seed. No sobrescribe un master wrap existente (para
/// cambiarla hay que usar la rotación explícita del administrador) y exige
/// que la frase sea la que se generó y verificó en esta sesión.
fn setup_seed_master_wrap_core(
    app_dir: &std::path::Path,
    phrase: &str,
    data_key: &[u8; 32],
) -> Result<(), CommandError> {
    if data_key::master_wrap_exists(app_dir) {
        return Err(CommandError::new(ERR_SEED_ALREADY_CONFIGURED));
    }
    match seed::verify_seed_phrase(phrase) {
        Ok(true) => {}
        _ => return Err(CommandError::new(ERR_SEED_INVALID)),
    }

    data_key::save_master_wrap(app_dir, data_key, phrase)?;
    seed::clear_seed_phrase()?;
    Ok(())
}

#[tauri::command]
pub fn is_vault_unlocked(crypto_state: State<'_, CryptoState>) -> bool {
    crypto_state.0.lock().map(|g| g.is_some()).unwrap_or(false)
}

// =======================================================================
// RECOVERY BREAK-GLASS CON FRASE SEMILLA
// =======================================================================

/// Resultado de un recovery exitoso: credenciales para abrir la sesión
/// completa (vault, firma y data_key) sin pasar por login/contraseña previa.
pub struct RecoveryOutcome {
    pub user_id: String,
    pub username: String,
    pub role: String,
    pub master_key: Zeroizing<[u8; 32]>,
    pub private_signing_key: Zeroizing<[u8; 32]>,
    pub data_key: Zeroizing<[u8; 32]>,
}

/// Restablece la contraseña del administrador (sin conocer la previa)
/// demostrando posesión de la frase semilla.
///
/// Orden:
/// 1. Verifica la frase contra `.data_key.master` (proof-of-possession:
///    el mismo unwrap que usa el recovery de datos — frase incorrecta no
///    distingue entre "palabras inválidas" y "frase equivocada").
/// 2. Toma el administrador activo más antiguo de la instalación.
/// 3. Regenera el vault (keypair de firma nuevo) con la contraseña nueva.
/// 4. Actualiza `password_hash` + `last_login_at`.
/// 5. Rota `signing_keys` y la pública del perfil (las firmas históricas
///    quedan verificables contra la clave de época).
/// 6. Re-envuelve el wrap personal con la master nueva (fast path).
/// 7. Registra la acción en `audit_log`.
///
/// La data_key NO cambia: el restore de seguridad es exactamente la misma
/// que ya estaba envuelta en el master wrap.
pub fn seed_recovery_core(
    app_dir: &std::path::Path,
    conn: &rusqlite::Connection,
    seed_phrase: &str,
    new_password: &str,
) -> Result<RecoveryOutcome, CommandError> {
    if new_password.len() < 8 {
        return Err(CommandError::new(ERR_PASSWORD_TOO_SHORT).with_param("min", "8"));
    }
    let phrase = seed_phrase.trim();
    if phrase.is_empty() {
        return Err(CommandError::new(ERR_SEED_EMPTY));
    }

    // 1. Proof-of-possession de la frase contra el master wrap
    let master_path = app_dir.join(".data_key.master");
    if !master_path.exists() {
        return Err(CommandError::new(ERR_SEED_NOT_CONFIGURED));
    }
    let blob = std::fs::read(&master_path)
        .map_err(|e| CommandError::internal(format!("No se pudo leer el master wrap: {}", e)))?;
    let data_key = {
        let seed_key = seed::derive_key_from_seed(phrase)
            .map_err(|_| CommandError::new(ERR_SEED_INVALID))?;
        data_key::unwrap_key(&blob, &seed_key)
            .map_err(|_| CommandError::new(ERR_SEED_INVALID))?
    };

    // 2. Administrador activo más antiguo (el de bootstrap)
    let (admin_id, admin_username): (String, String) = conn
        .query_row(
            "SELECT id, username FROM users
             WHERE role = 'administrador' AND is_active = 1
             ORDER BY created_at ASC LIMIT 1;",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| CommandError::new(ERR_NO_ACTIVE_ADMIN))?;

    // 3. Vault regenerado (keypair nuevo) con la contraseña nueva
    let (new_master, new_priv, new_pub) =
        vault::reset_user_vault(app_dir.to_path_buf(), &admin_id, new_password)?;

    // 4. password_hash + last_login_at
    let hashed = auth::hash_password(new_password)?;
    conn.execute(
        "UPDATE users SET password_hash = ?1, last_login_at = ?2 WHERE id = ?3;",
        rusqlite::params![&hashed, &chrono::Utc::now().to_rfc3339(), &admin_id],
    )
    .map_err(|e| format!("Error actualizando contraseña: {}", e))?;

    // 5. Rotación en signing_keys + pública del perfil
    let current: Option<String> = conn
        .query_row(
            "SELECT public_key FROM signing_keys WHERE user_id = ?1 AND valid_to IS NULL",
            rusqlite::params![&admin_id],
            |r| r.get(0),
        )
        .ok();
    let now = chrono::Utc::now().to_rfc3339();
    match current {
        None => {
            conn.execute(
                "INSERT INTO signing_keys (user_id, public_key, valid_from) VALUES (?1, ?2, ?3);",
                rusqlite::params![&admin_id, &new_pub, &now],
            )
            .map_err(|e| format!("Error registrando clave de firma: {}", e))?;
        }
        Some(pk) if pk != new_pub => {
            conn.execute(
                "UPDATE signing_keys SET valid_to = ?1 WHERE user_id = ?2 AND valid_to IS NULL;",
                rusqlite::params![&now, &admin_id],
            )
            .map_err(|e| format!("Error cerrando clave de firma: {}", e))?;
            conn.execute(
                "INSERT INTO signing_keys (user_id, public_key, valid_from) VALUES (?1, ?2, ?3);",
                rusqlite::params![&admin_id, &new_pub, &now],
            )
            .map_err(|e| format!("Error registrando clave de firma: {}", e))?;
        }
        _ => {}
    }
    conn.execute(
        "UPDATE professional_profiles SET public_key = ?1, updated_at = ?2 WHERE user_id = ?3;",
        rusqlite::params![&new_pub, &now, &admin_id],
    )
    .map_err(|e| format!("Error guardando llave pública: {}", e))?;

    // 6. Fast path: wrap personal con la master nueva (ya no hace falta seed)
    data_key::save_user_wrap(app_dir, &admin_id, &data_key, &new_master)?;

    // 7. Auditoría (actor y objetivo: el propio administrador)
    super::record_audit(
        conn,
        &admin_id,
        "seed_recovery",
        Some(&admin_id),
        "Contraseña restablecida con frase semilla (break-glass)",
    )?;

    println!(
        "🚨 [Auth] Recovery con semilla ejecutado para el administrador: {}",
        admin_username
    );

    Ok(RecoveryOutcome {
        user_id: admin_id,
        username: admin_username,
        role: "administrador".to_string(),
        master_key: new_master,
        private_signing_key: new_priv,
        data_key,
    })
}

/// Break-glass: recupera el acceso demostrando la frase semilla y deja la
/// sesión completamente abierta (vault, firma y data_key en RAM).
#[tauri::command]
pub fn seed_recovery(
    seed_phrase: Zeroizing<String>,
    new_password: Zeroizing<String>,
    app_handle: tauri::AppHandle,
    db_state: State<'_, DbState>,
    session_state: State<'_, SessionState>,
    step_up_state: State<'_, StepUpState>,
    crypto_state: State<'_, CryptoState>,
    signing_state: State<'_, crate::types::SigningState>,
    data_key_state: State<'_, DataKey>,
) -> Result<AuthResponse, CommandError> {
    let app_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|_| CommandError::new(ERR_STORAGE_PATH))?;

    let outcome = super::with_conn(&db_state, |conn| {
        seed_recovery_core(&app_dir, conn, &seed_phrase, &new_password)
    })?;

    // Sesión nueva: sin step-up heredado.
    super::clear_step_up(&step_up_state)?;

    *session_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = Some(SessionUser {
        user_id: outcome.user_id.clone(),
        username: outcome.username.clone(),
        role: outcome.role.clone(),
    });
    *crypto_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = Some(outcome.master_key);
    *signing_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = Some(outcome.private_signing_key);
    *data_key_state
        .0
        .lock()
        .map_err(|_| CommandError::internal("Lock poisoned"))? = Some(outcome.data_key);

    Ok(AuthResponse {
        user_id: outcome.user_id,
        username: outcome.username,
        role: outcome.role,
    })
}

// =======================================================================
// TESTS
// =======================================================================

#[cfg(test)]
mod tests {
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
}
