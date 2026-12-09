import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import { AdminAuditPanel } from "./AdminAuditPanel";

function mockInvoke(chain: unknown, rows: unknown[] = []) {
  invokeMock.mockImplementation((cmd: string) => {
    if (cmd === "list_audit_log") return Promise.resolve(rows);
    if (cmd === "verify_audit_chain") return Promise.resolve(chain);
    return Promise.reject(new Error(`unexpected ${cmd}`));
  });
}

describe("AdminAuditPanel", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("muestra la cadena verificada", async () => {
    mockInvoke({
      ok: true,
      count: 2,
      head: "abc",
      broken_at: null,
      reason: null,
    });

    render(<AdminAuditPanel />);

    expect(
      await screen.findByText(/Cadena de auditoría verificada \(2 eventos\)/),
    ).toBeTruthy();
  });

  it("muestra el evento donde se rompe la cadena", async () => {
    mockInvoke({
      ok: false,
      count: 3,
      head: "",
      broken_at: 2,
      reason: "el hash del evento no coincide con su contenido",
    });

    render(<AdminAuditPanel />);

    expect(
      await screen.findByText(/Cadena rota en el evento #2/),
    ).toBeTruthy();
  });

  it("no rompe el listado si falla la verificación", async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "list_audit_log") return Promise.resolve([]);
      if (cmd === "verify_audit_chain") return Promise.reject(new Error("boom"));
      return Promise.reject(new Error(`unexpected ${cmd}`));
    });

    render(<AdminAuditPanel />);

    expect(await screen.findByText(/No se pudo verificar/)).toBeTruthy();
    expect(
      await screen.findByText("Sin eventos registrados."),
    ).toBeTruthy();
  });
});
