import { Dialog } from "./ui/Dialog";
import { Button } from "./ui/Button";

interface AutoLockWarningProps {
  seconds: number;
  onStay: () => void;
  onLock: () => void;
}

/**
 * Aviso previo al bloqueo por inactividad. Cualquier actividad del usuario
 * lo cierra (el hook escucha mousemove/keydown/etc.); los botones cubren el
 * caso de teclado/lector de pantalla.
 */
export function AutoLockWarning({
  seconds,
  onStay,
  onLock,
}: AutoLockWarningProps) {
  return (
    <Dialog title="Bloqueo por inactividad" onClose={onStay} size="sm">
      <div className="flex flex-col gap-4">
        <p className="text-sm text-text-secondary">
          La bóveda se bloqueará en{" "}
          <strong className="text-text-primary">{seconds} s</strong> por
          inactividad. Se cerrarán la sesión y las llaves en memoria.
        </p>
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={onStay}>
            Sigo acá
          </Button>
          <Button variant="danger" onClick={onLock}>
            Bloquear ahora
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
