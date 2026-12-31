# AGENTS.md

Instrucciones para agentes de código. opencode las carga automáticamente en
cada sesión de este proyecto (también las leen otros agentes — estándar
`AGENTS.md`). Mantené este archivo actualizado cuando cambien los baselines.
El "porqué" del diseño vive en `README.md` y `docs/` — acá va lo operativo.

## Verificación (antes de dar por terminado un cambio)

```bash
cd src-tauri
cargo test                    # baseline: 271 tests, 0 fallas (1 ignored: regenerar fixture)
cargo clippy --all-targets    # baseline: 0 warnings (CI corre con -D warnings)
cd .. && npx tsc --noEmit     # baseline: sin errores
pnpm test                     # baseline: 187 tests, 0 fallas (vitest; Node >= 22.12)
pnpm version:check            # tauri.conf.json = package.json = Cargo.toml
```

- Perfiles Med/Vet: verificar también `FICHIO_PROFILE=vet cargo test`
  (mismo baseline 271) y `cargo test --no-default-features` (binario Free,
  baseline 237: sin los tests de los módulos `solicitudes`/`dictado`) —
  build.rs copia el schema del perfil a OUT_DIR; `pnpm build` /
  `pnpm build:vet:frontend` compilan cada lado del frontend. Todo esto corre
  en CI (`.github/workflows/ci.yml`).
- **Linux + módulo dictado (`cpal`)**: compilar requiere `libasound2-dev`
  (`pkg-config` + headers de ALSA); la CI ya lo instala. Los modelos de
  tinyasr (~32 MiB) no se commitean: `pnpm fetch:dictado` los descarga y
  verifica SHA-256 en `src-tauri/resources/dictado/` (fallback de debug;
  override: `FICHIO_DICTADO_MODEL_DIR`).

- Los 3 `too_many_arguments` de `unlock_vault`, `seed_recovery` y
  `create_entry` (los `State<...>` los inyecta Tauri) llevan
  `#[allow(clippy::too_many_arguments)]` explícito. El baseline de clippy
  es **0 warnings** y la CI corre `-D warnings`: no agregar warnings nuevos.
- **NO correr `cargo fmt`**: el repo no está formateado; fmt reescribiría
  archivos que no tocaste y arruina el diff.
- Gestor de paquetes: pnpm. Backend: `cargo` desde `src-tauri/`.
  Scripts npm: `dev/build/preview/tauri` + perfiles (`build:med`,
  `build:vet`, `dev:vet`, `dev:vet:frontend`, `build:vet:frontend`) y
  `test/test:watch` (vitest). Versión: fuente única en
  `tauri.conf.json` → `pnpm version:sync` (check: `version:check`).
  **Vitest 5 requiere Node >= 22.12** (el default del repo es nvm v22;
  la CI usa node 22). El repo fija eso con `.nvmrc` + `engines` en
  `package.json`: con Node 18 jsdom 30 revienta (`ERR_REQUIRE_ESM`) y
  los tests de `dateUtils` fallan por ICU viejo.
- Tests frontend: co-located `src/**/*.test.ts`; `@tauri-apps/api/core`
  se mockea con `vi.mock`. Igual que en Rust: los tests de lógica usan
  **fixtures propios** — no acoplarlos al contenido de
  `entity_schema.json` (rompió la CI una vez); solo tests de invariantes
  estructurales.

## Estructura

- `src-tauri/` — backend Rust (Tauri 2), crate `fichio_care_lib`.
  - `src/commands/*.rs` — comandos Tauri. Un command nuevo **debe
    registrarse en `src-tauri/src/lib.rs`** (invoke_handler): si no, el
    `invoke` del frontend falla en runtime y nada lo detecta al compilar.
  - `src/core/` — capa de servicio del Core (`docs/core-api.md`):
    `core::api` (funciones puras, sin Tauri) + `core::dto` + `core::module`
    (contrato) + `core::host` (`PluginHost`). Prerequisite de los módulos.
  - `src/modules/` — módulos compilados (Ruta 1). `solicitudes/` es el primer
    módulo: feature `module-solicitudes` (default on; `--no-default-features`
    produce el binario Free sin el módulo, paywall build-time).
  - `src/error.rs` — `CommandError { code, params }` y catálogo de `ERR_*`.
  - `tests/fixtures/` — base congelada de la última release; los tests de
    `db::database::compat_tests` la abren con el build actual (compat
    hacia atrás). Regenerar solo a mano: `docs/release.md`.
  - `src/db/migrations/mod.rs` — catálogo de migraciones.
  - `src/export/render.rs` — render del Markdown exportado (puro, sin I/O).
  - `src/security/` — vault, crypto, seed, backup, data_key, `fs_guard`
    (permisos 0700/0600), `throttle` (login) y `audit_chain` (cadena de
    auditoría).
