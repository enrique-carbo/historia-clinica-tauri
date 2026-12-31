# Release y actualizaciones

Notas y checklist de la versión actual: **[`releases/v0.5.0.md`](./releases/v0.5.0.md)**.

Procedimiento operativo para publicar una versión. La política de update
(al usuario final) vive en README §"Versiones y actualizaciones" — acá va
el checklist.

## Checklist de release

1. **Bump de versión** (semver) solo en la fuente única:
   `src-tauri/tauri.conf.json` → `pnpm version:sync`.
   - `major`: rompe compatibilidad de datos o de respaldos.
   - `minor`: features nuevas (incluye migraciones append-only).
   - `patch`: arreglos; idealmente sin migraciones.
2. **Verificación completa** (AGENTS.md §Verificación):
   ```bash
   cd src-tauri && cargo test && FICHIO_PROFILE=vet cargo test \
     && cargo test --no-default-features && cargo clippy --all-targets -- -D warnings
   cd .. && npx tsc --noEmit && pnpm test && pnpm version:check
   pnpm build && pnpm build:vet:frontend
   ```
   - Licencia: SPDX `AGPL-3.0-or-later` presente en `package.json` y
     `src-tauri/Cargo.toml`; `LICENSE` en la raíz.
3. **Commit** con la versión (ej. `Release v0.2.0`) y tag
   `v0.2.0`.
4. **Builds de bundle en GitHub Actions (Linux + Windows)**:
   `.github/workflows/release.yml` compila **todo** en Actions — no se
   buildean releases en la máquina local. Se dispara con tag `v*` o
   `workflow_dispatch`:
   - **Linux** (`ubuntu-24.04`): instala dependencias de Tauri/ALSA y
     herramientas de AppImage, corre `pnpm fetch:dictado` (descarga y
     verifica SHA-256 de los modelos) y compila Care (med) y Vet (vet) con
     los targets de `tauri.conf.json` → `.deb` + `.AppImage`. Cada perfil
     se copia a `dist-linux/` antes de buildear el siguiente (el bundler
     de AppImage limpia su carpeta entre runs) y se normalizan espacios a
     puntos en los nombres.
   - **Windows** (`windows-latest`): corre `pnpm fetch:dictado` y compila
     Care y Vet con `--bundles nsis` → `.exe` en `dist-windows/`, mismo
     renombre.
   - **Modelos y licencias**: `pnpm fetch:dictado` deja los modelos
     (~32 MiB) en `src-tauri/resources/dictado/`; `bundle.resources` los
     empaqueta junto a `resources/licenses/` y
     `resources/THIRD_PARTY_NOTICES.md`. El directorio tiene un `.gitkeep`
     versionado para que el build compile sin modelos en dev/CI.
   - **Artifacts**: `installers-linux` (`.deb` + `.AppImage`) e
     `installers-windows` (`.exe`). Un job `checksums` (`needs: [linux,
     windows]`) genera `SHA256SUMS` de los instaladores desktop y lo sube
     como artifact `checksums` + lo adjunta al release en tags
     (`gh release upload --clobber`). Si el release no existe todavía, crear
     el release en la web y volver a correr el workflow (o subir los
     archivos desde los artifacts).
   - **Android (Fases 2–3, `docs/mobile-tablet.md`)**: el job `android`
     compila un APK **debug** arm64 de Fichio Care (package
     `ar.com.fichio.care`, sin dictado/módulo y sin `pnpm fetch:dictado`)
     y lo sube como artifact `android-debug`. No se adjunta al release ni
     entra en `SHA256SUMS`: la firma release, Vet y la publicación quedan
     para Fase 4, **congelada por decisión 2026-12-31**. El APK debug con
     icono de Fichio, backup/restore `.zip`, export `.md` e impresión PDF
     nativa ya se validó en tablet real.
   - ⚠️ **Piso de glibc = versión del runner Linux**: `ubuntu-24.04`
     (glibc 2.39), así que los assets Linux corren en **Debian 13 /
     Ubuntu 24.04 / LMDE 7 o superiores** (y derivados recientes: Fedora,
     Arch…). En Debian 12 / LMDE 6 / Ubuntu 22.04 no arrancan — ni el
     `.deb` ni el AppImage, es el mismo binario — con
     `GLIBC_2.39 not found: fichio-care` / `libgdk-3: GLIBC_2.38 not
     found`. **Siempre declarar el mínimo en las notas de la release.**
     - Si algún día un tester necesita un piso más viejo: cambiar el job
       Linux a un contenedor **`ubuntu:22.04`** (glibc 2.35 → piso Debian
       12 / LMDE 6 / Ubuntu 22.04+). No se puede bajar más: Tauri 2 exige
       `libwebkit2gtk-4.1`, inexistente en Ubuntu 20.04 / Debian 11 —
       22.04 es la base más vieja posible.
   - med y vet son **coinstalables**: cada perfil fija su
     `mainBinaryName` (`fichio-care` / `fichio-vet`) en su config, así
     que los `.deb` no compiten por `/usr/bin` ni por los iconos.
   - Un build local de release (solo para depurar) requiere
     `libasound2-dev` + `pnpm fetch:dictado`; no forma parte del proceso
     de publicación.
