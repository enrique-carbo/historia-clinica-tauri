# 📱 APK para tablets Android — plan y decisiones

### v1 — 2026-12-31 | Fases 0–3 implementadas y validadas en tablet; frente congelado

> **Estado**: **Fases 0–3 implementadas y validadas en tablet real
> (2026-12-31)**: pulido UI tablet + botón atrás, proyecto Android Tauri 2
> versionado en `src-tauri/gen/android/`, job `android` en `release.yml`
> (APK **debug** arm64 de Fichio Care, artifact `android-debug`), flujos
> móviles de datos con SAF (backup/restore `.zip` y export `.md`), impresión
> PDF nativa en Solicitudes e icono de Fichio en el launcher.
>
> **Frente congelado (decisión 2026-12-31)**: no se agregan más features ni
> plugins nativos por ahora. Queda para **Fase 4** (cuando se retome): APK
> release firmado, Fichio Vet en Android y publicación.
>
> **Decisiones ya tomadas**:
> - **El módulo de dictado NO va en Android**: Android/tablets ya tienen
>   dictado nativo en el teclado (Gboard u OEM) dentro de los `textarea`.
>   El APK se compila **sin `module-dictado`** (sin `cpal`, sin `tinyasr`,
>   sin modelo de ~32 MiB, sin permiso `RECORD_AUDIO`).
> - El pulido de UI tablet es el primer paso y vale también para desktop.
> - Los builds de Android se suman a `.github/workflows/release.yml`.
> - **El APK v1 es standalone** (instalación independiente con
>   backup/restore/export vía SAF) hasta que exista sync; cuando exista
>   Fase 4 puede **sumarse como dispositivo de la instalación de la PC**
>   (no fusiona bases standalone; ver §7).

---

## 1. Opinión y encuadre (diagnóstico inicial, 2026-12-31)

La UI ya tenía una base responsive decente (grids `sm:`/`md:`, drawer con
`max-w-[85vw]`, `Dialog` con foco atrapado, tablas con `overflow-x-auto`,
formularios que se apilan). No hacía falta rehacer la UI: hacía falta una
**pasada tablet-first** (táctil, alturas dinámicas, botón atrás, teclado
virtual) y resolver los flujos que eran **desktop-only** (exportar a
carpeta, elegir carpeta de backup con `dialog.open`, revelar en carpeta,
imprimir con iframe). Todo eso quedó resuelto en Fases 1–3 (§8).

Recomendación de secuencia:

1. **Pulido UI/UX tablet** (bajo riesgo, mejora desktop también).
2. **Bootstrap Android + APK debug** en CI (sin dictado, sin sync).
3. **Flujos móviles de datos** (export/backup/restore compartibles/SAF).
4. **APK release firmado** + QA en tablet real + checksums.
5. Sync multi-dispositivo sigue siendo Fase 4; no se adelanta por el APK.

## 2. Alcance y decisión de producto

| En alcance (tablet v1) | Fuera de alcance |
|---|---|
| Pulido UI tablet (táctil, `dvh`, safe-area, botón atrás, modales, teclado) | Dictado por voz propio en Android (se usa el teclado nativo) |
| Proyecto Android Tauri 2 (`src-tauri/gen/android`) | iOS |
| Build APK **debug** Care en `release.yml` (artifact `android-debug`) | Release firmado y Fichio Vet en Android (Fase 4, congelado) |
| Export/backup/restore accesibles en Android (SAF) | Sync / multi-dispositivo (Fase 4) |
| Impresión PDF nativa (Solicitudes) e icono de Fichio | Teleconsulta / cámara / métricas |
| APK arm64 + QA en tablet real | Auto-updater (en mobile no existe; updates por APK/tienda) |
| Docs internas del plan/estado | Play Store como requisito (puede ser sideload o tienda) |

**Standalone vs sync (decisión cerrada)**: sin Fase 4, el APK es una
instalación independiente (igual que hoy una PC sin sync), y los flujos de
**exportar, respaldar y restaurar** vía SAF ya están implementados y
validados en tablet real (y el respaldo `.zip` móvil también se restaura en
desktop). Es útil como instalación única del consultorio; para compartir la
misma HC con la PC hay que esperar la sync de Fase 4 o intercambiar por
export/backup. La release pública estable de mobile queda para cuando se
retome la Fase 4.

