# 🧩 Módulo: Dictado por Voz en Notas SOAP (tinyasr)

### v1 — 2026-12-30 | Idea / diseño preliminar — **no implementado**

> **Estado**: idea documentada. No hay código, módulo ni modelo empaquetado.
> **Decisión 2026-12-30**: no se hace un spike separado — la demo web oficial
> se probó manualmente con muy buen resultado en español general. La
> validación con micrófono real y español clínico se integra como criterio
> de salida en la Fase 1 (§7, §9).
>
> **Ruta 1**: módulo compilado con feature flag build-time (propuesta:
> `module-dictado`), activable por instalación como `solicitudes`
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
| Modelo y VAD empaquetados en el build del módulo | Descarga on-demand en runtime (rompe el offline puro) |
| Sin DB propia ni persistencia de audio/transcripciones | Historial de dictados, logs de audio, analítica de uso |
| Gate por módulo + `require_staff()` (solo profesional) | Dictado para rol `paciente` o `asistente` |

**Principio rector**: el dictado es una ayuda de entrada de datos, no una
fuente de verdad clínica. La entry la crea y firma el profesional en el
Core; el módulo no escribe `entries` ni toca la DataKey.

## 2. Motor: tinyasr

- **Licencia**: tinyasr (código y modelos) Apache-2.0; Silero VAD MIT;
  modelos entrenados sobre YODAS v3 (CC BY 3.0) → requiere atribución.
- **Implementación**: Rust puro, edition 2024, **cero dependencias**,
  `#![deny(unsafe_code)]`, kernels SIMD (x86_64 AVX2/AVX-VNNI/AVX-512,
  ARM NEON/i8mm, WASM SIMD128), multi-thread opcional.
- **Modelo español**: `models/en-es-it-pt.tzf.gz`, **~30.7 MiB** (comparte
  pesos con inglés/italiano/portugués; no existe un `.tzf` solo-español más
  chico). Aun así la UI fija `"es"`: no hay selector ni detección.
- **VAD**: `silero_vad.onnx.gz` (~1.9 MiB), obligatorio para
  `Models::load`/`load_file`.
- **Formato (opcional)**: `tinypar.tpar.gz` (~0.7 MiB) para párrafos;
  probablemente innecesario en campos cortos SOAP — decidir en Fase 1.
- **Precisión publicada (español)**: FLEURS 5.7 WER / 2.0 CER; Common Voice
  17 7.6 / 2.7 — competitivo con MLKit/Apple. Es audio general, **no**
  español clínico (§7).