5. **Smoke test del instalador en una máquina/entorno limpio**: instalar,
   abrir, login con un usuario existente (la base debe sobrevivir la
   reinstalación), crear 1 entry, exportar.
   - En la máquina de dev, el identifier comparte la base con `pnpm
     dev` — para probar "de cero" sin tocarla, corré el binario con el
     dir de datos redirigido: `XDG_DATA_HOME=/tmp/fichio-fresh <binario>`
     (Tauri respeta `XDG_DATA_HOME`; ahí arranca vacío → bootstrap del
     primer admin).
   - **Permisos y CSP**: en Linux, `stat -c '%a %n'` sobre el dir de datos
     (debe ser `700`) y sobre DB, wraps, vaults y exports (`600`). En la
     app, abrir DevTools en un build de debug y confirmar que la consola no
     muestra violaciones de CSP; probar preview/impresión de una solicitud
     y un export completo.
   - **Auto-lock y step-up**: con el bloqueo en 5 min, dejar la app sin
     actividad → aviso a los 4 min → bloqueo al minuto; confirmar que un
     export o backup en curso no se corta. Probar reset de contraseña,
     rotación de seed y restore: con contraseña incorrecta no deben
     ejecutarse; con la correcta, sí.
   - **Login**: 5 intentos fallidos → mensaje de espera (`retry_after`) y
     bloqueo; el login correcto después del bloqueo entra. En Auditoría
     deben verse `login_success`, `login_failed` y `login_throttled`.
   - **Cadena de auditoría**: el panel de Auditoría debe mostrar “Cadena
     verificada”. En una copia de la DB, dropear `audit_log_no_update`,
     alterar un `detail` y reabrir: el panel debe marcar el evento roto
     (no usar la DB real de producción).
   - **Filiación**: crear un paciente, editar un campo y confirmar que el
     encabezado muestra “Última modificación” con el usuario correcto y que
     Auditoría registra `entity_updated` con nombres de campos. Editar el
     DNI a uno existente debe mostrar el error de duplicado y no pisar la
     ficha.
   - **Android (cuando se retome Fase 4)**: instalar el APK en tablet real y
     probar login, pacientes, SOAP, export con “Guardar copia…”, backup y
     restore `.zip` vía SAF, Solicitudes → Imprimir / PDF (diálogo nativo)
     y que el icono sea el de Fichio.
6. **Restore cruzado** (lo único destructivo y lo único que ningún test
   automático cubre de punta a punta): con el build **nuevo** instalado,
   restaurar un respaldo generado por la **release anterior**
   (Admin → Respaldos → Validar → Restaurar). Verificar: la validación
   dice `verified` (o `unverifiable` si el firmante no está en esta
   instalación), la app vuelve al login, se entra con una contraseña del
   respaldo y las fichas/entries están completas. Si el respaldo fue creado
   por esta versión o posterior, también debe verificar el
   `audit_head_hash` (cadena de auditoría); un error ahí bloquea el restore.
   - Sirve también para detectar que un cambio de formato de manifest
     rompió los respaldos viejos (ver "Compatibilidad hacia atrás").
7. **Publicar**: release con instaladores + notas de versión (qué cambió
   para el usuario, si hay migración avisarlo explícitamente;
   **requisitos mínimos de SO** según el entorno de build — ver nota de
   glibc en el paso 4) + aviso de **respaldar antes de actualizar**.

## Compatibilidad hacia atrás (fixture congelado)

`src-tauri/tests/fixtures/db-v0.1.2.db` es una base **real de 0.1.2**
commiteada en el repo. Dos tests la abren con el build actual
(`src-tauri/src/db/database.rs`, `compat_tests`):

- `init_db` sobre la base vieja → `user_version == MIGRATIONS.len()` y los
  datos previos siguen legibles (users, perfil, signing_keys, entries).
- el fixture sigue declarando `user_version = 1` (guarda contra
  regenerarlo por error con un build nuevo).

**Cuándo regenerarlo**: al congelar una versión nueva, **antes** de
agregar la próxima migración, con el build de esa versión:

```bash
cd src-tauri
cargo test regenerar_fixture -- --ignored
git add tests/fixtures/db-v0.1.2.db
```

El nombre del archivo está en `include_bytes!` (`src/db/database.rs`) y en
esta sección: al congelar una versión nueva, actualizá ambos (ej.
`db-v0.2.0.db`) y borrá el fixture más viejo.

Mantener **como máximo dos** fixtures (la última versión publicada y la
anterior). Los datos del fixture son sintéticos (`admin.fixture`,
`dra.fixture`): nunca datos de pacientes reales.

> Esto no cubre el instalador ni el SO (para eso está el smoke test); cubre
> el contrato de datos: una base vieja tiene que seguir abriendo y
> migrando.

## Después del release

- Verificar `user_version` en una base real actualizada (migración
  corrió) y que un backup anterior restaure sobre la versión nueva.
- Reglas: migraciones append-only (nunca editar una versión ya
  aplicada); las claves de usuario (DataKey/seed) **nunca** rotan en un
  update.

## Pendiente: auto-updater (fase futura, solo desktop)

Cuando haya ~3+ instalaciones reales: `tauri-plugin-updater` con
artefactos firmados y `latest.json` estático por perfil
(`med/` / `vet/` — productos con endpoints separados). Clave privada en
secreto de CI + copia offline (perderla = sin updates; filtrarla =
atacante pushea binarios a todos). Primer rollout: notificar y abrir la
página de release, no auto-instalar en silencio.

**Solo desktop**: iOS/Android prohíben el auto-update fuera de sus
tiendas — en mobile el update lo gestiona Play Store / App Store (ver
`docs/roadmap.md` §"Futuro: Mobile"). El patrón unificado es "notificar + abrir
enlace" (`openUrl`), que corre en todos los targets.