## 3. Pulido UI/UX para tablet

> **Diagnóstico inicial (Fase 0)**: los hallazgos de abajo se resolvieron en
> la Fase 1 (§8). Se conservan como registro del relevamiento.

Hallazgos concretos en el código de aquel momento:

- **Táctil y tipografía**: varios controles usan `text-xs` y `px-3 py-1.5`
  (header, drawer, `Button` 40 px, `CloseButton`). En tablet apuntar a
  targets de **44–48 px** mínimos y texto más legible en listas/acciones.
- **Viewport y barras del sistema**: `DashboardLayout` usa `min-h-screen` y
  `PatientEhrView`/`Entity` usan `h-[calc(100vh-180px)]`. Pasar a
  `min-h-dvh` / `100dvh` y respetar `env(safe-area-inset-*)` para barra de
  estado/navegación y teclado virtual.
- **Botón atrás de Android**: hoy no se maneja. Debe cerrar Drawer/Dialog,
  cancelar edición/dictado (no aplica dictado en Android) o volver a la
  vista anterior, **no salir de la app** desde cualquier pantalla.
- **Teclado virtual y modales**: `AdminUsersPanel` tiene un modal
  `fixed inset-0` propio (fuera del `Dialog` compartido); unificarlo y
  verificar que no se corte con el teclado. Inputs `text-sm` pueden causar
  zoom automático en algunos webviews: usar 16 px/`text-base` en táctil.
- **Paneles divididos**: `PatientEhrView`/`Entity` usan 12 columnas desde
  `md` y lista con `max-h-[40vh]`. Validar tablet vertical (lista arriba,
  detalle abajo) y horizontal (split), incluyendo landscape 10–13".
- **Tablas y listas**: Auditoría ya scrollea horizontal; en tablet
  simplificar columnas o pasar filas a tarjetas; listados de usuarios,
  módulos y respaldos con botones/áreas más cómodas.
- **QA visual**: viewports objetivo 768×1024 (portrait), 1024×768
  (landscape), 1280×800 y tablet 10–13"; claro/oscuro; teclado abierto;
  fuente del sistema grande; orientación cambiada en caliente.

## 4. Flujos desktop-only que había que resolver para Android

| Flujo actual | Problema en Android | Solución implementada (Fase 3) |
|---|---|---|
| Export `.md` escribe en `app_local_data_dir/exports` y `MedicoView` ofrece “Revelar en carpeta” (`revealItemInDir`) | `revealItemInDir` es desktop-only y el usuario no accede al directorio de la app | En mobile se oculta “Revelar en carpeta” y aparece **“Guardar copia…”**: `dialog.save` + `save_export_copy` copia el `.md` ya generado a un destino SAF (`content://`) |
| Backup: `AdminBackupPanel` usa `dialog.open({ directory: true })` para destino y `revealItemInDir` | En Android el picker de carpeta devuelve `content://` que Rust no puede usar como path de filesystem | En mobile **“Generar respaldo…”** crea un único `.zip` con `create_backup_archive` y lo guarda con `dialog.save` (SAF); desktop sigue con `respaldo-fecha/` |
| Restore: elige carpeta con `dialog.open({ directory: true })` | Mismo problema de `content://` | En mobile **“Elegir archivo de respaldo (.zip)…”** (`dialog.open` + `validate_backup_archive`) extrae a staging con validación; desktop conserva carpeta y también restaura `.zip` |
| Solicitudes: `printHtml` con iframe + `window.print()` | Impresión poco confiable en Android WebView | En mobile **“Imprimir / PDF”** llama `print_html` → `PrintPlugin.kt` (`WebView.createPrintDocumentAdapter` + `PrintManager`): diálogo nativo de Android con “Guardar como PDF” o impresora; desktop mantiene iframe. Fallback sharesheet si falla; `.md`/`.html` se guardan con `save_text_file` en `content://` |
| `revealItemInDir` en general | Desktop-only | `isMobilePlatform()` (`utils/platform.ts`) con fallback share/SAF |
| Botón atrás | Sin manejo → sale de la app | `utils/backButton.ts` (stack LIFO + listener nativo `onBackButtonPress` en Android): cierra modal/drawer, cancela formulario, navega |

