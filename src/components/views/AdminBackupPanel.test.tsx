import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { AdminBackupPanel } from "./AdminBackupPanel";
import { useAuthStore } from "../../stores/useAuthStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({
  revealItemInDir: vi.fn(),
  openUrl: vi.fn(),
}));

const platform = vi.hoisted(() => ({ mobile: true }));
vi.mock("../../utils/platform", () => ({
  isMobilePlatform: () => platform.mobile,
}));

const invokeMock = vi.mocked(invoke);
const openMock = vi.mocked(open);
const saveMock = vi.mocked(save);

const BACKUP_INFO = {
  path: "content://downloads/respaldo.zip",
  app_version: "0.5.0",
  schema_version: 4,
  created_at: "2026-01-01T12:00:00Z",
  file_count: 3,
  total_bytes: 1234,
};

const VALIDATION = {
  manifest: {
    app_version: "0.5.0",
    schema_version: 4,
    created_at: "2026-01-01T12:00:00Z",
    files: [{ name: "historia_clinica.db", sha256: "abc", bytes: 100 }],
    signer_user_id: "admin",
    signature: "sig",
  },
  signature_status: "verified",
  signature_warning: null,
  staging_path: "/data/restore_staging/1",
};

beforeEach(() => {
  vi.clearAllMocks();
  platform.mobile = true;
  useAuthStore.setState({
    isVaultUnlocked: true,
    activeUser: { user_id: "u-admin", username: "admin", role: "administrador" },
  });
  openMock.mockResolvedValue(null);
  saveMock.mockResolvedValue(null);
  invokeMock.mockImplementation((command: string) => {
    if (command === "backup_status") {
      return Promise.resolve({ last_backup_at: null, backup_count: 0 });
    }
    if (command === "create_backup_archive") return Promise.resolve(BACKUP_INFO);
    if (command === "create_backup") return Promise.resolve(BACKUP_INFO);
    if (command === "validate_backup_archive") return Promise.resolve(VALIDATION);
    if (command === "validate_backup") return Promise.resolve(VALIDATION);
    return Promise.resolve(null);
  });
});

describe("AdminBackupPanel — mobile (SAF .zip)", () => {
  it("crea el respaldo como archivo .zip con dialog.save y sin Reveal", async () => {
    const user = userEvent.setup();
    saveMock.mockResolvedValue("content://downloads/respaldo.zip");
    render(<AdminBackupPanel />);

    await user.click(await screen.findByRole("button", { name: "Generar respaldo…" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("create_backup_archive", {
        dest: "content://downloads/respaldo.zip",
      }),
    );
    expect(saveMock).toHaveBeenCalledWith(
      expect.objectContaining({
        filters: [{ name: "Respaldo Fichio", extensions: ["zip"] }],
      }),
    );
    expect(openMock).not.toHaveBeenCalled();
    expect(screen.getByText("Guardado en la ubicación elegida")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Revelar en carpeta" }),
    ).not.toBeInTheDocument();
  });

  it("restaura un .zip elegido como archivo usando el staging del backend", async () => {
    const user = userEvent.setup();
    openMock.mockResolvedValue("content://docs/respaldo.zip");
    render(<AdminBackupPanel />);

    await user.click(
      await screen.findByRole("button", {
        name: "Elegir archivo de respaldo (.zip)…",
      }),
    );

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("validate_backup_archive", {
        srcPath: "content://docs/respaldo.zip",
      }),
    );
    expect(openMock).toHaveBeenCalledWith(
      expect.objectContaining({
        multiple: false,
        filters: [{ name: "Respaldo Fichio", extensions: ["zip"] }],
      }),
    );
    expect(await screen.findByText("Archivo seleccionado (.zip)")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Restaurar y cerrar sesión" }),
    ).toBeInTheDocument();
  });

  it("en desktop mantiene el picker de carpeta y create_backup", async () => {
    platform.mobile = false;
    const user = userEvent.setup();
    openMock.mockResolvedValue("/tmp/respaldos");
    render(<AdminBackupPanel />);

    await user.click(await screen.findByRole("button", { name: "Generar respaldo…" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("create_backup", {
        destParent: "/tmp/respaldos",
      }),
    );
    expect(saveMock).not.toHaveBeenCalled();
  });
});
