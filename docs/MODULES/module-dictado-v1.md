# 🧩 Módulo: Dictado por Voz en Notas SOAP (tinyasr)

### v1 — 2026-12-30 | Fases 1, 2 y 3 implementadas

> **Estado**: Fase 1 backend (`src-tauri/src/modules/dictado/`,
> `commands/dictado_commands.rs`, feature `module-dictado` default on, 13
> tests), Fase 2 UI (`hooks/useDictado.ts`, `utils/dictado.ts`,
> `EntryForm` + cancelación en `useVaultLock`, 11 tests frontend) y Fase 3
> empaquetado (`bundle.resources` + `release.yml` Linux/Windows + avisos de
> licencias) operativas. Probado manualmente en local con micrófono real
> (resultado aceptable; falta muestra clínica real formal, §7). El modelo NO
> está commiteado (`pnpm fetch:dictado`).
> **Decisión 2026-12-30**: no se hace un spike separado — la demo web oficial
> se probó manualmente con muy buen resultado en español general. La
> validación con micrófono real y español clínico se integra como criterio
> de salida en la Fase 1 (§7, §9).
>
> **Ruta 1**: módulo compilado con feature flag build-time
> (`module-dictado`, default on; `--no-default-features` produce el binario
> Free sin módulos), activable por instalación como `solicitudes`
> (`docs/module-contract.md`). El Core sigue mínimo: la IA/OCR es módulo por
> el Principio Rector (§1 del contrato).

---

## 1. Visión y alcance

Dictado de voz **en español, 100% on-device**, que inserta texto como
**borrador editable** en los cuatro campos de una nota SOAP
(`subjetivo`, `objetivo`, `evaluacion`, `plan`). El profesional revisa,
corrige y recién después firma la entry con el flujo normal del Core.

No es un asistente clínico ni genera contenido: es un método de entrada más
rápido que el teclado, con la misma garantía de privacidad que el resto de
la app (el audio nunca sale del equipo y no se persiste).

| En alcance (v1) | Fuera de alcance |
|---|---|
| Dictado en **español** únicamente (`lang = "es"` fijo, sin selector) | Detección de idioma (`tinylid`), traducción, otros idiomas |
| Solo campos `textarea` de `SOAP_NOTE` (S / O / A / P) | Título de la entry, `ALLERGY`, `MEDICATION`, `CONDITION` |
| Texto parcial en vivo + texto final insertado en el campo activo | Auto-submit, auto-firma, creación automática de entries |
| Borrador editable: reemplaza selección o inserta en el cursor | Editar entries ya firmadas (son inmutables) |
| Motor y captura de audio en Rust (backend) | Captura en webview (`getUserMedia`) o WASM (descartadas, §3) |
| Modelo y VAD locales (bundle en release; dev con `pnpm fetch:dictado`) | Descarga on-demand en runtime (rompe el offline puro) |
| Sin DB propia ni persistencia de audio/transcripciones | Historial de dictados, logs de audio, analítica de uso |
| Gate por módulo + `require_staff()` (solo profesional) | Dictado para rol `paciente` o `asistente` |
| Desktop Med/Vet (Linux/Windows) | **Android/tablets**: el módulo está `cfg`-excluido (`not(target_os = "android")`) y `tinyasr`/`cpal` son deps solo desktop; se usa el dictado nativo del teclado (ver `docs/mobile-tablet.md`) |

**Principio rector**: el dictado es una ayuda de entrada de datos, no una
fuente de verdad clínica. La entry la crea y firma el profesional en el
Core; el módulo no escribe `entries` ni toca la DataKey.

## 2. Motor: tinyasr

- **Licencia**: el crate `tinyasr 0.1.0` de crates.io es
  **GPL-3.0-or-later** (compatible con el AGPL-3.0-or-later del proyecto);
  los modelos tomados del repo (commit `c2e03f…`, posterior al cambio de
  licencia del 2026-12-29) son **Apache-2.0**; Silero VAD es MIT; los
  modelos fueron entrenados sobre YODAS v3 (CC BY 3.0) → requiere
  atribución. Avisos y textos completos en
  `src-tauri/resources/THIRD_PARTY_NOTICES.md` y `resources/licenses/`.
