// src/hooks/useVaultLock.ts
//
// Cierre de bóveda compartido por el logout manual, el auto-lock y el
// restore (el backend de restore ya cerró llaves/sesión; acá limpiamos el
// estado del frontend).
import { invoke } from "@tauri-apps/api/core";
import { useAuthStore } from "../stores/useAuthStore";
import { useEntityStore } from "../stores/useEntityStore";
import { usePatientStore } from "../stores/usePatientStore";
import { useEntryStore } from "../stores/useEntryStore";
import { useBackupStore } from "../stores/useBackupStore";
import { useSeedStore } from "../stores/useSeedStore";
import { useAutoLockStore } from "../stores/useAutoLockStore";
import { useNavigationStore } from "../stores/useNavigationStore";
import { cancelDictadoQuiet } from "../utils/dictado";

/** Limpia todo el estado de sesión del frontend (no toca el backend). */
export function clearFrontendSession(): void {
  // Nunca dejar un dictado activo tras bloquear/cerrar sesión o restaurar.
  cancelDictadoQuiet();
  useAuthStore.getState().lockVault();

  useEntityStore.setState({
    entities: [],
    selectedEntity: null,
    isLoading: false,
    error: null,
  });
  usePatientStore.setState({ selected: null, isLoading: false, error: null });
  useEntryStore.setState({
    entries: [],
    selectedEntry: null,
    isLoading: false,
    isLoadingMore: false,
    error: null,
    page: 0,
    hasMore: false,
  });
  useBackupStore.setState({ status: null, isLoading: false });
  useSeedStore.getState().resetSeedStatus();
  useAutoLockStore.getState().resetSuspension();
  useNavigationStore.getState().closeDrawer();
}

/** Cierre manual: si el backend falla, no limpia el frontend (se informa). */
export async function lockVaultNow(): Promise<void> {
  // Cortar captura antes de pedir el bloqueo; no esperamos respuesta para
  // no demorar el cierre de la bóveda.
  cancelDictadoQuiet();
  await invoke("lock_vault");
  clearFrontendSession();
}

/** Cierre forzado (auto-lock): aunque falle el backend, bloquea la UI. */
export async function forceLockVaultNow(): Promise<void> {
  try {
    await lockVaultNow();
  } catch {
    clearFrontendSession();
  }
}
