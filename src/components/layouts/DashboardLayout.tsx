import { CloseButton } from "../ui/CloseButton";
import { ReactNode, useState } from "react";
import { formatError } from "../../utils/errors";
import { useAuthStore } from "../../stores/useAuthStore";
import { useNavigationStore } from "../../stores/useNavigationStore";
import { useSeedStore } from "../../stores/useSeedStore";
import {
  AUTO_LOCK_OPTIONS,
  useAutoLockStore,
} from "../../stores/useAutoLockStore";
import { NavigationDrawer } from "../ui/Drawer";
import { BackupReminderBanner } from "../BackupReminderBanner";
import { SeedPhraseSetup } from "../SeedPhraseSetup";
import { Alert } from "../ui/Alert";
import { APP_NAME } from "../../utils/branding";
import { KeyRound, LockKeyhole, Menu } from "lucide-react";
import { useAutoLock } from "../../hooks/useAutoLock";
import { AutoLockWarning } from "../AutoLockWarning";
import { forceLockVaultNow, lockVaultNow } from "../../hooks/useVaultLock";

interface DashboardLayoutProps {
  children: ReactNode;
}

export function DashboardLayout({ children }: DashboardLayoutProps) {
  const { activeUser: user } = useAuthStore();
  const { openDrawer } = useNavigationStore();
  const { isSeedConfigured, setSeedConfigured } = useSeedStore();
  const minutes = useAutoLockStore((state) => state.minutes);
  const setMinutes = useAutoLockStore((state) => state.setMinutes);
  const [showSeedSetup, setShowSeedSetup] = useState(false);
  const [logoutError, setLogoutError] = useState<string | null>(null);

  // El hook se llama siempre (antes de los returns) por las reglas de hooks.
  const autoLock = useAutoLock(!!user, () => {
    void forceLockVaultNow();
  });

  const handleLogout = async () => {
    setLogoutError(null);
    try {
      await lockVaultNow();
    } catch (err) {
      setLogoutError(formatError(err));
    }
  };

  if (!user) return null;

  const isAdmin = user.role === "administrador";

  // Mostrar SeedPhraseSetup como modal
  if (showSeedSetup) {
    return (
      <>
        <SeedPhraseSetup
          onComplete={() => {
            setSeedConfigured(true);
            setShowSeedSetup(false);
          }}
        />
        {autoLock.warningSeconds !== null && (
          <AutoLockWarning
            seconds={autoLock.warningSeconds}
            onStay={autoLock.stayActive}
            onLock={() => {
              void forceLockVaultNow();
            }}
          />
        )}
      </>
    );
  }

  return (
    <div className="min-h-dvh bg-canvas text-text-primary font-sans flex flex-col">
      {/* HEADER */}
      <header className="sticky top-0 z-10 safe-top bg-canvas/80 backdrop-blur-sm border-b border-border px-3 sm:px-6 lg:px-10 py-4 flex justify-between items-center gap-2">
        <div className="flex items-center gap-3 min-w-0">
          {/* Botón Hamburguesa */}
          <button
            onClick={openDrawer}
            className="p-2 min-h-11 min-w-11 inline-flex items-center justify-center rounded-lg bg-surface border border-border text-text-primary hover:text-text-primary hover:bg-surface-raised transition-colors shrink-0"
            aria-label="Abrir menú"
          >
            <Menu size={20} aria-hidden="true" />
          </button>

          <div className="min-w-0">
            <h1 className="text-lg sm:text-xl font-bold text-text-primary m-0 truncate">
              {APP_NAME}
            </h1>
            <p className="text-xs text-text-muted mt-0.5 hidden sm:block">
              Historia Clínica — Rol:{" "}
              <strong className="text-info-text uppercase">{user.role}</strong>
            </p>
          </div>
        </div>

        <div className="text-right flex items-center gap-2 sm:gap-3 shrink-0">
          <label className="hidden lg:flex items-center gap-1.5 text-xs text-text-muted">
            Bloqueo
            <select
              aria-label="Bloqueo automático por inactividad"
              value={minutes}
              onChange={(e) => setMinutes(Number(e.target.value))}
              className="bg-surface border border-border rounded px-1.5 py-1 text-xs text-text-primary"
            >
              {AUTO_LOCK_OPTIONS.map((option) => (
                <option key={option} value={option}>
                  {option} min
                </option>
              ))}
            </select>
          </label>

          {/* Indicador de seed no configurada (solo el administrador la configura) */}
          {isAdmin && !isSeedConfigured && (
            <button
              onClick={() => setShowSeedSetup(true)}
              className="inline-flex items-center gap-1.5 px-3 py-2 min-h-11 bg-warning-tint border border-warning-border text-warning-text rounded text-xs hover:border-warning-text transition-colors cursor-pointer"
              title="Configurar frase semilla"
            >
              <KeyRound size={16} aria-hidden="true" />{" "}
              <span className="hidden sm:inline">Configurar Seed</span>
              <span className="sm:hidden">Seed</span>
            </button>
          )}
          <span className="text-xs sm:text-sm text-text-muted hidden lg:inline">
            Usuario: <strong className="text-text-primary">{user.username}</strong>
          </span>
          <button
            onClick={handleLogout}
            className="inline-flex items-center gap-1.5 px-3 py-2 min-h-11 bg-surface-raised border border-border-strong text-text-primary rounded text-xs hover:bg-danger-tint/60 hover:border-danger-border hover:text-danger-text transition-colors cursor-pointer"
          >
            <LockKeyhole size={16} aria-hidden="true" /> Cerrar
          </button>
        </div>
      </header>

      <BackupReminderBanner />

      {logoutError && (
        <Alert variant="error" className="mx-4 mt-3 sm:mx-10">
          <div className="flex justify-between gap-4">
            <span>No se pudo cerrar la bóveda: {logoutError}</span>
            <CloseButton onClick={() => setLogoutError(null)} />
          </div>
        </Alert>
      )}

      {/* NAVIGATION DRAWER */}
      <NavigationDrawer onLogout={handleLogout} />

      {/* CONTENIDO PRINCIPAL */}
      <main className="flex-1 overflow-y-auto p-3 sm:p-6 lg:p-10">{children}</main>

      {autoLock.warningSeconds !== null && (
        <AutoLockWarning
          seconds={autoLock.warningSeconds}
          onStay={autoLock.stayActive}
          onLock={() => {
            void forceLockVaultNow();
          }}
        />
      )}
    </div>
  );
}