- `profiles/{med,vet}/` — perfiles de producto Med/Vet (un core, dos
  builds). Cada perfil: `entity_schema.json` (**fuente única** del schema
  de entities: filiación del paciente) + `branding.json` (`app_name`).
  El vet trae además `tauri.json` (overlay de `tauri.conf.json`:
  productName/identifier/título; identifier distinto → DBs separadas,
  coinstalables). Selección = datos, **cero `#[cfg]` en el Core**:
  - Rust: `FICHIO_PROFILE` (default `med`) → `build.rs` copia el schema
    a OUT_DIR (`include_str!` en `db/config_schema.rs`) y exporta
    `FICHIO_APP_NAME` (branding del export en `render.rs`).
  - Frontend: `VITE_FICHIO_PROFILE` (`.env.vet` con `vite --mode vet`) →
    `src/utils/schema.ts` importa med/vet y exporta `PATIENT_FIELDS` /
    `FLAT_PATIENT_FIELDS`; `src/utils/branding.ts` exporta `APP_NAME`.
  - Los labels del export y de la ficha EHR se derivan del schema —
    **no agregar listas hardcodeadas de campos**. Groups (`type:
    "group"`, ej. responsable): la UI los renderiza como sección, pero
    el storage guarda los subcampos **aplanados con prefijo
    `{group}_{campo}`** (ej. `responsable_nombre_completo`); los
    `required` de un grupo solo aplican si el grupo tiene algún dato
    ("nada o todo"). **No recrear una copia en `src/`**. Ojo: el watcher
    de `tauri dev` no cubre `profiles/` — tras editar un schema,
    reiniciá el dev o tocá un `.rs` para que cargo recompile.
- `src/` — React + TS. Vistas en `src/components/views/`, stores en
  `src/stores/` y hooks compartidos en `src/hooks/`.
  - `src/hooks/useModuleAvailable.ts` — disponibilidad de módulos con
    revalidación en `fichio:modules-changed` y `focus`.
  - `src/components/ui/Dialog.tsx` — modal compartido: foco contenido,
    `aria-modal`, foco inicial/restaurado, Escape y backdrop.
  - `src/utils/errors.ts` — `formatError()`: código `ERR_*` → texto (i18n-ready).
- `config/entry_templates/*.json` — labels y orden canónicos de entries.

## Reglas del proyecto

- **Core mínimo**: funcional pero mínimo — nada de features "por si acaso"
  ni placeholders en el Core. Lo no-esencial (teleconsulta, métricas, FHIR,
  terminología, OS, IA) va a **módulos** cuando haga falta. Ver
  `docs/module-contract.md` §1 (Principio Rector) para la lista
  Core/no-Core.
- **Productos Med/Vet**: un core, dos perfiles de build mínimos
  (identifier + branding + `entity_schema.json` en `profiles/`); el Core
  es agnóstico de especie. Pedidos de clientes específicos → config o
  módulo, nunca forks ni `#ifdefs` en Core (ver
  `docs/module-contract.md` §1, "Un perfil de producto").
- **Iconos de UI**: usar `lucide-react` con `currentColor` y `aria-hidden="true"`
  en los decorativos. `Tab.icon` es `ReactNode`, no un string con emoji.
  Evitar emoji en navegación/acciones: cambian según el SO y no siguen el
  tema claro/oscuro.
- **Módulos en monorepo público**: `core/` y los crates de módulo comparten
  este repo (decidido 2026-11-21). El source de los módulos es visible; el
  paywall es build-time por feature flags, no secreto del código
  (`docs/module-contract.md` §9/§14). Prerequisite: `CoreApi` (`docs/core-api.md`).
