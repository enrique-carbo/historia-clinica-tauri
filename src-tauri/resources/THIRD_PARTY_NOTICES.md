# Avisos de terceros — Fichio Care / Fichio Vet

Este documento resume las dependencias de terceros con obligaciones de
atribución o licencia que se distribuyen en los binarios/instaladores.

## Dictado por voz (módulo `module-dictado`)

### tinyasr (crate 0.1.0, crates.io)

- Uso: motor de reconocimiento de voz on-device (`tinyasr = "0.1.0"`).
- Licencia: **GPL-3.0-or-later** (texto completo en
  `resources/licenses/tinyasr-0.1.0-GPL-3.0-or-later.txt`).
- Proyecto: <https://github.com/dkaraush/tinyasr>.
- Nota de compatibilidad: Fichio Care se distribuye bajo **AGPL-3.0-or-later**;
  GPL-3.0-or-later es compatible con AGPL-3.0-or-later para la combinación
  en este programa.

### Modelos tinyasr (`en-es-it-pt.tzf` y `silero_vad.onnx`)

- Uso: modelo de reconocimiento multilingüe (español incluido) y VAD.
- Licencia de los modelos: **Apache-2.0** (texto en
  `resources/licenses/tinyasr-models-APACHE-2.0.txt`), tomados del repositorio
  tinyasr (commit `c2e03f26442ab2e4b9e14c3919a85eede2f86d84`).
- Los modelos fueron entrenados principalmente sobre **YODAS v3** (ESPnet,
  **CC BY 3.0**), un corpus de audio de YouTube con licencias Creative
  Commons; ver la tarjeta del dataset para atribución por fuente:
  <https://huggingface.co/datasets/espnet/yodas3>.
- La detección de actividad de voz (VAD) usa **Silero VAD** (MIT, texto en
  `resources/licenses/silero-vad-MIT.txt`):
  <https://github.com/snakers4/silero-vad>.

### Verificación de integridad

El script `scripts/fetch-dictado-models.mjs` (`pnpm fetch:dictado`) descarga
los modelos desde el commit fijado de tinyasr y verifica su SHA-256 antes de
descomprimirlos; el workflow de release los incluye como `resources` de la
app. Los archivos de modelo no se guardan en el repositorio.
