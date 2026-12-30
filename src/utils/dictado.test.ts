import { describe, expect, it } from "vitest";
import {
  insertDictadoText,
  isDictadoField,
  SOAP_DICTADO_FIELDS,
} from "./dictado";

describe("dictado utils", () => {
  it("reconoce solo los cuatro campos SOAP", () => {
    for (const field of SOAP_DICTADO_FIELDS) {
      expect(isDictadoField(field)).toBe(true);
    }
    expect(isDictadoField("title")).toBe(false);
    expect(isDictadoField("")).toBe(false);
  });

  it("inserta texto en el cursor cuando no hay selección", () => {
    expect(insertDictadoText("Hola ", "mundo", 5, 5)).toBe("Hola mundo");
    expect(insertDictadoText("", "texto", 0, 0)).toBe("texto");
  });

  it("reemplaza la selección capturada", () => {
    expect(insertDictadoText("abc XYZ def", "Q", 4, 7)).toBe("abc Q def");
  });

  it("clampea índices fuera de rango y no toca si el texto está vacío", () => {
    expect(insertDictadoText("abc", "X", 99, 120)).toBe("abcX");
    expect(insertDictadoText("abc", "X", -5, 1)).toBe("Xbc");
    expect(insertDictadoText("abc", "", 1, 2)).toBe("abc");
  });
});