- **Mobile-aware** (futuro tras Fase 4, ver `docs/roadmap.md` §"Futuro: Mobile"):
  al usar APIs/UI de escritorio, verificar soporte mobile o dejar el
  fallback explícito. `dialog.message/ask/confirm` y `dialog.open` ✅;
  `dialog.save` + escritura en filesystem ❌ es desktop-only (Android
  devuelve `content://`), igual que `revealItemInDir` → fallback sharesheet.
  `opener.openUrl` ✅. Existe el precedente: `export_history` (Fase 3.9)
  manda solo `subject_id`, sin diálogo. Updates mobile = tiendas, nunca updater.
- **Sesión**: el `user_id` nunca se confía en lo que manda el frontend.
  Derivar con `require_session()` / `require_admin()` /
  `require_admin_or_assistant()` / `require_staff()` (definidos en
  `src-tauri/src/commands/admin_commands.rs`). `unlock_vault` **no recibe
  `user_id`**: lo toma de la sesión de `login_user`, verifica `is_active` y
  limpia las llaves previas antes de abrir la bóveda.
- **Superficie clínica**: los commands de entries/entities/export exigen
  `require_staff()` además de la DataKey. El rol `paciente` no lee ni
  escribe datos clínicos aunque la DataKey haya quedado en RAM por una
  sesión previa (defensa estructural + gate explícito).
- **Permisos de archivos**: en Unix, el directorio de datos es `0700` y los
  archivos sensibles (DB, wraps, vaults, exports) `0600`. Escribir con
  `security::fs_guard::write_private` y crear directorios con
  `ensure_private_dir`; para destinos externos elegidos por el usuario
  (respaldos) usar la variante `*_best_effort`. `harden_existing` corre en
  `init_db` para corregir instalaciones viejas. **Los exports son PHI en
  claro**: no escribir .md de pacientes con `fs::write` directo.
- **CSP**: `tauri.conf.json` define CSP estricta. No agregar scripts inline
  (el bootstrap del tema vive en `public/theme-bootstrap.js`). Al tocar el
  webview, probar el preview de solicitud (`srcdoc`), la impresión y el
  export con la consola de DevTools abierta.
- **Frase semilla**: el estado es de la instalación y se lee del backend
  (`seed_status`, que mira `.data_key.master`), no de `localStorage`.
  `generate_seed`/`verify_seed`/`setup_seed_master_wrap` son admin-only.
  El setup inicial **no sobrescribe** un master wrap existente: para
  cambiarla se usa `admin_rotate_seed`. `seed_meta.json` (word count/formato,
  sin secretos) viaja en los respaldos y está en `is_backup_candidate`; si
  agregás otro archivo junto al master wrap, actualizá esa lista.
- **Auto-lock**: `useAutoLock` (frontend) avisa 60 s antes y llama a
  `forceLockVaultNow`. Default 15 min (5–60, persistido en
  `fichio-auto-lock`). Las operaciones largas (export, backup, restore,
  diálogo nativo de guardado) se envuelven en `withAutoLockSuspended`; si
  agregás un invoke que puede tardar, hacelo también. El cierre manual usa
  `lockVaultNow` (si el backend falla, no limpia el frontend).
- **Step-up**: `admin_reset_password`, `admin_rotate_seed` y
  `restore_backup` exigen `require_step_up` (grant de 2 min que concede
  `verify_current_password`). La UI usa `StepUpDialog`, pero el gate real
  está en backend. Se limpia en login, lock, cambio de contraseña y
  recovery. Acciones críticas nuevas: sumar `step_up_state` +
  `require_step_up` + `StepUpDialog`.
- **Login**: `login_user` limpia sesión, llaves y step-up antes de
  verificar; aplica throttle en RAM (`security::throttle`: 5 fallos
  → 30 s, backoff hasta 15 min) y audita `login_success`, `login_failed` y
  `login_throttled` (los fallidos van con actor NULL). Cualquier flujo de
  login nuevo debe pasar por ese throttle y auditoría.
- **Auditoría encadenada**: `audit_log` se escribe con
  `security::audit_chain` (cadena `prev_hash`/`hash`, SHA-256 con
  longitud-prefijo). No hacer `INSERT` directo: usar `record_audit`,
  `record_audit_at` (tests con fecha fija) o `record_audit_anon`. Los
  triggers `entries_no_*`/`audit_log_no_*` son append-only; `entries` solo
  permite actualizar `is_synced`. Los tests que simulan tampering deben
  dropear el trigger a propósito (el atacante con escritura puede hacerlo;
  la firma/cadena es la que detecta).