- **Implementación**: Rust puro, edition 2024, **cero dependencias**,
  `#![deny(unsafe_code)]`, kernels SIMD (x86_64 AVX2/AVX-VNNI/AVX-512,
  ARM NEON/i8mm, WASM SIMD128), multi-thread opcional.
- **Modelo español**: `models/en-es-it-pt.tzf.gz`, **~30.7 MiB** (comparte
  pesos con inglés/italiano/portugués; no existe un `.tzf` solo-español más
  chico). Aun así la UI fija `"es"`: no hay selector ni detección.
- **VAD**: `silero_vad.onnx.gz` (~1.9 MiB), obligatorio para
  `Models::load`.
- **Formato (opcional)**: `tinypar.tpar.gz` (~0.7 MiB) para párrafos;
  innecesario en campos cortos SOAP — no se carga en v1 (--&gt; §9).
- **Versión usada**: `tinyasr = "0.1.0"` de crates.io (no el `main` de
  GitHub: el repo pesa ~2 GB por los modelos y no conviene como dependencia
  git). Soporta TZF1–TZF7 y el modelo actual es TZF3; su API es
  `Models::load(Files)` / `Session::new(&models, &["es"], Options)`. El
  `main` (v10) tiene API más nueva y `set_context_phrases`; actualizar el
  crate cuando publique release es trabajo post-v1.
- **Precisión publicada (español)**: FLEURS 5.7 WER / 2.0 CER; Common Voice
  17 7.6 / 2.7 — competitivo con MLKit/Apple. Es audio general, **no**
  español clínico (§7).
