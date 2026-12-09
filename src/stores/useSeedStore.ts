// src/stores/useSeedStore.ts
//
// La frase semilla es de la instalación, no del usuario: su estado se lee
// del backend (`seed_status`), que mira `.data_key.master` en disco. Antes
// vivía en localStorage, lo que hacía que limpiar el storage volviera a
// pedir el setup (y pudiera sobrescribir la frase vieja).
import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";

/** Respuesta de `seed_status` (snake_case, igual que el resto de los DTOs). */
export interface SeedStatus {
  configured: boolean;
  word_count: number | null;
  format: string | null;
  created_at: string | null;
}

interface SeedState {
  isSeedConfigured: boolean;
  wordCount: number | null;
  seedFormat: string | null;
  /** `true` cuando ya se consultó el backend (evita forzar el setup a ciegas). */
  seedStatusLoaded: boolean;
  isLoading: boolean;
  refreshSeedStatus: () => Promise<void>;
  setSeedConfigured: (value: boolean) => void;
  resetSeedStatus: () => void;
}

export const useSeedStore = create<SeedState>((set) => ({
  isSeedConfigured: false,
  wordCount: null,
  seedFormat: null,
  seedStatusLoaded: false,
  isLoading: false,

  refreshSeedStatus: async () => {
    set({ isLoading: true });
    try {
      const status = await invoke<SeedStatus>("seed_status");
      set({
        isSeedConfigured: status.configured,
        wordCount: status.word_count,
        seedFormat: status.format,
        seedStatusLoaded: true,
        isLoading: false,
      });
    } catch {
      // Fail-open: si el status no está disponible, no bloqueamos la app
      // forzando un setup que podría chocar con un master wrap existente.
      // El administrador siempre tiene el panel de Frase Semilla.
      set({
        isSeedConfigured: true,
        seedStatusLoaded: true,
        isLoading: false,
      });
    }
  },

  setSeedConfigured: (value) =>
    set({ isSeedConfigured: value, seedStatusLoaded: true }),

  resetSeedStatus: () =>
    set({
      isSeedConfigured: false,
      wordCount: null,
      seedFormat: null,
      seedStatusLoaded: false,
      isLoading: false,
    }),
}));
