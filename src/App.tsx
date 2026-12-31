import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AuthBox } from "./components/AuthBox";
import { DashboardLayout } from "./components/layouts/DashboardLayout";
import { AdminView } from "./components/views/AdminView";
import { MedicoView } from "./components/views/MedicoView";
import { PacienteView } from "./components/views/PacienteView";
import { SeedPhraseSetup } from "./components/SeedPhraseSetup";

import { useAuthStore } from "./stores/useAuthStore";
import { useSeedStore } from "./stores/useSeedStore";
import { useAutoLock } from "./hooks/useAutoLock";
import { forceLockVaultNow } from "./hooks/useVaultLock";
import { AutoLockWarning } from "./components/AutoLockWarning";

/** Setup forzado de la seed: también cubierto por el auto-lock. */
function ForcedSeedSetup({ onComplete }: { onComplete: () => void }) {
  const autoLock = useAutoLock(true, () => {
    void forceLockVaultNow();
  });

  return (
    <>
      <SeedPhraseSetup onComplete={onComplete} />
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

export default function App() {
  const { activeUser, isVaultUnlocked, lockVault } = useAuthStore();
  const {
    isSeedConfigured,
    seedStatusLoaded,
    refreshSeedStatus,
    setSeedConfigured,
  } = useSeedStore();

  // Sincronizar vault con Rust al iniciar
  useEffect(() => {
    invoke<boolean>("is_vault_unlocked")
      .then((unlocked) => {
        if (!unlocked && isVaultUnlocked) {
          lockVault();
        }
      })
      .catch(() => {
        // is_vault_unlocked no disponible, ignorar
      });
  }, [isVaultUnlocked, lockVault]);

  // El estado de la seed es de la instalación: se consulta al backend cada
  // vez que hay una sesión desbloqueada (nunca desde localStorage).
  useEffect(() => {
    if (activeUser && isVaultUnlocked) {
      void refreshSeedStatus();
    }
  }, [activeUser, isVaultUnlocked, refreshSeedStatus]);

  // 1. Si no hay usuario o vault bloqueado → AuthBox
  if (!activeUser || !isVaultUnlocked) {
    return <AuthBox />;
  }

  const isAdmin = activeUser.role === "administrador";

  // 2. Solo el administrador configura la seed. Esperamos el estado real
  //    para no mostrar el setup a quien ya la tiene configurada.
  if (isAdmin && !seedStatusLoaded) {
    return (
      <div className="w-[calc(100%-2rem)] max-w-md mx-auto mt-8 sm:mt-24 bg-surface p-5 sm:p-8 rounded-lg border border-border text-center text-text-muted text-sm">
        Verificando frase semilla…
      </div>
    );
  }

  if (isAdmin && !isSeedConfigured) {
    return <ForcedSeedSetup onComplete={() => setSeedConfigured(true)} />;
  }

  // 3. App principal
  return (
    <DashboardLayout>
      {(activeUser.role === "administrador" || activeUser.role === "asistente") && (
        <AdminView />
      )}

      {activeUser.role === "profesional" && <MedicoView />}

      {activeUser.role === "paciente" && <PacienteView />}
    </DashboardLayout>
  );
}