## 5. Dictado en Android — decisión y consecuencias

**Decisión 2026-12-31: excluido del APK.** El teclado nativo de Android
(Gboard/OEM) ya ofrece dictado por voz en cualquier `textarea`; no tiene
sentido cargar un motor propio en tablets.

Consecuencias técnicas (todas a favor):

- El módulo `module-dictado` y sus dependencias (`cpal`, `tinyasr`) están
  excluidos para `target_os = "android"` a nivel Cargo/cfg (ver Fase 2).
- El APK no lleva el modelo de ~32 MiB ni requiere `pnpm fetch:dictado` en
  el job Android; `resources/dictado/.gitkeep` mantiene válido
  `bundle.resources` en checkout limpio.
- Sin `RECORD_AUDIO` en el manifest ni permisos de micrófono.
- La UI se adapta sola: al no estar compilado el módulo,
  `is_module_available("dictado")` devuelve `false` y `EntryForm` no
  muestra micrófonos.
- En desktop Med/Vet el módulo sigue igual (default on, modelo empaquetado).

## 6. Build Android y CI/CD

El proyecto Android ya está generado y versionado en
`src-tauri/gen/android/`; el job `android` de `release.yml` compila un APK
debug arm64 de Care (artifact `android-debug`), validado en tablet real. El
resto es **Fase 4 (congelada)**. Pasos técnicos originales/estado:

Pasos técnicos:

1. **Bootstrap**: ✅ `pnpm tauri android init` + `src-tauri/gen/android/`
   commiteado (manifest, Gradle, iconos/recursos).
2. **Job `android` en `release.yml`**:
   - ✅ Runner Ubuntu con JDK 17, Android SDK/NDK (`ndk;29.0.13846066` en
     workflow; el runner puede tener otro NDK instalado y lo elige) y target
     Rust `aarch64-linux-android`.
   - ✅ `pnpm install --frozen-lockfile` (sin `pnpm fetch:dictado`).
   - ✅ `pnpm tauri android build --debug --apk --target aarch64`; el
     módulo de dictado queda excluido por `cfg(target_os = "android")` y
     deps target-specific (no requiere flags de features).
   - Pendiente Fase 4: build Care+Vet (Vet necesita flavors/proyecto
     separado), APK release firmado con keystore en **GitHub Secrets**
     (`ANDROID_KEYSTORE_BASE64`, `KEY_ALIAS`, `KEY_PASSWORD`,
     `STORE_PASSWORD`; la clave se guarda offline — perderla = no poder
     actualizar el APK), artifact `installers-android` y adjuntarlo al
     release en tags.
3. **`checksums` job**: ya existe y genera `SHA256SUMS` para Linux + Windows
   (adjunta en tags). Falta incluir `dist-android/*.apk` cuando el APK
   release se adjunte al release (hoy solo junta `installers-*`).
4. **Versiones**: el `versionName` sale de `tauri.conf.json` (fuente única);
   `versionCode` de Android debe incrementarse en cada release (revisar
   configuración generada o script de sync).
5. **APIs/nativeSDK**: verificar `minSdk`/`targetSdk` y comportamiento de
   WebView; sin `cpal` no depende de AAudio/API 26, pero confirmar el
   mínimo real de Tauri 2 y de los plugins (`dialog`, `opener`).
6. **Distribución**: sideload de APK (web/release) o Play Store; updates
   manuales (no auto-updater). Si va a Play: Data Safety, política de
   privacidad, y **AGPL-3.0-or-later** implica ofrecer el source
   correspondiente (el repo ya es público).
7. **Docs**: guía de instalación APK (habilitar orígenes desconocidos en
   sideload / instalación por Play), notas de release por plataforma,
   `docs/GUIA-USUARIO/`.

## 7. Sin sync: implicancia de producto