- **Filiación**: `create_entity`/`update_entity` auditan
  `entity_created`/`entity_updated` (solo `entity_id` y **nombres** de
  campos, nunca valores). `update_entity` setea `updated_at`/`updated_by`,
  recalcula el `blind_index` si el payload trae el campo de identidad y
  mapea el UNIQUE a `ERR_DUPLICATE_PATIENT`. La normalización del documento
  (`normalize_identity_doc`) es compartida: no duplicar variantes.
- **Respaldos y cadena**: `create_backup` incluye `audit_head_hash` en el
  manifest firmado; `validate_backup` abre la DB del respaldo y verifica
  cadena + head, y el restore lo revalida tras migrar. Manifests viejos sin
  head se aceptan pero sin ancla de auditoría. Si agregás un campo al
  manifest, sumalo a `ManifestSignable` con `skip_serializing_if` para no
  romper las firmas viejas. El `-shm` de SQLite no se respalda ni se
  restaura; en manifiestos viejos se ignora (su hash cambia al abrir la DB).
- **Errores de commands**: todo `#[tauri::command]` devuelve
  `Result<_, CommandError>` (`src-tauri/src/error.rs`): el texto para el
  usuario **no viaja desde Rust**, viaja un código estable
  (`ERR_...`) + `params` para interpolar. El frontend traduce con
  `formatError()` (`src/utils/errors.ts`) — código nuevo = entrada nueva en
  el diccionario. `From<String>`/`From<&str>` convierten solo a
  `ERR_INTERNAL` (detalle técnico en `params.detail`, sin traducir), así
  que los helpers internos pueden seguir devolviendo `String`. No agregar
  `Err("texto".to_string())` en commands.
- **Auditoría**: `record_audit()` guarda solo nombres de campos y
  metadatos, **nunca valores** — los datos van cifrados en reposo y
  `audit_log` es texto plano.
- **Wrap de paciente**: `save_user_wrap()` **nunca** para un `user_id` con
  `role: 'paciente'` — el paciente no tiene wrap personal (ausencia
  estructural de la DataKey: unlock, change_password y admin_reset la
  respetan; los tests de `auth_commands`/`admin_commands` la clavan).
  `save_user_wrap` no conoce roles: **cualquier command nuevo que escriba
  wraps debe verificar el rol antes**.
- **Blind index**: `generate_blind_index(dni, &data_key)` es HMAC-SHA256
  con clave derivada de la DataKey (label `fichio/blind-index/v1`).
  **No existe `.installation_salt`** — no crearla, no sincronizarla, no
  respaldarla: un índice solo es verificable (no invertible) con la
  DataKey.
- **Migraciones**: append-only. Nunca editar una versión ya aplicada.
  Excepción en dev: podés editar `v001_baseline` solo si borrás la base
  después (una DB nueva arranca en `user_version = 0`).
- **Zeroize**: claves en `Zeroizing<...>`; deref coercion mantiene los
  call sites (`&key` → `&[u8; 32]`), usá `&mut *x` para `fill_bytes` /
  `hash_password_into`. La sección §4.7 "Límites de zeroize" de
  `docs/estrategia_encriptacion.md` es la verdad oficial: no sobrevender
  limpieza de RAM.
- **Firmas**: `signed_hash()` (en `entry_commands.rs`) es la única fuente
  de verdad del material de las entries. `SignedMaterial` tiene orden de
  campos fijo y hay que verificar cada campo de la fila (payload,
  created_at, id incluidos). El **manifest de respaldos** se firma con
  su propio material canónico (`ManifestSignable` en
  `security/backup.rs` — no reusar `signed_hash`); la verificación
  ancla la pública en el histórico local `signing_keys` vía
  `public_key_at`, **nunca** en la clave embebida en el propio
  manifest. Firma inválida = restore bloqueado; no verificable (legado
  o firmante ajeno) = solo con confirmación explícita. El **export** se
  firma aparte: Ed25519 sobre el SHA-256 del Markdown completo (con el
  footer de hash, sin el bloque de firma — el bloque declara los bytes
  que cubre) y emite `export_emitted` en `audit_log` con metadata pura.
