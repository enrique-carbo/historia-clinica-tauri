// src/hooks/useAutoLock.ts
//
// Timer de inactividad de la bóveda. Avisa 60 s antes y, si el usuario no
// responde, ejecuta `onLock`. No bloquea durante operaciones largas
// (`withAutoLockSuspended`) ni cuenta como actividad el movimiento
// programático: solo eventos reales del usuario.
import { useEffect, useRef, useState } from "react";
import {
  AUTO_LOCK_WARNING_SECONDS,
  useAutoLockStore,
} from "../stores/useAutoLockStore";

const ACTIVITY_EVENTS = [
  "mousemove",
  "mousedown",
  "keydown",
  "touchstart",
  "scroll",
  "pointerdown",
] as const;

export type AutoLockAction = "none" | "warning" | "lock";

/** Función pura para testear la decisión sin timers ni DOM. */
export function computeAutoLockAction(
  idleMs: number,
  timeoutMs: number,
  warningMs: number,
): AutoLockAction {
  if (idleMs >= timeoutMs) return "lock";
  if (idleMs >= Math.max(0, timeoutMs - warningMs)) return "warning";
  return "none";
}

export function useAutoLock(enabled: boolean, onLock: () => void) {
  const minutes = useAutoLockStore((state) => state.minutes);
  const [warningSeconds, setWarningSeconds] = useState<number | null>(null);
  const lastActivity = useRef(Date.now());
  const locked = useRef(false);
  const onLockRef = useRef(onLock);
  onLockRef.current = onLock;

  useEffect(() => {
    if (!enabled) {
      setWarningSeconds(null);
      return;
    }

    lastActivity.current = Date.now();
    locked.current = false;

    const markActive = () => {
      lastActivity.current = Date.now();
      setWarningSeconds(null);
    };

    for (const event of ACTIVITY_EVENTS) {
      window.addEventListener(event, markActive, { passive: true });
    }

    const interval = window.setInterval(() => {
      if (useAutoLockStore.getState().suspendCount > 0) {
        // Operación larga en curso: el usuario está esperando, no se bloquea.
        lastActivity.current = Date.now();
        setWarningSeconds(null);
        return;
      }

      const timeoutMs = minutes * 60_000;
      const idleMs = Date.now() - lastActivity.current;
      const action = computeAutoLockAction(
        idleMs,
        timeoutMs,
        AUTO_LOCK_WARNING_SECONDS * 1000,
      );

      if (action === "lock") {
        if (!locked.current) {
          locked.current = true;
          setWarningSeconds(null);
          onLockRef.current();
        }
        return;
      }

      if (action === "warning") {
        const remaining = Math.max(0, timeoutMs - idleMs);
        setWarningSeconds(Math.ceil(remaining / 1000));
      } else {
        setWarningSeconds(null);
      }
    }, 1000);

    return () => {
      window.clearInterval(interval);
      for (const event of ACTIVITY_EVENTS) {
        window.removeEventListener(event, markActive);
      }
    };
  }, [enabled, minutes]);

  return {
    warningSeconds,
    stayActive: () => {
      lastActivity.current = Date.now();
      setWarningSeconds(null);
    },
  };
}