- El roadmap (`docs/roadmap.md` §"Futuro: Mobile") dice mobile **después**
  de Fase 4 porque un dispositivo sin sync es una copia huérfana.
- Con este APK:
  - Los datos en la tablet siguen siendo **locales de la tablet** (sin
    sync); el puente mínimo entre PC y tablet es **export `.md` +
    backup/restore `.zip` vía SAF**, ya implementado y validado (el
    respaldo móvil `.zip` también se restaura en desktop).
  - Si el objetivo es "tablet como dispositivo único del consultorio", el
    APK standalone tiene sentido y es útil; si el objetivo es "misma HC en
    PC y tablet", hay que esperar Fase 4.
  - Decisión: el APK debug standalone se validó como prueba/avance; la
    **release pública estable de APK queda congelada hasta retomar Fase 4**
    (firma, Vet, publicación y, eventualmente, sync).

### ¿Se podrá sincronizar en el futuro un APK standalone?

**Sí, técnicamente**, pero no como fusión de instalaciones:

- El APK comparte el mismo core Rust, esquema SQLite, DataKey, entries
  firmadas y usuarios que desktop; cuando exista el sync engine de Fase 4
  el tablet puede ser un target más (emparejamiento + pull/push). En Android
  habría que agregar permisos de red, token de dispositivo y un worker al
  abrir la app (Android restringe background).
- **La sync es entre dispositivos de la misma instalación** (D1/D2 de
  `docs/posicionamiento.md`): una instalación standalone del tablet (con su
  propia DataKey/seed/admin) **no se fusiona** con la instalación de la PC.
- Para compartir la HC con la PC, el tablet se **suma como dispositivo
  nuevo de la instalación de la PC** (código de emparejamiento → pull
  inicial → queda con usuarios/entries/wraps de esa instalación). Los datos
  standalone previos del tablet no se mergean automáticamente: hay que
  exportarlos/respaldarlos antes de unirse (o implementar un import
  explícito).
- Implicancia práctica: el APK standalone es compatible con el sync futuro
  siempre que se documente que “unirse a la instalación de la PC” reemplaza
  la base standalone del tablet tras exportar/respaldar lo que se quiera
  conservar.

## 8. Fases de implementación

- **Fase 0 — Documento y decisiones (✅ 2026-12-31)**: este archivo;
  decisión de excluir dictado en Android; alcance y riesgos.
- **Fase 1 — Pulido UI tablet (✅ 2026-12-31)**:
  - `index.css`: en `@media (pointer: coarse)` inputs/textareas/selects a
    16 px (evita zoom al enfocar), botones/selects con target mínimo 44 px y
    `touch-action: manipulation`; utilidades `safe-top`/`safe-bottom` y
    `dvh`.
  - Layout: `DashboardLayout`/`SeedPhraseSetup` con `min-h-dvh`, header
    responsive con safe-area, `main` con paddings por breakpoint
    (`p-3 sm:p-6 lg:p-10`), `AuthBox`/estado de seed con margen superior
    reducido en mobile; `PatientEhrView`/`Entity`/`PatientListPanel` con
    `100dvh`/`40dvh`/`50dvh`.
  - `Button` con alturas táctiles (`min-h-11` md/icon, `min-h-10` sm),
    `Drawer`/`Navbar`/`ThemeToggle`/búsqueda de pacientes con targets ≥44 px.
  - `Dialog` y `Drawer` con `max-h-[90dvh]`/`h-dvh`, padding responsive;
    modal de reset de `AdminUsersPanel` migrado al `Dialog` compartido
    (foco atrapado, Escape, backdrop y back).
  - Botón atrás de Android: `src/utils/backButton.ts` con stack LIFO +
    `useBackHandler` en `Dialog`, `Drawer`, formularios SOAP/Entry; el
    listener nativo `onBackButtonPress` se registra solo en Android mientras
    haya handlers (sin handlers vuelve el comportamiento normal de salir).
  - Tablas de Auditoría/Usuarios con `min-w-[720px]` dentro de
    `overflow-x-auto` para no comprimir columnas en tablet.
  - Tests: `backButton.test.ts` (LIFO, desregistro, listener Android),
    `Dialog.test.tsx` (cierre por atrás), `AdminUsersPanel.test.tsx`
    (reset en Dialog). Validado en tablet real (2026-12-31).
