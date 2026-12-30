// Ciclo de vida del dictado en el frontend: inicio/parada/cancelación y
// suscripción a los eventos `dictado:*` del backend.
//
// Una sola sesión activa. El texto final se entrega con la selección
// capturada al iniciar (el form decide cómo insertarlo); nunca se envía el
// formulario ni se firma una entry desde acá.

import { useCallback, useEffect, useRef, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { formatError } from "../utils/errors";
import {
  cancelDictado,
  cancelDictadoQuiet,
  DICTADO_EVENTS,
  startDictado,
  stopDictado,
  type DictadoErrorEvent,
  type DictadoTextEvent,
  type SoapDictadoField,
} from "../utils/dictado";

export type DictadoStatus = "starting" | "recording" | "stopping";

export interface DictadoSelection {
  start: number;
  end: number;
}

export interface DictadoActive {
  field: SoapDictadoField;
  status: DictadoStatus;
  partial: string;
  selection: DictadoSelection;
}

interface UseDictadoOptions {
  enabled: boolean;
  onFinal: (
    field: SoapDictadoField,
    text: string,
    selection: DictadoSelection,
  ) => void;
}

export function useDictado({ enabled, onFinal }: UseDictadoOptions) {
  const [active, setActive] = useState<DictadoActive | null>(null);
  const [error, setError] = useState<string | null>(null);
  const activeRef = useRef<DictadoActive | null>(null);
  const finalRef = useRef(onFinal);
  finalRef.current = onFinal;

  const updateActive = useCallback((next: DictadoActive | null) => {
    activeRef.current = next;
    setActive(next);
  }, []);

  useEffect(() => {
    if (!enabled) return;
    let disposed = false;
    const unlisteners: UnlistenFn[] = [];

    const subscribe = <T,>(name: string, handler: (payload: T) => void) => {
      listen<T>(name, (event) => handler(event.payload))
        .then((unlisten) => {
          if (disposed) unlisten();
          else unlisteners.push(unlisten);
        })
        .catch(() => {
          // Sin backend Tauri (tests/entorno sin runtime): no hay eventos.
        });
    };

    subscribe<DictadoTextEvent>(DICTADO_EVENTS.partial, (payload) => {
      const current = activeRef.current;
      if (!current || current.field !== payload.field) return;
      updateActive({
        ...current,
        status: current.status === "starting" ? "recording" : current.status,
        partial: payload.text,
      });
    });

    subscribe<DictadoTextEvent>(DICTADO_EVENTS.final, (payload) => {
      const current = activeRef.current;
      if (!current || current.field !== payload.field) return;
      updateActive(null);
      finalRef.current(current.field, payload.text, current.selection);
    });

    subscribe<DictadoErrorEvent>(DICTADO_EVENTS.error, (payload) => {
      const current = activeRef.current;
      if (!current || current.field !== payload.field) return;
      updateActive(null);
      setError(formatError(payload));
    });

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [enabled, updateActive]);

  // Si el módulo o la categoría dejan de estar habilitados, cortar ya.
  useEffect(() => {
    if (!enabled && activeRef.current) {
      activeRef.current = null;
      setActive(null);
      cancelDictadoQuiet();
    }
  }, [enabled]);

  // Al desmontar el formulario, nunca dejar el micrófono abierto.
  useEffect(
    () => () => {
      if (activeRef.current) {
        activeRef.current = null;
        cancelDictadoQuiet();
      }
    },
    [],
  );

  const start = useCallback(
    async (field: SoapDictadoField, selection: DictadoSelection) => {
      if (!enabled || activeRef.current) return;
      setError(null);
      updateActive({
        field,
        status: "starting",
        partial: "",
        selection,
      });
      try {
        await startDictado(field);
      } catch (err) {
        // TS estrecha `activeRef.current` a null tras el guard inicial; el
        // valor real pudo cambiar durante el await (cancelación).
        const current = activeRef.current as DictadoActive | null;
        if (current?.field === field) {
          updateActive(null);
          setError(formatError(err));
        }
      }
    },
    [enabled, updateActive],
  );

  const stop = useCallback(async () => {
    const current = activeRef.current;
    if (!current || current.status === "stopping") return;
    updateActive({ ...current, status: "stopping" });
    try {
      await stopDictado();
    } catch (err) {
      updateActive(null);
      setError(formatError(err));
    }
  }, [updateActive]);

  const cancel = useCallback(async () => {
    if (!activeRef.current) return;
    updateActive(null);
    try {
      await cancelDictado();
    } catch (err) {
      setError(formatError(err));
    }
  }, [updateActive]);

  const clearError = useCallback(() => setError(null), []);

  return { active, error, clearError, start, stop, cancel };
}