- **Mapas serializados**: si un mapa se convierte en bytes que otro
  componente lee, compara o firma, usar BTreeMap. Ojo: hoy la firma no
  depende del orden de claves (el payload se firma como hex crudo) — el
  riesgo real es re-serialización divergente, no el nonce AES-GCM.

## Docs

- `README.md` — pitch, stack, principios, resumen de seguridad, roles,
  export, versiones (fuente del porqué; el detalle vive en `docs/`).
- `docs/estrategia_encriptacion.md` — diseño cripto por capas.
- `docs/release.md` — checklist de release, política de update manual y
  pendiente del auto-updater.
- `docs/fase4-diseno-sync.md` — diseño de sync (fase 4) y deuda pendiente.
- `docs/roadmap.md` — mapa de ruta completo (fases 1→6 + "Futuro: Mobile");
  el README solo resume.
- `docs/posicionamiento.md` — nicho y decisiones de producto: la
  instalación como única unidad (independiente / equipo 2–4 / HC personal
  del rotante = el mismo objeto), sync multi-dispositivo como único
  mecanismo nuevo, anti-creep (sin modos por nicho).
- `docs/GUIA-USUARIO/onboarding.md` — flujo de instalación (3 pasos
  deliberados: admin bootstrap → frase semilla → altas) con los commands
  de cada paso y tutoriales por perfil (independiente / equipo 2–4 /
  rotante); checklist de QA del onboarding.
- `docs/esquema-db.md` — esquema de DB (tablas, SQL de `entries`) y
  arquitectura de templates.
- `docs/module-contract.md` — **arquitectura de módulos vinculante**
  (Ruta 1: compilados + feature flags, paywall build-time, trait `Module`
  + `ModuleContext` + `module_execute`; reemplaza a
  `PLUGIN_ARCHITECTURE.md`).
- `docs/licensing.md` — **idea (no implementada)** de licencias perpetuas por
  módulo (código firmado entregado tras el pago, verificación offline, builds
  Free/Pro); no cambia la decisión vigente de `module-contract.md` §8.3.
- `docs/core-api.md` — diseño del `CoreApi` (capa de servicio angosta sobre
  la que se implementa `ModuleContext`; prerequisite de la Ruta 1; DTOs y
  proyecciones por perfil, sin tocar los commands del frontend).
- `docs/MODULES/plugin-teleconsulta-v1.md` — diseño del módulo de teleconsulta
  (v5, paciente como usuario `role: 'paciente'`; alcance: chat + pago P2;
  SOAP la escribe el profesional en el Core; DB propia del módulo).
- `docs/MODULES/module-solicitudes-v1.md` — diseño del módulo de estudios
  complementarios (templates editables por profesional en DB propia, como
  atajo opcional al dar de alta una solicitud; solicitudes imprimibles
  autocontenidas; filiación/profesional vía `ModuleContext`; resultado en la
  SOAP del Core; sin reimpresión: si hace falta se crea otra solicitud).
- `docs/MODULES/module-dictado-v1.md` — diseño del módulo de dictado por
  voz en notas SOAP (tinyasr on-device en español): **Fases 1 (backend), 2
  (UI en `EntryForm` + cancelación en auto-lock/logout) y 3 (empaquetado +
  licencias) implementadas** (`modules/dictado/`, `hooks/useDictado.ts`,
  `utils/dictado.ts`, commands/eventos `dictado_*`, feature
  `module-dictado` default on, `cpal` + modelo ~31 MiB fuera de git salvo
  `.gitkeep`, `bundle.resources`, `release.yml` Linux+Windows). Solo
  borrador editable en S/O/A/P, nunca auto-firma.
- `docs/mobile-tablet.md` — plan APK tablets Android (idea, no implementado):
  pulido UI tablet, bootstrap Tauri Android + `release.yml`, flujos
  export/backup/restore móviles (SAF/share), decisión de **excluir el
  módulo de dictado en Android** (se usa el teclado nativo) y advertencia
  de instalación standalone hasta sync (Fase 4).
- `docs/cumplimientos.md` — marco legal (Ley 26.529, Argentina): qué
  garantiza el sistema, qué queda a cargo del profesional; no es
  asesoramiento legal, revisión anual.
- `docs/i18n.md` — internacionalización **en preparación** (sin mercado
  concreto no se implementa): errores del backend como códigos estables,
  diccionarios tipados, labels del schema por locale; el texto legal nunca
  se traduce automáticamente.
