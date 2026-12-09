// src/stores/useAutoLockStore.ts
//
// Preferencia de bloqueo por inactividad. Es una preferencia de producto (no
// un secreto): persiste en localStorage. `suspendCount` es solo de runtime y
// permite pausar el timer durante operaciones largas (export, backup,
// restore) para no cortar el trabajo del usuario.
import { create } from "zustand";
import { persist } from "zustand/middleware";

export const AUTO_LOCK_OPTIONS = [5, 10, 15, 30, 60] as const;
export const DEFAULT_AUTO_LOCK_MINUTES = 15;
export const AUTO_LOCK_WARNING_SECONDS = 60;

export function clampAutoLockMinutes(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_AUTO_LOCK_MINUTES;
  return Math.min(60, Math.max(1, Math.round(value)));
}

interface AutoLockState {
  minutes: number;
  setMinutes: (minutes: number) => void;
  suspendCount: number;
  suspend: () => void;
  resume: () => void;
  resetSuspension: () => void;
}

export const useAutoLockStore = create<AutoLockState>()(
  persist(
    (set) => ({
      minutes: DEFAULT_AUTO_LOCK_MINUTES,
      setMinutes: (minutes) => set({ minutes: clampAutoLockMinutes(minutes) }),

      suspendCount: 0,
      suspend: () =>
        set((state) => ({ suspendCount: state.suspendCount + 1 })),
      resume: () =>
        set((state) => ({ suspendCount: Math.max(0, state.suspendCount - 1) })),
      resetSuspension: () => set({ suspendCount: 0 }),
    }),
    {
      name: "fichio-auto-lock",
      partialize: (state) => ({ minutes: state.minutes }),
    },
  ),
);

/**
 * Envuelve una operación larga para que el auto-lock no bloquee la bóveda
 * mientras corre (ej. exportar una historia o restaurar un respaldo).
 */
export async function withAutoLockSuspended<T>(
  operation: () => Promise<T>,
): Promise<T> {
  useAutoLockStore.getState().suspend();
  try {
    return await operation();
  } finally {
    useAutoLockStore.getState().resume();
  }
}