- **Demo web**: [dkaraush.github.io/tinyasr/web](https://dkaraush.github.io/tinyasr/web/).
  Probada manualmente el 2026-12-30 con resultado muy bueno en español
  general (señal cualitativa positiva de motor + UX de streaming; el demo
  corre en WASM y no reemplaza la validación clínica de Fase 1, §7).
- **API relevante (0.1.0)**:
  - `Models::load(Files { asr, vad })` desde bytes (se leen en el hilo de
    trabajo y se liberan al cargar; `Models::load_file` streaming es del
    `main` v10) — se carga una vez y se cachea en RAM (~120 MiB);
    `set_threads(2)` para limitar CPU.
  - `Session::new(&models, &["es"], Options)` — streaming con parciales
    (`Event::Partial`), commits por oración (`Event::Commit`), fin de turno
    (`Event::Eou`), `finish()`. v1 fija `["es"]` y usa `low_cpu: true`
    (espacia re-decode en vivo; medido ~2× más rápido que default).
  - `Transcription` — segunda pasada de contexto completo sobre audio ya
    grabado (alternativa push-to-talk pura; evaluar post-v1).
  - `set_context_phrases` — no está en 0.1.0 (sí en `main` v10); sesgo
    contextual clínico queda post-v1 supeditado a actualizar el crate.
  - Entrada: PCM **mono `f32` a 16 kHz** (`SAMPLE_RATE`); el backend
    resamplea (lineal con estado) desde la frecuencia del dispositivo.
- **Por qué no las alternativas**: Web Speech / motores en la nube violan
  privacidad y offline (PHI); los motores del SO no son consistentes en
  Linux/Windows ni redituables para un perfil concreto; WASM obligaría a
  relajar la CSP (`wasm-unsafe-eval`) y a cargar 32 MiB en el webview.
- **Atribución (implementado)**: `src-tauri/resources/THIRD_PARTY_NOTICES.md`
  + `resources/licenses/` (GPL-3.0 del crate, Apache-2.0 de modelos, MIT de
  Silero VAD) empaquetados como `bundle.resources` en ambos SO.

## 3. Arquitectura

**Implementado (Fase 1)**: captura e inferencia en el **backend Rust**; el
frontend solo recibe texto parcial/final por eventos y llama a acciones
gruesas.

| Pieza | Hogar | Por qué |
|---|---|---|
| Motor tinyasr + modelos cacheados | `DictadoState` (Rust, feature `module-dictado`) | El audio/PHI nunca cruza el IPC en crudo; carga única (~120 MiB RAM) y sin cambios de CSP |
| Captura de micrófono | `capture.rs` con `cpal` (ALSA en Linux → `libasound2-dev` para compilar) | Evita inconsistencias de `getUserMedia` en WebKitGTK; mismo camino para desktop (mobile: adaptación por target, como el resto) |
| Sesión de dictado activa | `Mutex<Inner>` + hilo `fichio-dictado` por sesión | Una sola sesión a la vez; inferencia no bloquea el IPC ni la UI; el audio se descarta al detener/cancelar |
| Modelo + VAD | Archivos en `resources/dictado/` o app data (no commiteados; `pnpm fetch:dictado` los descarga) | `bundle.resources` los incluye en el instalador (§6) |
| UI | `EntryForm` + `useDictado` + `utils/dictado` | Botón de micrófono solo en textareas SOAP; parcial en vivo, inserción en cursor/selección al recibir `final`; sin tocar el resto de formularios |
| DB propia | **No hay tablas** (`migrate` no-op) | No persiste nada: ni audio, ni transcripciones, ni preferencias. El host abre una `fichio-dictado.db` vacía al activar el módulo |

### Borde con el contrato de módulos

`module_execute` es JSON por acción; el streaming de audio y los eventos no
encajan ahí (mandar PCM en base64 sería forzarlo). El módulo expone sus
**propios commands/eventos Tauri detrás del feature flag** (compilados solo
con `module-dictado`), documentado como extensión explícita de la Ruta 1, y
usa el gate del `PluginHost` (`ensure_available`: instalado/activo/rol) +
`require_staff()` en los commands. El descriptor se registra en
`compiled_modules()` y la UI usa `is_module_available`/activación como
cualquier módulo. Si con el tiempo se prefiere unificar, se evalúa una
acción de contrato con transporte binario; hoy no agregar complejidad.

Commands/eventos implementados (errores como `ERR_*` + `formatError()`):

| Superficie | Efecto |
|---|---|
| `dictado_start { field }` | Gate de módulo + `require_staff()`; valida `field ∈ {subjetivo, objetivo, evaluacion, plan}` y existencia del modelo; abre micrófono y sesión `"es"` en hilo aparte |
| `dictado_stop` | Cierra la captura, corre `finish()` y emite el texto final; idempotente |
| `dictado_cancel` | Corta y descarta audio/parciales sin emitir texto; idempotente |
| evento `dictado:partial` | `{ field, text }` (texto aún no final, incluye lo ya confirmado) |
| evento `dictado:final` | `{ field, text }` (texto final para insertar) |
| evento `dictado:error` | `{ field, code, params? }` (`ERR_DICTADO_MODEL_*`, `ERR_DICTADO_MICROPHONE`) |

Una sola sesión de dictado a la vez (`ERR_DICTADO_ALREADY_ACTIVE`). El
modelo se carga perezosamente en la primera sesión (en el hilo de trabajo;
medido ~200–300 ms en release) y queda cacheado; el frontend muestra
"preparando…" hasta el primer `partial`/`final` (Fase 2). Sin la feature
compilada los tres commands son stubs que devuelven
`ERR_MODULE_NOT_INSTALLED`.

## 4. UX en `EntryForm` (implementado, Fase 2)

- El botón de micrófono aparece **solo** cuando la categoría seleccionada
  es `SOAP_NOTE` (incluye el atajo `lockedCategory="SOAP_NOTE"` de la
  ficha) y `useModuleAvailable("dictado")` es `true`, por cada textarea de
  S/O/A/P. No aparece en título ni en otros templates.
- Flujo toggle: click para iniciar (`dictado:partial` se muestra en un
  panel de estado bajo el textarea, con “Preparando/Escuchando/Transcribiendo/
  Deteniendo”) → click de nuevo (ícono cuadrado) para detener → al recibir
  `dictado:final` se inserta el texto en el campo con la selección
  capturada al iniciar: reemplaza la selección si la había o inserta en el
  cursor. Sigue siendo un `textarea` normal y editable. Botón X cancela y
  descarta. Mientras hay dictado activo, los micrófonos de los otros campos
  y el submit quedan deshabilitados.
- Error del módulo (modelo faltante, micrófono/permiso, start rechazado):
  se traduce con `formatError()` en un `Alert` descartable y el formulario
  vuelve a idle. Texto de ayuda visible: “Dictado en español · revisá antes
  de firmar”.
- **Nunca** auto-submit ni auto-firma: el submit sigue siendo el botón
  “Crear Entry” y la validación de campos requeridos de hoy.
- Al hacer **auto-lock**, `lock_vault`, logout, restore, cambiar de
  paciente, cambiar de categoría, desmontar el formulario o desactivar el
  módulo: `useDictado`/`useVaultLock` llaman a `dictado_cancel` y
  descartan el parcial. No se suspende el auto-lock durante el dictado.
- Sin selector de idioma, sin configuración de modelo en settings (v1);
  habilitación por admin como cualquier módulo.

## 5. Datos, privacidad y permisos

- **Audio = PHI**: vive solo en RAM durante la sesión; nunca se escribe a
  disco, ni a logs, ni se audita. Se descarta y se pone a cero (`zeroize`)
  al detener/cancelar/desbloquear. No se inventan archivos temporales ni
  WAV.
- **Transcripciones**: no se guardan fuera de la entry que el profesional
  decide crear (flujo Core normal, cifrada y firmada). Los parciales no se
  loguean.
- **Sin auditoría de dictado**: es método de entrada; el evento clínico
  auditable sigue siendo `entry_created`.
- **Permisos de micrófono por SO**: documentar y probar Linux
  (PipeWire/ALSA + AppImage/deb), Windows (prompt de privacidad) y macOS
  (`NSMicrophoneUsageDescription` en Info.plist). En mobile futuro, permisos
  y captura por target (como el resto de la deuda mobile documentada).
- **Autorización**: módulo activo + rol `profesional` (`require_staff()`);
  el campo del payload es una referencia blanda que se valida contra la
  whitelist SOAP. El rol `paciente` no dicta ni ve la UI.

## 6. Distribución del modelo y licencia

- **No commitear** el binario de ~31 MiB al repo ni incluirlo en el árbol
  de tests.
- **Recomendado (v1)**: fijar en el repo la versión del release de tinyasr
  + `SHA-256` de `en-es-it-pt.tzf.gz` y `silero_vad.onnx.gz`; el workflow de
  release (Linux local y `release.yml` de Windows) los descarga y verifican,
  y Tauri los bundlea como `resources` del build que incluye el módulo.
  Resultado: offline desde el primer arranque, sin superficie de red en
  runtime. Costo: instalador ~32 MiB más grande.
- **Implementado (Fases 1 y 3)**: `scripts/fetch-dictado-models.mjs` (`pnpm
  fetch:dictado`) descarga desde el commit fijado de tinyasr, verifica
  `SHA-256` y descomprime a `src-tauri/resources/dictado/` (ignorado por
  git; solo `.gitkeep` versionado). `.github/workflows/release.yml` corre
  `pnpm fetch:dictado` en Linux y Windows y `bundle.resources` empaqueta el
  modelo en `.deb`/`.AppImage`/`.exe`. Verificado localmente en el `.deb`:
  `/usr/lib/Fichio Care/resources/dictado/en-es-it-pt.tzf` + `silero_vad.onnx`.
  Resolución en runtime: `FICHIO_DICTADO_MODEL_DIR` → resource dir
  (`$RESOURCE/resources/dictado`) → app data dir → `resources/dictado`
  (debug).
- Alternativa evaluada y no recomendada para v1: descarga on-demand desde la
  app con verificación SHA-256 (instalador liviano, pero requiere HTTP,
  primer uso con red y rompe la promesa offline puro).
- Incluir `LICENSE`/aviso de terceros (tinyasr Apache-2.0, YODAS v3
  CC BY 3.0, Silero VAD MIT) en el bundle y en `docs/release.md`/notas.
- Alcance de perfiles: habilitar el módulo en **Med**; en **Vet** el modelo
  general rinde peor en terminología veterinaria — decidir si se compila
  también (misma feature, sin `#[cfg]` por perfil en el Core) o se deja
  fuera en v1.

## 7. Precisión y validación (integrada en Fase 1, sin spike separado)

La demo web oficial (`dkaraush.github.io/tinyasr/web/`) se probó manualmente
el 2026-12-30 con muy buen resultado en español general: valida motor,
streaming y UX. En nativo (Rust + SIMD, sin WASM) se espera igual o mejor
rendimiento. Lo que la demo **no** valida es el español clínico real ni la
captura de micrófono de la app; eso se verifica temprano dentro de la
Fase 1, antes de cerrar el módulo.

El mayor riesgo es la **precisión en español clínico real**: fármacos,
posología (“cada 8 horas”, “mg”), abreviaturas (“TA 130/80”, “c/12h”),
nombres propios y números fallan más que en los benchmarks generales.

**Criterios de salida de Fase 1** (medición temprana con audio real, no
bloquea empezar a codear):

1. Al menos 5–10 dictados clínicos reales cubriendo S/O/A/P (audio real del
   profesional objetivo), en Linux y Windows.
2. Medir errores por campo SOAP y, en especial, terminología/números; el
   criterio es que **ahorre tiempo neto** frente a tipear y corregir a mano.
   Si se corrige en exceso, no se shippea todavía.
3. Latencia percibida aceptable para texto parcial y final; CPU y RAM
   medidos (modelo ~120 MiB) sin congelar la UI.
4. Permisos de micrófono y dispositivo funcionando de punta a punta en los
   SOs objetivo; compilación del módulo sin warnings y sin romper
   `cargo clippy --all-targets -- -D warnings`.
5. Verificación de que no sale audio por red y no queda audio/transcripción
   en disco.

**Resultado de la validación nativa (2026-12-30, parcial)**:

- Modelo real `en-es-it-pt.tzf` (TZF3) + `silero_vad.onnx`: carga **~200–300
  ms** en release y `langs()` reporta `["en","es","it","pt"]`.
- Audio TTS en español (espeak, 12.6 s de SOAP sintético, PCM 16 kHz):
  transcribe en streaming y acierta estructura/números (“tensión arterial es
  130 sobre 80”, “400 miligramos cada 8 horas”); falla palabras médicas
  aisladas (“cefalea”, “ibuprofeno”) con voz robótica — **falta audio clínico
  real** antes de release (criterio 1–2).
- Rendimiento en i7-9700 (release, `low_cpu=true`, 2 hilos): **~5–7× tiempo
  real**; con `low_cpu=false` ~3×. En debug, `[profile.dev.package.tinyasr]
  opt-level = 3` en `Cargo.toml` evita que `pnpm dev` quede ~9× más lento.
- Tests: 13 nuevos (gate módulo/rol, whitelist SOAP, modelo ausente, estado
  stop/cancel, resampler, render de palabras) sin micrófono ni modelo; clippy
  `-D warnings` limpio; Free sigue en 235.
- Probado manualmente en desarrollo con micrófono real en español (resultado
  aceptable; ver `docs/releases/v0.5.0.md`). Queda pendiente para cerrar
  validación: muestra clínica real formal (criterios 1–2) y smoke de
  permisos de micrófono en los instaladores publicados Linux/Windows.

Mitigación post-v1 si hace falta: `set_context_phrases` con un glosario
clínico (términos de `entity_schema`/especialidad del profesional, a
definir con cuidado para no persistir datos de paciente); requiere actualizar
tinyasr (0.1.0 no lo expone).

## 8. Tests y CI

- **Rust**: tests unitarios del estado del dictado (una sesión a la vez,
  gate de módulo/rol, campo whitelist, `lang = "es"` fijo, stop/cancel/
  auto-lock descartan buffers, error claro si falta modelo/micrófono) sin
  requerir micrófono real; opcional un fixture PCM corto sintético para
  probar la ruta de inferencia.
- **Frontend**: tests de `EntryForm` con `invoke`/eventos mockeados: botón
  solo en SOAP y con módulo activo, inserción en cursor/selección,
  cancelación (botón/cambio de paciente/desmontaje), error traducido y
  rechazo de `dictado_start`; utils de inserción en `utils/dictado.test.ts`.
- **Modelo en CI**: no en el repo ni en el job estándar. Job opcional de
  smoke test que descarga el modelo fijado + `SHA-256` y lo cachea, para no
  inflar el CI ni depender de red en cada PR.
- Verificación completa de siempre (med/vet/Free, clippy `-D warnings`,
  tsc, vitest, `version:check`); actualizar baselines de `AGENTS.md` si
  cambian.

## 9. Plan de implementación y decisiones abiertas

**Fases**

- **Fase 1 — Backend del módulo (✅ 2026-12-30)**: feature `module-dictado`
  (default on), `DictadoModule` registrado en `compiled_modules()` y
  `ensure_available` en `PluginHost`, `capture.rs` (`cpal` + mono `f32`),
  `engine.rs` (caché de modelo, resampler, hilo `fichio-dictado`, eventos),
  commands `dictado_start/stop/cancel` + stubs sin feature, errores
  `ERR_DICTADO_*` + `formatError()`, script `pnpm fetch:dictado`, tests y
  validación nativa del modelo (§7). `migrate` no-op (sin tablas).
- **Fase 2 — UI SOAP (✅ 2026-12-30)**: botón por textarea en `EntryForm`
  solo en S/O/A/P con módulo activo, parcial en vivo, inserción en
  cursor/selección, errores traducidos, cancelación en cambio de
  paciente/categoría/desmontaje y en `useVaultLock` (auto-lock/logout/
  restore), tests de componente y utils (11 tests frontend).
- **Fase 3 — Empaquetado (✅ 2026-12-30)**: `bundle.resources` incluye
  `resources/dictado/` (con `.gitkeep` para checkouts limpios),
  `resources/licenses/` y `THIRD_PARTY_NOTICES.md`; `release.yml` descarga y
  verifica los modelos y compila Care+Vet en Linux (`.deb`+AppImage) y
  Windows (NSIS); `docs/release.md` actualizado (sin builds locales de
  release). Probar smoke/permiso de micrófono en los instaladores.
- **Fase 4 (post-v1)**: sesgo contextual clínico (actualizar tinyasr),
  evaluación de `Transcription` vs streaming, eventual habilitación
  comercial del módulo (`docs/licensing.md`).

**Decisiones cerradas en Fase 1**

| Decisión | Elección |
|---|---|
| Captura de audio | `cpal` en Rust (`capture.rs`) |
| Modo de grabación | Toggle (implementado en `EntryForm`) |
| Pasada | Streaming `Session`, `low_cpu: true`, 2 hilos |
| Versión del motor | `tinyasr = "0.1.0"` crates.io (evita clonar ~2 GB del git del repo) |
| Modelo | No commiteado; `pnpm fetch:dictado` con SHA-256; bundle en release (`bundle.resources`) |
| Feature default | On en default desktop; Free (`--no-default-features`) sin módulos; Android excluido por `cfg` |
| Perfiles | Compilado en med y vet (misma feature); no se oculta por perfil |
| Formato | Sin `tinypar` |
| Borde del contrato | Commands/eventos propios con feature flag (extensión documentada) |

## 10. Riesgos

- **Precisión clínica insuficiente** → validación temprana en Fase 1 con
  criterio de “ahorra tiempo neto”; si no, no se shippea.
- **Peso del instalador y del repo** → modelo fuera de git, pinned por
  SHA-256, bundleado solo si el módulo compilado lo incluye.
- **Permisos/ecosistema de audio por SO** → probar los tres SO antes de
  release; documentar troubleshooting.
- **Crecimiento del alcance** (otros templates, idiomas, resumen por IA) →
  el alcance v1 queda cerrado en §1; cualquier ampliación es otra versión
  del documento.
- **Uso de CPU/RAM** (~120 MiB) → hilos limitados, inferencia fuera del hilo
  de UI, cancelación inmediata; medir en equipos modestos.
- **Confusión legal**: el texto dictado no es una entry firmada hasta que el
  profesional lo revisa y crea la entry; el aviso en UI y este documento lo
  dejan explícito.