- **Fase 2 — Bootstrap Android + APK debug (implementado 2026-12-31,
  ✅ validado en Actions y en tablet real el 2026-12-31)**:
  - Proyecto Android generado con `pnpm tauri android init` y versionado en
    `src-tauri/gen/android/` (package `ar.com.fichio.care`, minSdk 24,
    compileSdk/targetSdk 36; sin permiso de micrófono).
  - Dictado excluido estructuralmente en Android: `tinyasr`/`cpal` pasaron
    a `[target.'cfg(not(target_os = "android"))'.dependencies]` y el módulo
    /commands/errores/estado se gatean con
    `all(feature = "module-dictado", not(target_os = "android"))`
    (`cargo tree --target aarch64-linux-android` no incluye
    tinyasr/cpal/alsa). La UI no muestra micrófonos porque
    `is_module_available("dictado")` da `false`.
  - Job `android` en `release.yml` (`ubuntu-24.04` + JDK 17 + Android SDK
    36 + NDK 29.0.13846066): `tauri android build --debug --apk --target
    aarch64` para Care (med) y artifact `android-debug`
    (`Fichio.Care_<ver>_arm64-debug.apk`). No corre `pnpm fetch:dictado`
    ni adjunta al release todavía (firma/release = Fase 4).
  - Validado en tablet real (2026-12-31): la app instala y funciona; icono
    de Fichio aplicado, backup/restore `.zip` vía SAF, export `.md` con
    “Guardar copia” y **Solicitudes → Imprimir / PDF** con diálogo nativo
    de Android (`PrintPlugin.kt` + `print_html`).
  - **Frente Android congelado por decisión 2026-12-31**: no se agregan
    más features/plugins nativos por ahora. Pendiente para cuando se
    retome: estrategia de identificador/paquete para Fichio Vet (hoy
    `gen/android` es de Care; Vet necesita flavors o proyecto separado),
    APK release firmado y publicación.
  - **Probar el APK con Tinydroid (opcional, dev/test)**: Tinydroid
    (<https://github.com/zhinea/tinydroid>) es una capa de compatibilidad
    Android 11 (API 30) sin VM. El APK debug Care es arm64-v8a y encaja:
    requiere Chrome/Chromium en la máquina host para el WebView (o
    `TINYDROID_BROWSER`), no usa micrófono/cámara/Google Play, y el
    `minSdk` 24 es compatible con API 30. Correr en Linux x86-64 real (no
    VM/WSL/container), p. ej. `./tinydroid --adb --net` o `--serve 8080
    --net --adb`, y luego `adb connect localhost:5555` + `adb install -r`;
    el APK debug es debuggable (logcat/uiautomator funcionan). Probar con
    `--landscape`/rotación si hace falta. Licencia PolyForm Noncommercial:
    gratis para uso personal y devs individuales trabajando solos; una
    empresa necesita licencia paga.
- **Fase 3 — Flujos móviles de datos (✅ 2026-12-31)**:
  - `tauri-plugin-fs` registrado + helpers Rust `read_user_file` /
    `write_user_file` que abren `content://`/`file://` con el
    `ContentResolver` de Android (o path normal en desktop).
  - **Backup móvil en `.zip`**: `create_backup_archive` crea el respaldo,
    lo empaqueta (`zip_backup_dir`) y lo escribe en el destino de
    `dialog.save` (SAF, p. ej. Descargas/Drive); `AdminBackupPanel` usa
    `dialog.save`/`dialog.open` con filtro `.zip` y oculta “Revelar en
    carpeta” en mobile. Desktop sigue con carpeta `respaldo-fecha/`.
  - **Restore móvil**: `validate_backup_archive` lee el `.zip` elegido
    (SAF), lo extrae a `restore_staging` con validación de nombres/entradas
    y tamaño máximo, valida integridad/firma y devuelve `staging_path` para
    el `restore_backup` existente (que limpia el staging al terminar).
    `extract_backup_zip` rechaza traversal, subdirectorios y archivos
    desconocidos.
  - **Export `.md` móvil**: `save_export_copy` copia el `.md` ya exportado
    (restringido a `exports/`) al destino elegido con `dialog.save`
    (`content://`); `MedicoView` muestra “Guardar copia…” en mobile en vez
    de “Revelar en carpeta”.
  - `save_text_file` ahora escribe también `content://` (solicitudes
    `.md`/`.html` funcionan con SAF); iframe de vista previa con `55dvh`.
  - **Impresión PDF nativa en Android**: `PrintPlugin.kt` (proyecto
    Android) usa `WebView.createPrintDocumentAdapter` + `PrintManager`
    (diálogo del sistema: Guardar como PDF o impresora), expuesto por el
    plugin Rust `print_plugin` → command `print_html`; `SolicitudesPanel`
    usa `printHtmlNative` en mobile y mantiene el fallback sharesheet.
  - **Icono Android**: se copiaron los mipmaps/adaptive icon de Fichio
    (`src-tauri/icons/android/`) a `src-tauri/gen/android/app/src/main/res/`
    (el bootstrap había dejado los iconos default de Tauri).
  - Tests: `zip_tests` en Rust (roundtrip + rechazo traversal/archivos
    desconocidos), `AdminBackupPanel.test.tsx` (mobile zip/save/open y
    desktop), `platform.test.ts`.
- **Fase 4 — Release APK firmado (pendiente, frente congelado 2026-12-31)**:
  keystore/secrets, build release Care+Vet, artifact `installers-android`,
  `SHA256SUMS`, QA en tablet real, notas de release y guía de instalación.
- **Fase 5 — Post-Fase 4 (sync) (futuro)**: sincronización multi-dispositivo
  y eventual distribución en tienda.

## 9. Riesgos

- **Aislamiento de datos sin sync** → mitigado con backup/export/restore
  móvil vía SAF (Fase 3); el puente con la PC es manual hasta Fase 4.
- **SAF / `content://`** → los pickers de Android no son paths de
  filesystem; hay que rediseñar backup/restore/export para copiar/compartir,
  no para usar rutas arbitrarias.
- **Firma y updates**: keystore perdido = no se puede actualizar un APK
  sideload; custodia en secrets + copia offline. Sin auto-updater mobile.
- **Gradle/NDK/CI**: suma tiempo de build y una toolchain nueva; hitos
  chicos (primero APK debug, después firmado).
- **WebView Android**: diferencias de impresión (`window.print`), teclado
  virtual, back button, safe areas; QA en dispositivo real obligatorio.
- **Tamaño/rendimiento**: sin modelo de dictado el APK baja mucho; igual
  medir arranque/SQLite en tablet modesta.
- **Alcance**: no convertir "APK tablet" en adelantar sync, teleconsulta o
  iOS; una cosa a la vez.
- **Licencia**: distribuir binarios AGPL exige ofrecer el source
  correspondiente; el repo público lo cubre mientras se sea el único
  copyright holder (ver `docs/module-contract.md` §9).

## 10. Criterios de aceptación — tablet v1

- [x] UI usable con dedo en 8–13" vertical y horizontal: botones ≥44 px,
      sin cortes con teclado abierto, sin zoom involuntario en inputs.
      (Validado en tablet real, 2026-12-31.)
- [x] Botón atrás cierra modales/drawer o vuelve; no cierra la app desde
      pantallas internas.
- [x] Login, pacientes, SOAP/entries, export y solicitudes funcionan
      offline en tablet.
- [x] Export/backup/restore accesibles desde Android (SAF) y verificados
      entre PC y tablet (incluye restore de `.zip` móvil en desktop).
- [ ] APK firmado de Care y Vet generado en `release.yml`, con
      `SHA256SUMS` y smoke test en tablet real — **pendiente Fase 4
      (frente congelado)**; el APK debug Care ya se validó.
- [x] Dictado no aparece en UI Android ni requiere permisos de micrófono;
      en desktop sigue funcionando igual.
- [ ] Documentación de instalación/limitaciones publicada — pendiente de
      la Fase 4; el plan/estado está en este documento.
