// src/utils/errors.test.ts
//
// Contrato del backend: `invoke` rechaza con `{ code, params? }` y el texto
// del usuario sale de este diccionario. Los rechazos legacy (string, Error)
// se muestran tal cual para no romper helpers/tests que todavía los usan.

import { describe, expect, it } from "vitest";
import {
  errorCode,
  formatError,
  isErrorCode,
  parseCommandError,
} from "./errors";

describe("formatError", () => {
  it("traduce un código conocido", () => {
    expect(formatError({ code: "ERR_WRONG_PASSWORD" })).toBe(
      "Contraseña incorrecta.",
    );
  });

  it("traduce el acceso denegado a una ficha ajena", () => {
    expect(formatError({ code: "ERR_ENTITY_ACCESS_DENIED" })).toBe(
      "No tenés acceso a esta ficha.",
    );
  });

  it("traduce el gate de staff", () => {
    expect(formatError({ code: "ERR_STAFF_REQUIRED" })).toBe(
      "Esta acción requiere una cuenta de personal (no paciente).",
    );
  });

  it("indica cuánto esperar cuando el login está throttleado", () => {
    expect(
      formatError({ code: "ERR_LOGIN_THROTTLED", params: { retry_after: "30" } }),
    ).toContain("30 segundos");
  });

  it("explica que hace falta step-up", () => {
    expect(formatError({ code: "ERR_STEP_UP_REQUIRED" })).toContain(
      "confirmá tu contraseña",
    );
  });

  it("explica un respaldo con auditoría alterada", () => {
    expect(
      formatError({
        code: "ERR_BACKUP_AUDIT_INVALID",
        params: { reason: "head no coincide" },
      }),
    ).toContain("cadena de auditoría");
  });

  it("traduce los errores del módulo de dictado", () => {
    expect(formatError({ code: "ERR_DICTADO_MODEL_MISSING" })).toContain(
      "modelo de dictado",
    );
    expect(
      formatError({
        code: "ERR_DICTADO_MICROPHONE",
        params: { detail: "PermissionDenied" },
      }),
    ).toContain("PermissionDenied");
    expect(formatError({ code: "ERR_DICTADO_ALREADY_ACTIVE" })).toContain(
      "dictado en curso",
    );
  });

  it("explica el documento duplicado", () => {
    expect(formatError({ code: "ERR_DUPLICATE_PATIENT" })).toContain(
      "documento de identidad",
    );
  });

  it("explica que la seed ya está configurada", () => {
    expect(formatError({ code: "ERR_SEED_ALREADY_CONFIGURED" })).toContain(
      "ya está configurada",
    );
  });

  it("interpola los parámetros del backend", () => {
    expect(
      formatError({ code: "ERR_PASSWORD_TOO_SHORT", params: { min: "10" } }),
    ).toBe("La contraseña debe tener al menos 10 caracteres.");
  });

  it("usa el detalle técnico como fallback de ERR_INTERNAL", () => {
    expect(
      formatError({
        code: "ERR_INTERNAL",
        params: { detail: "Lock poisoned" },
      }),
    ).toContain("Lock poisoned");
  });

  it("ERR_INTERNAL sin detalle no filtra nada raro", () => {
    expect(formatError({ code: "ERR_INTERNAL" })).toBe(
      "Ocurrió un error inesperado.",
    );
  });

  it("un código desconocido cae al detalle o al propio código", () => {
    expect(formatError({ code: "ERR_FUTURO", params: { detail: "x" } })).toBe("x");
    expect(formatError({ code: "ERR_FUTURO" })).toBe("ERR_FUTURO");
  });

  it("muestra tal cual los rechazos legacy (string y Error)", () => {
    expect(formatError("boom")).toBe("boom");
    expect(formatError(new Error("falló"))).toBe("falló");
  });

  it("no devuelve [object Object] para objetos sin code", () => {
    expect(formatError({ detalle: "algo" })).toBe(
      "Ocurrió un error inesperado.",
    );
  });
});

describe("errorCode / isErrorCode / parseCommandError", () => {
  it("extrae el código y los params", () => {
    expect(parseCommandError({ code: "ERR_X", params: { a: "1" } })).toEqual({
      code: "ERR_X",
      params: { a: "1" },
    });
    expect(errorCode({ code: "ERR_X" })).toBe("ERR_X");
  });

  it("devuelve null para rechazos que no son del backend", () => {
    expect(parseCommandError("boom")).toBeNull();
    expect(parseCommandError(null)).toBeNull();
    expect(errorCode(new Error("x"))).toBeNull();
  });

  it("compara códigos sin mirar el texto traducido", () => {
    expect(isErrorCode({ code: "SEED_REQUIRED" }, "SEED_REQUIRED")).toBe(true);
    expect(isErrorCode("SEED_REQUIRED", "SEED_REQUIRED")).toBe(false);
  });
});
