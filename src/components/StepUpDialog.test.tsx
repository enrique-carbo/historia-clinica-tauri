import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import { StepUpDialog } from "./StepUpDialog";

function renderDialog(onConfirmed: () => void | Promise<void>) {
  return render(
    <StepUpDialog
      title="Confirmar acción"
      description="Por seguridad, confirmá tu contraseña."
      onConfirmed={onConfirmed}
      onClose={vi.fn()}
    />,
  );
}

describe("StepUpDialog", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("confirma la acción cuando la contraseña es correcta", async () => {
    const user = userEvent.setup();
    const onConfirmed = vi.fn();
    invokeMock.mockResolvedValue(true);

    renderDialog(onConfirmed);
    await user.type(screen.getByLabelText("Tu contraseña actual"), "Password123");
    await user.click(screen.getByRole("button", { name: "Confirmar" }));

    expect(invokeMock).toHaveBeenCalledWith("verify_current_password", {
      password: "Password123",
    });
    expect(onConfirmed).toHaveBeenCalledTimes(1);
  });

  it("no ejecuta la acción si la contraseña es incorrecta", async () => {
    const user = userEvent.setup();
    const onConfirmed = vi.fn();
    invokeMock.mockResolvedValue(false);

    renderDialog(onConfirmed);
    await user.type(screen.getByLabelText("Tu contraseña actual"), "mala");
    await user.click(screen.getByRole("button", { name: "Confirmar" }));

    expect(await screen.findByText("Contraseña incorrecta.")).toBeTruthy();
    expect(onConfirmed).not.toHaveBeenCalled();
  });
});
