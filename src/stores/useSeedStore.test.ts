// src/stores/useSeedStore.test.ts
//
// El estado de la seed es de la instalación y lo manda el backend
// (`seed_status`), no localStorage. Si la consulta falla, la app no debe
// bloquearse forzando un setup a ciegas.

import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import { useSeedStore } from "./useSeedStore";

function resetStore() {
  useSeedStore.setState({
    isSeedConfigured: false,
    wordCount: null,
    seedFormat: null,
    seedStatusLoaded: false,
    isLoading: false,
  });
}

describe("useSeedStore", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    resetStore();
  });

  it("toma el estado configurado del backend", async () => {
    invokeMock.mockResolvedValue({
      configured: true,
      word_count: 6,
      format: "fichio-6",
      created_at: "2026-01-01T00:00:00+00:00",
    });

    await useSeedStore.getState().refreshSeedStatus();

    expect(invokeMock).toHaveBeenCalledWith("seed_status");
    const state = useSeedStore.getState();
    expect(state.isSeedConfigured).toBe(true);
    expect(state.wordCount).toBe(6);
    expect(state.seedFormat).toBe("fichio-6");
    expect(state.seedStatusLoaded).toBe(true);
    expect(state.isLoading).toBe(false);
  });

  it("refleja una instalación sin seed configurada", async () => {
    invokeMock.mockResolvedValue({
      configured: false,
      word_count: null,
      format: null,
      created_at: null,
    });

    await useSeedStore.getState().refreshSeedStatus();

    const state = useSeedStore.getState();
    expect(state.isSeedConfigured).toBe(false);
    expect(state.seedStatusLoaded).toBe(true);
  });

  it("no bloquea la app si falla seed_status", async () => {
    invokeMock.mockRejectedValue(new Error("sin sesión"));

    await useSeedStore.getState().refreshSeedStatus();

    const state = useSeedStore.getState();
    // Fail-open: no forzar un setup que podría chocar con un master wrap.
    expect(state.isSeedConfigured).toBe(true);
    expect(state.seedStatusLoaded).toBe(true);
    expect(state.isLoading).toBe(false);
  });
});
