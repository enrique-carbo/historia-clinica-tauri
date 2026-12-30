// Cliente frontend del módulo de dictado (`docs/MODULES/module-dictado-v1.md`).
//
// Extensión de Ruta 1: commands/eventos propios (no `module_execute`) porque
// el streaming de audio no encaja en JSON. El audio y la inferencia viven en
// Rust; acá solo se dispara el ciclo y se manejan texto parcial/final.

import { invoke } from "@tauri-apps/api/core";

export const DICTADO_MODULE_ID = "dictado";

export const DICTADO_EVENTS = {
  partial: "dictado:partial",
  final: "dictado:final",
  error: "dictado:error",
} as const;

/** Whitelist cerrada de campos SOAP habilitados (espejo de `SOAP_FIELDS`). */
export const SOAP_DICTADO_FIELDS = [
  "subjetivo",
  "objetivo",
  "evaluacion",
  "plan",
] as const;

export type SoapDictadoField = (typeof SOAP_DICTADO_FIELDS)[number];

export interface DictadoTextEvent {
  field: string;
  text: string;
}

export interface DictadoErrorEvent {
  field: string;
  code: string;
  params?: Record<string, string>;
}

export function isDictadoField(field: string): field is SoapDictadoField {
  return (SOAP_DICTADO_FIELDS as readonly string[]).includes(field);
}

export async function startDictado(field: SoapDictadoField): Promise<void> {
  await invoke("dictado_start", { field });
}

export async function stopDictado(): Promise<void> {
  await invoke("dictado_stop");
}

export async function cancelDictado(): Promise<void> {
  await invoke("dictado_cancel");
}

/** Cancelación best-effort para desmontaje/bloqueo (no propaga errores). */
export function cancelDictadoQuiet(): void {
  void cancelDictado().catch(() => {});
}

/**
 * Inserta el texto dictado reemplazando la selección capturada al iniciar
 * (si no había selección, inserta en el cursor). Clampea índices fuera de
 * rango por si el contenido cambió durante la grabación.
 */
export function insertDictadoText(
  existing: string,
  inserted: string,
  start: number,
  end: number,
): string {
  if (!inserted) return existing;
  const from = Math.max(0, Math.min(start, existing.length));
  const to = Math.max(from, Math.min(end, existing.length));
  return existing.slice(0, from) + inserted + existing.slice(to);
}
