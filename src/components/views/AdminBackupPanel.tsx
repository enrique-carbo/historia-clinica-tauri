import { CloseButton } from "../ui/CloseButton";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatError } from "../../utils/errors";
import { open, save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { Button } from "../ui/Button";
import { Alert } from "../ui/Alert";
import { useBackupStore } from "../../stores/useBackupStore";
import { formatDateTime } from "../../utils/dateUtils";
import { backupReminder } from "../../utils/backupReminder";
import { StepUpDialog } from "../StepUpDialog";
import { withAutoLockSuspended } from "../../stores/useAutoLockStore";
import { clearFrontendSession } from "../../hooks/useVaultLock";
import { isMobilePlatform } from "../../utils/platform";

interface BackupFile {
  name: string;
  sha256: string;
  bytes: number;
}

interface Manifest {
  app_version: string;
  schema_version: number;
  created_at: string;
  files: BackupFile[];
  signer_user_id: string;
  signature: string;
}

interface BackupValidation {
  manifest: Manifest;
  signature_status: "verified" | "unverifiable";
  signature_warning: string | null;
  staging_path?: string | null;
}

function suggestedArchiveName(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `respaldo-fichio-${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(
    d.getDate(),
  )}-${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}.zip`;
}

interface BackupInfo {
  path: string;
  app_version: string;
  schema_version: number;
  created_at: string;
  file_count: number;
  total_bytes: number;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function AdminBackupPanel() {
  const mobile = isMobilePlatform();
  const { status: backupStatus, load: loadBackupStatus } = useBackupStore();
  const lastBackupDays = backupStatus
    ? backupReminder(backupStatus.last_backup_at).days
    : null;

  // El panel siempre muestra el estado real: el banner del layout puede
  // haberse cargado antes de crear un respaldo.
  useEffect(() => {
    void loadBackupStatus();
  }, [loadBackupStatus]);

  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [created, setCreated] = useState<BackupInfo | null>(null);
  const [creating, setCreating] = useState(false);

  const [pending, setPending] = useState<
    | {
        path: string;
        /** Directorio real a restaurar (staging del .zip en mobile). */
        restorePath: string;
        manifest: Manifest;
        signatureStatus: BackupValidation["signature_status"];
        signatureWarning: string | null;
      }
    | null
  >(null);
  const [restoring, setRestoring] = useState(false);
  const [stepUpOpen, setStepUpOpen] = useState(false);

  const handleCreate = async () => {
    setError(null);
    setNotice(null);
    setCreating(true);
    try {
      const info = await withAutoLockSuspended(async () => {
        if (mobile) {
          // Android/SAF: un único archivo .zip elegido con ACTION_CREATE_DOCUMENT.
          const dest = await save({
            title: "Guardar respaldo",
            defaultPath: suggestedArchiveName(),
            filters: [{ name: "Respaldo Fichio", extensions: ["zip"] }],
          });
          if (typeof dest !== "string") return null;
          return await invoke<BackupInfo>("create_backup_archive", { dest });
        }
        const dest = await open({
          directory: true,
          title: "Elegir dónde guardar el respaldo",
        });
        if (typeof dest !== "string") return null;
        return await invoke<BackupInfo>("create_backup", { destParent: dest });
      });
      if (!info) return;
      setCreated(info);
      void loadBackupStatus();
    } catch (e) {
      setError(formatError(e));
    } finally {
      setCreating(false);
    }
  };

  const applyValidation = (src: string, checked: BackupValidation) => {
    setPending({
      path: src,
      restorePath: checked.staging_path ?? src,
      manifest: checked.manifest,
      signatureStatus: checked.signature_status,
      signatureWarning: checked.signature_warning,
    });
  };

  // Archivo .zip (mobile SAF o desktop): se valida extrayendo a staging.
  const handlePickRestoreArchive = async () => {
    setError(null);
    setNotice(null);
    try {
      const validation = await withAutoLockSuspended(async () => {
        const file = await open({
          multiple: false,
          title: "Elegir respaldo (.zip)",
          filters: [{ name: "Respaldo Fichio", extensions: ["zip"] }],
        });
        if (typeof file !== "string") return null;
        const checked = await invoke<BackupValidation>("validate_backup_archive", {
          srcPath: file,
        });
        return { src: file, checked };
      });
      if (!validation) return;
      applyValidation(validation.src, validation.checked);
    } catch (e) {
      setError(formatError(e));
    }
  };

  // Carpeta legacy de desktop (`respaldo-fecha/`).
  const handlePickRestoreFolder = async () => {
    setError(null);
    setNotice(null);
    try {
      const validation = await withAutoLockSuspended(async () => {
        const src = await open({
          directory: true,
          title: "Elegir la carpeta del respaldo (respaldo-…)",
        });
        if (typeof src !== "string") return null;
        const checked = await invoke<BackupValidation>("validate_backup", {
          srcPath: src,
        });
        return { src, checked };
      });
      if (!validation) return;
      applyValidation(validation.src, validation.checked);
    } catch (e) {
      setError(formatError(e));
    }
  };

  const handleConfirmRestore = () => {
    if (!pending) return;
    setError(null);
    // Restore es destructivo: se confirma con la contraseña actual.
    setStepUpOpen(true);
  };

  const performRestore = async () => {
    if (!pending) return;
    setRestoring(true);
    setError(null);
    try {
      await withAutoLockSuspended(() =>
        invoke("restore_backup", {
          request: {
            srcPath: pending.restorePath,
            forceUnverified: pending.signatureStatus !== "verified",
          },
        }),
      );
      // El backend ya cerró sesión, llaves y conexión: limpiar todo el
      // estado del frontend y volver al login.
      setStepUpOpen(false);
      clearFrontendSession();
    } finally {
      setRestoring(false);
    }
  };

  const pendingTotal = pending
    ? pending.manifest.files.reduce((acc, f) => acc + f.bytes, 0)
    : 0;

  return (
    <div className="flex flex-col gap-6 max-w-3xl">
      <div>
        <h2 className="text-lg font-semibold text-text-primary">Respaldos</h2>
        <p className="text-xs text-text-muted mt-1">
          Copia de seguridad de la base de datos, vaults y wraps de claves. Todo el contenido va
          cifrado en reposo.
        </p>
        {backupStatus && (
          <p className="text-xs mt-2 text-text-secondary">
            {lastBackupDays === null ? (
              <span className="text-warning-text">
                Nunca se generó un respaldo en este equipo.
              </span>
            ) : (
              <>
                Último respaldo:{" "}
                <strong className="text-text-primary">
                  {formatDateTime(backupStatus.last_backup_at)}
                </strong>{" "}
                <span className="text-text-muted">
                  (hace {lastBackupDays}{" "}
                  {lastBackupDays === 1 ? "día" : "días"})
                </span>
              </>
            )}
            {backupStatus.backup_count > 0 && (
              <span className="text-text-muted">
                {" · "}
                {backupStatus.backup_count}{" "}
                {backupStatus.backup_count === 1
                  ? "respaldo registrado"
                  : "respaldos registrados"}
              </span>
            )}
          </p>
        )}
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

      {/* Generar respaldo */}
      <section className="bg-surface border border-border rounded-xl p-5 flex flex-col gap-4">
        <h3 className="text-sm font-bold text-text-primary uppercase tracking-wide">
          Generar respaldo
        </h3>
        <p className="text-xs text-text-muted">
          {mobile ? (
            <>
              Crea un archivo <code className="text-text-secondary">.zip</code> con la base de
              datos, los vaults, los wraps de claves y la sal de instalación, más un{" "}
              <code className="text-text-secondary">manifest.json</code> con la huella SHA-256 de
              cada archivo. Guardalo en Descargas/Drive o compartilo junto a tu frase semilla.
            </>
          ) : (
            <>
              Crea una carpeta <code className="text-text-secondary">respaldo-fecha</code> con la
              base de datos, los vaults, los wraps de claves y la sal de instalación, más un{" "}
              <code className="text-text-secondary">manifest.json</code> con la huella SHA-256 de
              cada archivo. Guardalo en un disco externo o nube junto a tu frase semilla.
            </>
          )}
        </p>
        <div className="flex justify-end">
          <Button onClick={handleCreate} disabled={creating}>
            {creating ? "Generando…" : "Generar respaldo…"}
          </Button>
        </div>

        {created && (
          <div className="border border-border-strong rounded-lg p-4 bg-canvas text-xs text-text-secondary flex flex-col gap-2">
            <div className="flex justify-between gap-4">
              <span className="text-text-muted">{mobile ? "Archivo" : "Ruta"}</span>
              <span className="text-text-primary break-all text-right">
                {mobile ? "Guardado en la ubicación elegida" : created.path}
              </span>
            </div>
            <div className="flex justify-between">
              <span className="text-text-muted">Fecha</span>
                      <span className="text-text-primary">{formatDateTime(created.created_at)}</span>
            </div>
            <div className="flex justify-between">
              <span className="text-text-muted">Archivos</span>
              <span className="text-text-primary">
                {created.file_count} · {formatBytes(created.total_bytes)} · esquema v
                {created.schema_version}
              </span>
            </div>
            <div className="flex justify-end gap-2 mt-1">
              <Button variant="secondary" onClick={() => setCreated(null)}>
                Listo
              </Button>
              {!mobile && (
                <Button onClick={() => revealItemInDir(created.path)}>Revelar en carpeta</Button>
              )}
            </div>
          </div>
        )}
      </section>

      {/* Restaurar respaldo */}
      <section className="bg-surface border border-border rounded-xl p-5 flex flex-col gap-4">
        <h3 className="text-sm font-bold text-text-primary uppercase tracking-wide">
          Restaurar respaldo
        </h3>
        <Alert variant="info" className="my-0">
          La restauración reemplaza la base de datos y las claves de esta instalación por las del
          respaldo. Se cerrará la sesión y los datos en memoria; después volvés a iniciar sesión con
          una contraseña del respaldo (o con la frase semilla).
        </Alert>

        {!pending ? (
          <div className="flex flex-wrap justify-end gap-2">
            {mobile ? (
              <Button onClick={() => void handlePickRestoreArchive()}>
                Elegir archivo de respaldo (.zip)…
              </Button>
            ) : (
              <>
                <Button
                  variant="secondary"
                  onClick={() => void handlePickRestoreArchive()}
                >
                  Elegir archivo .zip…
                </Button>
                <Button onClick={() => void handlePickRestoreFolder()}>
                  Elegir carpeta de respaldo…
                </Button>
              </>
            )}
          </div>
        ) : (
          <div className="border border-border-strong rounded-lg p-4 bg-canvas flex flex-col gap-3">
            <div className="text-xs text-text-secondary flex flex-col gap-2">
              <div className="flex justify-between gap-4">
                <span className="text-text-muted">{mobile ? "Archivo" : "Carpeta"}</span>
                <span className="text-text-primary break-all text-right">
                  {mobile ? "Archivo seleccionado (.zip)" : pending.path}
                </span>
              </div>
              <div className="flex justify-between">
                <span className="text-text-muted">Creado</span>
                      <span className="text-text-primary">{formatDateTime(pending.manifest.created_at)}</span>
              </div>
              <div className="flex justify-between">
                <span className="text-text-muted">Versión / esquema</span>
                <span className="text-text-primary">
                  app {pending.manifest.app_version} · esquema v{pending.manifest.schema_version}
                </span>
              </div>
              <div className="flex justify-between">
                <span className="text-text-muted">Contenido</span>
                <span className="text-text-primary">
                  {pending.manifest.files.length} archivos · {formatBytes(pendingTotal)} ·
                  integridad ✓ ·{" "}
                  {pending.signatureStatus === "verified"
                    ? `firma ✓ (${pending.manifest.signer_user_id})`
                    : "firma ⚠"}
                </span>
              </div>
            </div>
            {pending.signatureStatus !== "verified" && (
              <Alert variant="info" className="my-0">
                ⚠ Firma no verificable por esta instalación:{" "}
                {pending.signatureWarning ?? "motivo desconocido"}. Restaurar solo si confía en
                el origen de este respaldo (p. ej. un respaldo legítmo creado antes de esta
                versión o en otra instalación).
              </Alert>
            )}
            <div className="flex justify-end gap-2">
              <Button variant="secondary" onClick={() => setPending(null)} disabled={restoring}>
                Cancelar
              </Button>
              <Button onClick={handleConfirmRestore} disabled={restoring}>
                {restoring
                  ? "Restaurando…"
                  : pending.signatureStatus === "verified"
                    ? "Restaurar y cerrar sesión"
                    : "Restaurar de todos modos y cerrar sesión"}
              </Button>
            </div>
          </div>
        )}
      </section>

      {stepUpOpen && pending && (
        <StepUpDialog
          title="Confirmar restauración"
          description="Confirmá tu contraseña para restaurar el respaldo. La aplicación cerrará la sesión y las llaves en memoria."
          onConfirmed={performRestore}
          onClose={() => setStepUpOpen(false)}
        />
      )}
    </div>
  );
}
