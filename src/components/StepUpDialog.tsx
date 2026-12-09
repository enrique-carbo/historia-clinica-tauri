import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatError } from "../utils/errors";
import { Dialog } from "./ui/Dialog";
import { Input } from "./ui/Input";
import { Button } from "./ui/Button";
import { Alert } from "./ui/Alert";

interface StepUpDialogProps {
  title: string;
  description: string;
  /** Se ejecuta solo después de re-verificar la contraseña actual. */
  onConfirmed: () => void | Promise<void>;
  onClose: () => void;
}

/**
 * Step-up para acciones críticas (reset de contraseña, rotación de seed,
 * restore). La UI lo muestra; el backend exige el grant de 2 minutos que
 * concede `verify_current_password`.
 */
export function StepUpDialog({
  title,
  description,
  onConfirmed,
  onClose,
}: StepUpDialogProps) {
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);
    try {
      const ok = await invoke<boolean>("verify_current_password", { password });
      if (!ok) {
        setError("Contraseña incorrecta.");
        return;
      }
      // Referencia liberada tras usarse (no garantía de borrado en V8).
      setPassword("");
      await onConfirmed();
    } catch (err) {
      setError(formatError(err));
    } finally {
      setLoading(false);
    }
  };

  const handleClose = () => {
    setPassword("");
    onClose();
  };

  return (
    <Dialog title={title} onClose={handleClose} size="sm">
      <form onSubmit={handleSubmit} className="flex flex-col gap-4">
        <p className="text-sm text-text-secondary">{description}</p>
        <Input
          type="password"
          label="Tu contraseña actual"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          required
          autoFocus
          placeholder="••••••••"
        />
        {error && (
          <Alert variant="error" className="my-0">
            {error}
          </Alert>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" type="button" onClick={handleClose}>
            Cancelar
          </Button>
          <Button type="submit" isLoading={loading}>
            Confirmar
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