- **Demo web**: [dkaraush.github.io/tinyasr/web](https://dkaraush.github.io/tinyasr/web/).
  Probada manualmente el 2026-12-30 con resultado muy bueno en español
  general (señal cualitativa positiva de motor + UX de streaming; el demo
  corre en WASM y no reemplaza la validación clínica de Fase 1, §7).
- **API relevante**:
  - `Models::load_file(asr, vad)` (o `load` desde bytes) — cargar una vez y
    compartir entre sesiones; `set_threads(n)` para limitar CPU.
  - `Session::new(&models, "es", Options)` — streaming con parciales
    (`Event::Partial`), commits por oración (`Event::Commit`), fin de turno
    (`Event::Eou`), `finish()`.
  - `Transcription` — segunda pasada de contexto completo sobre audio ya
    grabado (alternativa push-to-talk pura; decidir en Fase 1).
  - `set_context_phrases(&[&str], score)` / `set_context` — sesgo
    contextual para vocabulario médico (mejora post-v1, §9).
  - Entrada: PCM **mono `f32` a 16 kHz** (`SAMPLE_RATE`); el backend
    resamplea desde la frecuencia del dispositivo.
- **Por qué no las alternativas**: Web Speech / motores en la nube violan
  privacidad y offline (PHI); los motores del SO no son consistentes en
  Linux/Windows ni redituables para un perfil concreto; WASM obligaría a
  relajar la CSP (`wasm-unsafe-eval`) y a cargar 32 MiB en el webview.
- **Atribución**: incluir aviso de terceros con Apache-2.0 de tinyasr y
  YODAS v3 CC BY 3.0 (y MIT de Silero VAD) en el empaquetado y en la
  documentación de release.

## 3. Arquitectura

**Recomendación**: captura e inferencia en el **backend Rust**; el frontend
solo recibe texto parcial/final por eventos y llama a acciones gruesas.

| Pieza | Hogar | Por qué |
|---|---|---|
| Motor tinyasr + modelos cargados | Estado Tauri del módulo (Rust, feature `module-dictado`) | El audio/PHI nunca cruza el IPC en crudo; carga única (~120 MiB RAM) y sin cambios de CSP |
| Captura de micrófono | Rust con `cpal` (dependencia nueva) | Evita inconsistencias de `getUserMedia` en WebKitGTK; mismo camino para desktop (mobile: adaptación por target, como el resto) |
| Sesión de dictado activa | `Mutex<Option<...>>` en el módulo + hilo/`spawn_blocking` | Inferencia no bloquea el IPC ni la UI; al soltar se descarta y `zeroize` de buffers |
| Modelo + VAD | `bundle.resources` del build del módulo | Offline desde el día 1; no se commitea al repo (§6) |
| UI | `EntryForm` (botón por textarea SOAP) | Alcance acotado; sin tocar el resto de formularios |
| DB propia | **No hay** (`migrate` no-op) | No persiste nada: ni audio, ni transcripciones, ni preferencias |

### Borde con el contrato de módulos

`module_execute` es JSON por acción; el streaming de audio y los eventos no
encajan ahí (mandar PCM en base64 sería forzarlo). Propuesta: el módulo
expone sus **propios commands/eventos Tauri detrás del feature flag**
(compilados solo con `module-dictado`), documentado como extensión
explícita de la Ruta 1, y sigue usando `is_module_available`/activación
para el gate de UI. Si con el tiempo se prefiere unificar, se evalúa una
acción de contrato con transporte binario; hoy no agregar complejidad.

Commands/eventos propuestos (nombres a definir; errores como `ERR_*` +
`formatError()`):

| Superficie | Efecto |
|---|---|
| `dictado_start { field }` | Gate de módulo + `require_staff()`; valida `field ∈ {subjetivo, objetivo, evaluacion, plan}`; abre micrófono y sesión `"es"` |
| `dictado_stop` | Cierra la captura, corre `finish()` y emite el texto final |
| `dictado_cancel` | Corta y descarta audio/parciales sin emitir texto |
| evento `dictado://partial` | `{ field, text }` (texto aún no final) |
| evento `dictado://final` | `{ field, text }` (texto final para insertar) |
| evento `dictado://error` | `{ code, ... }` (`ERR_DICTADO_*`: micrófono, permiso, modelo, sesión) |

Una sola sesión de dictado a la vez. El modelo se carga en el primer uso
(en hilo de fondo, con estado "cargando modelo" en UI) o al habilitar el
módulo; decidir en implementación según latencia medida.

## 4. UX en `EntryForm`

- El botón de micrófono aparece **solo** cuando la categoría seleccionada
  es `SOAP_NOTE` (incluye el atajo `lockedCategory="SOAP_NOTE"` de la
  ficha), por cada textarea de S/O/A/P. No aparece en título ni en otros
  templates.
- Flujo: grabar (click para iniciar, click para detener; evaluar si
  push-to-talk o toggle en Fase 1) → parciales visibles → al detener se
  inserta el texto final en el campo: reemplaza selección si la hay o se
  inserta en el cursor; sigue siendo un `textarea` normal y editable.
- Estados visibles: grabando (tiempo/indicador), transcribiendo, modelo
  cargando, sin permiso de micrófono, modelo faltante. Cancelar descarta
  todo. Texto de ayuda: “Dictado en español · revisá antes de firmar”.
- **Nunca** auto-submit ni auto-firma: el submit sigue siendo el botón
  “Crear Entry” y la validación de campos requeridos de hoy.
- Al hacer **auto-lock**, `lock_vault`, logout, cambiar de paciente,
  desmontar el formulario o salir de la categoría SOAP: detener y cancelar
  el dictado, descartar buffers. No se suspende el auto-lock durante el
  dictado.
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

Mitigación post-v1 si hace falta: `set_context_phrases` con un glosario
clínico (términos de `entity_schema`/especialidad del profesional, a
definir con cuidado para no persistir datos de paciente).

## 8. Tests y CI

- **Rust**: tests unitarios del estado del dictado (una sesión a la vez,
  gate de módulo/rol, campo whitelist, `lang = "es"` fijo, stop/cancel/
  auto-lock descartan buffers, error claro si falta modelo/micrófono) sin
  requerir micrófono real; opcional un fixture PCM corto sintético para
  probar la ruta de inferencia.
- **Frontend**: tests de `EntryForm` con `invoke`/eventos mockeados: botón
  solo en SOAP, inserción en el campo correcto (cursor/selección),
  cancelar/error no rompe el formulario, no hay submit automático.
- **Modelo en CI**: no en el repo ni en el job estándar. Job opcional de
  smoke test que descarga el modelo fijado + `SHA-256` y lo cachea, para no
  inflar el CI ni depender de red en cada PR.
- Verificación completa de siempre (med/vet/Free, clippy `-D warnings`,
  tsc, vitest, `version:check`); actualizar baselines de `AGENTS.md` si
  cambian.

## 9. Plan de implementación y decisiones abiertas

**Fases**

- **Fase 1 — Backend del módulo**: feature `module-dictado`, estado del
  motor/modelo, captura `cpal`, sesión streaming, commands/eventos, errores
  `ERR_DICTADO_*` + `formatError()`, tests. `migrate` no-op. Incluye la
  validación temprana con micrófono real y español clínico (§7) antes de
  cerrar la fase.
- **Fase 2 — UI SOAP**: botón por textarea en `EntryForm`, estados,
  inserción, auto-lock/cancelación, tests de componente.
- **Fase 3 — Empaquetado**: fijar versión/SHA-256, descarga en release y
  `bundle.resources` (med/vet), avisos de licencia/atribución, checklist de
  release (perms de micrófono, smoke manual), nota de release.
- **Fase 4 (post-v1)**: sesgo contextual clínico, evaluación de
  `Transcription` vs streaming, eventual habilitación comercial del módulo
  (`docs/licensing.md`).

**Decisiones abiertas** (a cerrar durante Fase 1)

| Decisión | Opciones | Propuesta |
|---|---|---|
| Captura de audio | `cpal` en Rust vs `getUserMedia` en webview | `cpal` en Rust |
| Modo de grabación | Toggle vs push-to-talk | Toggle (evaluar en Fase 1) |
| Pasada | Streaming `Session` vs `Transcription` (push-to-talk) | Streaming; comparar en Fase 1 |
| Modelo | Bundle en release vs descarga on-demand | Bundle en release (offline) |
| Feature default | On vs off / módulo opcional | Módulo opcional; default a definir con costo de instalador |
| Perfiles | Solo Med vs Med + Vet | Med en v1; Vet a decidir |
| Formato | `tinypar` sí/no | Sin `tinypar` si los campos SOAP no lo necesitan |
| Borde del contrato | Commands propios del módulo vs `module_execute` JSON | Commands propios con feature flag (extensión documentada) |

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
