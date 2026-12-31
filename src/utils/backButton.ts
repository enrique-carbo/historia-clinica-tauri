// Manejo del botón "atrás" de Android (Fase 1 tablet, docs/mobile-tablet.md).
//
// Stack LIFO de handlers registrados por overlays (Drawer, Dialog, formularios):
// el botón atrás cierra primero lo que esté arriba. Si no hay handlers
// registrados, no escuchamos el evento y Android conserva su comportamiento
// normal (salir de la app). El listener de Tauri se registra solo mientras
// haya handlers activos y solo en Android.

import { useEffect, useRef } from "react";
import { onBackButtonPress } from "@tauri-apps/api/app";

type BackHandler = () => void;

const handlers: BackHandler[] = [];
let listener: { unregister: () => void | Promise<void> } | null = null;
let listenerStarting: Promise<void> | null = null;

function isAndroid(): boolean {
  return typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);
}

function dispatchBack(): void {
  const top = handlers[handlers.length - 1];
  top?.();
}

function unregisterListener(): void {
  const current = listener;
  listener = null;
  if (!current) return;
  try {
    void current.unregister();
  } catch {
    // ignore
  }
}

function syncListener(): void {
  if (!isAndroid()) return;

  if (handlers.length > 0) {
    if (!listener && !listenerStarting) {
      listenerStarting = onBackButtonPress(() => dispatchBack())
        .then((registered) => {
          listenerStarting = null;
          if (handlers.length > 0) {
            listener = registered;
          } else {
            try {
              void registered.unregister();
            } catch {
              // ignore
            }
          }
        })
        .catch(() => {
          // Sin runtime Android/auth: comportamiento normal.
          listenerStarting = null;
        });
    }
    return;
  }

  unregisterListener();
}

export function registerBackHandler(handler: BackHandler): () => void {
  handlers.push(handler);
  syncListener();

  let removed = false;
  return () => {
    if (removed) return;
    removed = true;
    const index = handlers.lastIndexOf(handler);
    if (index !== -1) handlers.splice(index, 1);
    syncListener();
  };
}

/** Hook para que un modal/overlay responda al botón atrás de Android. */
export function useBackHandler(handler: () => void, enabled = true): void {
  const handlerRef = useRef(handler);
  handlerRef.current = handler;

  useEffect(() => {
    if (!enabled) return;
    return registerBackHandler(() => handlerRef.current());
  }, [enabled]);
}

/** Simula una pulsación de "atrás" (tests). Devuelve true si algo la consumió. */
export function triggerBackForTests(): boolean {
  if (handlers.length === 0) return false;
  dispatchBack();
  return true;
}

/** Limpia el stack y el listener entre tests. */
export function resetBackHandlersForTests(): void {
  handlers.length = 0;
  unregisterListener();
  listenerStarting = null;
}
