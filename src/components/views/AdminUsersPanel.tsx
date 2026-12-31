import { CloseButton } from "../ui/CloseButton";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatError } from "../../utils/errors";
import { Button } from "../ui/Button";
import { Alert } from "../ui/Alert";
import { Input } from "../ui/Input";
import { useAuthStore } from "../../stores/useAuthStore";
import { formatDateTime } from "../../utils/dateUtils";
import { StepUpDialog } from "../StepUpDialog";
import { Dialog } from "../ui/Dialog";
import { ChevronDown } from "lucide-react";

interface UserRow {
  id: string;
  username: string;
  role: string;
  is_active: boolean;
  created_at: string;
  last_login_at: string | null;
}

const ROLE_LABELS: Record<string, string> = {
  administrador: "Administrador",
  asistente: "Asistente",
  profesional: "Profesional",
  paciente: "Paciente",
};

const ROLE_BADGE: Record<string, string> = {
  administrador: "bg-purple-900/90 text-purple-300 border-purple-700/50",
  asistente: "bg-sky-900/90 text-sky-300 border-sky-700/50",
  profesional: "bg-blue-900/90 text-blue-300 border-blue-700/50",
  paciente: "bg-surface-raised text-text-primary border-border-strong",
};

export function AdminUsersPanel() {
  const { activeUser } = useAuthStore();
  const [users, setUsers] = useState<UserRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [showCreate, setShowCreate] = useState(false);
  const [newUsername, setNewUsername] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [newRole, setNewRole] = useState("profesional");
  const [creating, setCreating] = useState(false);

  const [resetTarget, setResetTarget] = useState<UserRow | null>(null);
  const [resetPassword, setResetPassword] = useState("");
  const [resetting, setResetting] = useState(false);
  const [stepUpOpen, setStepUpOpen] = useState(false);

  const load = async () => {
    try {
      setUsers(await invoke<UserRow[]>("list_users"));
      setError(null);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    setCreating(true);
    setNotice(null);
    setError(null);
    try {
      await invoke("admin_create_user", {
        username: newUsername.trim(),
        passwordPlain: newPassword,
        role: newRole,
      });
      setNotice(`Usuario «${newUsername.trim()}» creado.`);
      setNewUsername("");
      setNewPassword("");
      setNewRole("profesional");
      setShowCreate(false);
      await load();
    } catch (err) {
      setError(formatError(err));
    } finally {
      setCreating(false);
    }
  };

  const handleToggleActive = async (user: UserRow) => {
    setNotice(null);
    setError(null);
    try {
      await invoke("set_user_active", { userId: user.id, active: !user.is_active });
      setNotice(
        `Usuario «${user.username}» ${user.is_active ? "desactivado" : "activado"}.`
      );
      await load();
    } catch (err) {
      setError(formatError(err));
    }
  };

  const handleReset = (e: React.FormEvent) => {
    e.preventDefault();
    if (!resetTarget) return;
    setError(null);
    // El reset es destructivo: primero se confirma con la contraseña actual.
    setStepUpOpen(true);
  };

  const performReset = async () => {
    if (!resetTarget) return;
    setResetting(true);
    setError(null);
    try {
      await invoke("admin_reset_password", {
        targetUserId: resetTarget.id,
        newPassword: resetPassword,
      });
      setNotice(
        `Contraseña de «${resetTarget.username}» reseteada. Debe usar la contraseña nueva para entrar.`
      );
      setStepUpOpen(false);
      setResetTarget(null);
      setResetPassword("");
      await load();
    } finally {
      setResetting(false);
    }
  };

  return (
    <div className="max-w-5xl mx-auto flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-semibold text-text-primary">Gestión de Usuarios</h2>
          <p className="text-xs text-text-muted mt-1">
            Alta, baja lógica y recuperación de contraseñas. El historial nunca se
            borra.
          </p>
        </div>
        <Button onClick={() => setShowCreate((v) => !v)}>
          {showCreate ? "Cancelar" : "+ Nuevo usuario"}
        </Button>
      </div>

      {error && (
        <Alert variant="error" className="my-0">
          <div className="flex justify-between gap-4">
            <span>{error}</span>
            <CloseButton onClick={() => setError(null)} />
          </div>
        </Alert>
      )}
      {notice && (
        <Alert variant="success" className="my-0">
          <div className="flex justify-between gap-4">
            <span>{notice}</span>
            <CloseButton onClick={() => setNotice(null)} />
          </div>
        </Alert>
      )}

      {/* Alta de usuarios */}
      {showCreate && (
        <form
          onSubmit={handleCreate}
          className="bg-surface border border-border rounded-xl p-5 flex flex-col gap-4"
        >
          <h3 className="text-sm font-bold text-text-primary uppercase tracking-wide">
            Nuevo usuario
          </h3>
          <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
            <Input
              type="text"
              label="Usuario"
              value={newUsername}
              onChange={(e) => setNewUsername(e.target.value)}
              required
              placeholder="ej: dra.perez"
            />
            <Input
              type="password"
              label="Contraseña"
              value={newPassword}
              onChange={(e) => setNewPassword(e.target.value)}
              required
              minLength={8}
              placeholder="mínimo 8 caracteres"
            />
            <div className="relative">
              <label
                htmlFor="new-user-role"
                className="block text-xs text-text-muted mb-1 font-semibold"
              >
                Rol
              </label>
              <select
                id="new-user-role"
                value={newRole}
                onChange={(e) => setNewRole(e.target.value)}
                className="w-full bg-field text-text-primary border border-border rounded px-3 py-2.5 pr-8 text-sm focus:outline-none focus:ring-1 focus:ring-focus appearance-none"
              >
                <option value="profesional">
                  Profesional (médico, enfermero, kinesiólogo, etc. — SOAP)
                </option>
                <option value="asistente">Asistente (Recepción / Altas)</option>
                <option value="administrador">Administrador (Gestión técnica)</option>
                <option value="paciente">Paciente</option>
              </select>
              <div className="pointer-events-none absolute inset-y-0 right-0 flex items-center pr-3 top-7">
                <ChevronDown size={16} className="text-text-muted" aria-hidden="true" />
              </div>
            </div>
          </div>
          <div className="flex justify-end">
            <Button type="submit" isLoading={creating}>
              Crear usuario
            </Button>
          </div>
        </form>
      )}

      {/* Listado */}
      <div className="bg-surface border border-border rounded-xl overflow-hidden">
        {loading ? (
          <div className="p-6 flex items-center gap-2 text-sm text-text-muted">
            <span className="animate-spin inline-block h-4 w-4 rounded-full border-b-2 border-focus"></span>
            Cargando usuarios…
          </div>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full min-w-[720px] text-sm">
            <thead>
              <tr className="border-b border-border text-left text-xs uppercase tracking-wider text-text-muted">
                <th className="px-4 py-3">Usuario</th>
                <th className="px-4 py-3">Rol</th>
                <th className="px-4 py-3">Estado</th>
                <th className="px-4 py-3">Último acceso</th>
                <th className="px-4 py-3 text-right">Acciones</th>
              </tr>
            </thead>
            <tbody>
              {users.map((u) => {
                const isSelf = u.id === activeUser?.user_id;
                return (
                  <tr
                    key={u.id}
                    className={`border-b border-border/60 last:border-0 ${
                      u.is_active ? "" : "opacity-50"
                    }`}
                  >
                    <td className="px-4 py-3 font-medium text-text-primary">
                      {u.username}
                      {isSelf && (
                        <span className="ml-2 text-[10px] text-text-muted uppercase">
                          (vos)
                        </span>
                      )}
                    </td>
                    <td className="px-4 py-3">
                      <span
                        className={`inline-block text-[10px] font-bold uppercase border px-1.5 py-0.5 rounded ${
                          ROLE_BADGE[u.role] || ROLE_BADGE.paciente
                        }`}
                      >
                        {ROLE_LABELS[u.role] || u.role}
                      </span>
                    </td>
                    <td className="px-4 py-3">
                      <span
                        className={`text-xs font-semibold ${
                          u.is_active ? "text-emerald-600" : "text-red-600"
                        }`}
                      >
                        ● {u.is_active ? "Activo" : "Desactivado"}
                      </span>
                    </td>
                    <td className="px-4 py-3 text-text-secondary">
                      {formatDateTime(u.last_login_at)}
                    </td>
                    <td className="px-4 py-3 text-right">
                      <div className="inline-flex flex-wrap justify-end gap-2">
                        <button
                          onClick={() => handleToggleActive(u)}
                          disabled={isSelf}
                          title={
                            isSelf
                              ? "No podés desactivar tu propia cuenta"
                              : u.is_active
                                ? "Desactivar (baja lógica)"
                                : "Reactivar"
                          }
                          className="px-3 py-2 min-h-10 text-xs font-semibold rounded border border-border-strong text-text-primary hover:bg-surface-raised disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
                        >
                          {u.is_active ? "Desactivar" : "Activar"}
                        </button>
                        <button
                          onClick={() => {
                            setResetTarget(u);
                            setResetPassword("");
                            setError(null);
                          }}
                          disabled={isSelf}
                          title={
                            isSelf
                              ? "Usá «Cambiar contraseña» desde tu perfil"
                              : "Resetear contraseña (vault regenerado)"
                          }
                          className="px-3 py-2 min-h-10 text-xs font-semibold rounded border border-amber-800 text-amber-600 hover:bg-amber-900/20 disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
                        >
                          Reset contraseña
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
              {users.length === 0 && (
                <tr>
                  <td colSpan={5} className="px-4 py-6 text-center text-text-muted">
                    No hay usuarios.
                  </td>
                </tr>
              )}
            </tbody>
            </table>
          </div>
        )}
      </div>

      {/* Modal de reset de contraseña (Dialog compartido: foco, Escape,
          backdrop y botón atrás de Android) */}
      {resetTarget && (
        <Dialog
          title="Resetear contraseña"
          size="sm"
          onClose={() => {
            setResetTarget(null);
            setResetPassword("");
          }}
        >
          <form onSubmit={handleReset} className="flex flex-col">
            <p className="text-xs text-text-muted mb-4">
              Usuario: <span className="text-text-primary font-semibold">{resetTarget.username}</span>
            </p>

            <div className="bg-warning-tint border border-warning-border rounded-lg p-3 mb-4">
              <p className="text-xs text-warning-text">
                Se regenerará la llave de firma de este usuario: sus entries
                firmadas <strong>anteriores a este momento</strong> quedarán con la
                clave vieja (siguen verificándose), y las nuevas usarán la clave
                nueva. La contraseña anterior deja de servir.
              </p>
            </div>

            <Input
              type="password"
              label="Nueva contraseña (mínimo 8)"
              value={resetPassword}
              onChange={(e) => setResetPassword(e.target.value)}
              required
              minLength={8}
              placeholder="••••••••"
            />

            <div className="mt-5 flex flex-col-reverse sm:flex-row sm:justify-end gap-3">
              <Button
                variant="ghost"
                onClick={() => {
                  setResetTarget(null);
                  setResetPassword("");
                }}
                type="button"
              >
                Cancelar
              </Button>
              <Button
                variant="danger"
                type="submit"
                isLoading={resetting}
                disabled={resetPassword.length < 8}
              >
                Resetear
              </Button>
            </div>
          </form>
        </Dialog>
      )}

      {stepUpOpen && resetTarget && (
        <StepUpDialog
          title="Confirmar reset de contraseña"
          description={`Confirmá tu contraseña para resetear la de «${resetTarget.username}».`}
          onConfirmed={performReset}
          onClose={() => setStepUpOpen(false)}
        />
      )}
    </div>
  );
}
