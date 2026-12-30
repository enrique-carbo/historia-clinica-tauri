// scripts/fetch-dictado-models.mjs
//
// Descarga y verifica los modelos del módulo de dictado (tinyasr):
//   - en-es-it-pt.tzf.gz  → en-es-it-pt.tzf  (~31 MiB gz, español incluido)
//   - silero_vad.onnx.gz  → silero_vad.onnx  (~1.9 MiB gz)
//
// Los modelos NO se commitean al repo (.gitignore). Para desarrollo:
//   node scripts/fetch-dictado-models.mjs
// escribe en `src-tauri/resources/dictado/` (el fallback de debug lo busca
// ahí). El release los empaqueta como `bundle.resources` (Fase 3).
//
// Verifica SHA-256 fijados: si el archivo remoto cambia, el script falla y
// hay que actualizar versión + hash explícitamente.

import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync } from "node:zlib";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = process.argv[2] ?? join(root, "src-tauri/resources/dictado");

// Modelos del commit c2e03f (compatible con tinyasr 0.1.0 de crates.io:
// el archivo es TZF3, soportado por 0.1.0).
const BASE = "https://raw.githubusercontent.com/dkaraush/tinyasr/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models";

const FILES = [
  {
    remote: "en-es-it-pt.tzf.gz",
    local: "en-es-it-pt.tzf",
    sha256: "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
  },
  {
    remote: "silero_vad.onnx.gz",
    local: "silero_vad.onnx",
    sha256: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
  },
];

async function main() {
  mkdirSync(outDir, { recursive: true });
  for (const file of FILES) {
    const url = `${BASE}/${file.remote}`;
    process.stdout.write(`Descargando ${file.remote}… `);
    const res = await fetch(url);
    if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
    const gz = Buffer.from(await res.arrayBuffer());
    const digest = createHash("sha256").update(gz).digest("hex");
    if (digest !== file.sha256) {
      throw new Error(
        `SHA-256 inesperado para ${file.remote}: ${digest} (esperado ${file.sha256})`,
      );
    }
    const raw = gunzipSync(gz);
    writeFileSync(join(outDir, file.local), raw);
    console.log(`ok (${(raw.length / 1024 / 1024).toFixed(1)} MiB)`);
  }
  console.log(`Modelos en ${outDir}`);
}

main().catch((err) => {
  console.error(err.message ?? err);
  process.exit(1);
});
