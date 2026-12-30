// src/components/EntryForm.test.tsx

import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { EntryForm } from "./EntryForm";
import { usePatientStore } from "../stores/usePatientStore";
import { useEntryStore } from "../stores/useEntryStore";
import type { Entity } from "../stores/useEntityStore";

const { listenMock, dictadoHandlers } = vi.hoisted(() => ({
  listenMock: vi.fn(),
  dictadoHandlers: new Map<string, (event: { payload: unknown }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: listenMock }));
const invokeMock = vi.mocked(invoke);

const PATIENT: Entity = {
  id: 1,
  entity_type: "patient",
  data: { nombre: "Ana", apellido: "Gómez", dni: "30111222" },
  created_at: "2026-01-01T00:00:00Z",
};

const FULL_PROFILE = {
  full_name: "Dra. Pérez",
  profession: "Médico",
  licenses: [{ number: "MP-12345" }],
};

beforeEach(() => {
  vi.clearAllMocks();
  dictadoHandlers.clear();
  listenMock.mockImplementation(
    (
      event: string,
      handler: (event: { payload: unknown }) => void,
    ) => {
      dictadoHandlers.set(event, handler);
      return Promise.resolve(() => {
        dictadoHandlers.delete(event);
      });
    },
  );
  usePatientStore.setState({ selected: null, isLoading: false, error: null });
  useEntryStore.setState({
    entries: [],
    selectedEntry: null,
    isLoading: false,
    isLoadingMore: false,
    error: null,
  });
});

function mockBackend(moduleAvailable = true) {
  invokeMock.mockImplementation((command: string) => {
    if (command === "get_my_profile") return Promise.resolve(FULL_PROFILE);
    if (command === "is_module_available") return Promise.resolve(moduleAvailable);
    if (
      command === "dictado_start" ||
      command === "dictado_stop" ||
      command === "dictado_cancel"
    ) {
      return Promise.resolve();
    }
    if (command === "create_entry") return Promise.resolve("entry-1");
    return Promise.resolve(null);
  });
}

function emitDictado(event: string, payload: unknown) {
  const handler = dictadoHandlers.get(event);
  if (!handler) throw new Error(`sin listener para ${event}`);
  act(() => handler({ payload }));
}

describe("EntryForm — gates", () => {
  it("sin paciente seleccionado muestra el aviso y no el formulario", async () => {
    invokeMock.mockResolvedValue(FULL_PROFILE);

    render(<EntryForm />);

    expect(
      await screen.findByText(/Seleccioná un paciente primero/),
    ).toBeInTheDocument();
    expect(screen.queryByText("Nueva Entry")).not.toBeInTheDocument();
  });

  it("con perfil profesional incompleto muestra el gate de perfil", async () => {
    usePatientStore.setState({
      selected: { patient: PATIENT },
      isLoading: false,
      error: null,
    });
    invokeMock.mockResolvedValue({ full_name: "", profession: "", licenses: [] });

    render(<EntryForm />);

    expect(
      await screen.findByText(/completar tu perfil profesional/),
    ).toBeInTheDocument();
  });
});

describe("EntryForm — formulario", () => {
  beforeEach(() => {
    usePatientStore.setState({
      selected: { patient: PATIENT },
      isLoading: false,
      error: null,
    });
    invokeMock.mockResolvedValue(FULL_PROFILE);
  });

  it("renderiza el formulario y valida el título requerido al enviar", async () => {
    const user = userEvent.setup();
    render(<EntryForm />);

    expect(await screen.findByText("Nueva Entry")).toBeInTheDocument();

    // Seleccionar la primera categoría disponible (sin acoplar a un template).
    const categoryGroup = screen.getByRole("group", { name: "Categoría" });
    await user.click(within(categoryGroup).getAllByRole("button")[0]);

    await user.click(screen.getByRole("button", { name: "Crear Entry" }));

    expect(await screen.findByText("El título es requerido")).toBeInTheDocument();
  });

  it("con lockedCategory fija la categoría y oculta el selector", async () => {
    const user = userEvent.setup();
    render(<EntryForm lockedCategory="SOAP_NOTE" />);

    expect(await screen.findByText(/^Nueva /)).toBeInTheDocument();
    expect(
      screen.queryByRole("group", { name: "Categoría" }),
    ).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Título/)).toBeInTheDocument();

    // La plantilla ya está seleccionada: el submit valida sin elegir categoría.
    await user.click(screen.getByRole("button", { name: "Crear Entry" }));
    expect(await screen.findByText("El título es requerido")).toBeInTheDocument();
  });

  it("todo label del formulario está asociado a su control (invariante a11y)", async () => {
    const user = userEvent.setup();
    render(<EntryForm />);

    const categoryGroup = await screen.findByRole("group", {
      name: "Categoría",
    });
    await user.click(within(categoryGroup).getAllByRole("button")[0]);

    const labels = document.querySelectorAll("label[for]");
    expect(labels.length).toBeGreaterThan(0);
    for (const label of labels) {
      expect(document.getElementById((label as HTMLLabelElement).htmlFor)).not.toBeNull();
    }
  });
});

describe("EntryForm — dictado (solo SOAP)", () => {
  beforeEach(() => {
    usePatientStore.setState({
      selected: { patient: PATIENT },
      isLoading: false,
      error: null,
    });
  });

  it("muestra micrófono solo en SOAP y con el módulo activo", async () => {
    mockBackend(true);
    const { unmount } = render(<EntryForm lockedCategory="SOAP_NOTE" />);
    expect(
      await screen.findByRole("button", { name: "Dictar en Subjetivo" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Dictar en Plan" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /Dictar en Título/ }),
    ).not.toBeInTheDocument();
    unmount();

    mockBackend(true);
    const other = render(<EntryForm lockedCategory="ALLERGY" />);
    expect(await screen.findByText(/^Nueva /)).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /Dictar en/ }),
    ).not.toBeInTheDocument();
    other.unmount();

    mockBackend(false);
    render(<EntryForm lockedCategory="SOAP_NOTE" />);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("is_module_available", {
        moduleId: "dictado",
      }),
    );
    expect(
      screen.queryByRole("button", { name: /Dictar en/ }),
    ).not.toBeInTheDocument();
  });

  it("inicia, muestra parcial y al detener inserta en el cursor sin enviar la entry", async () => {
    const user = userEvent.setup();
    mockBackend(true);
    render(<EntryForm lockedCategory="SOAP_NOTE" />);

    const textarea = (await screen.findByRole("textbox", {
      name: /Subjetivo/,
    })) as HTMLTextAreaElement;
    await user.type(textarea, "Hola ");
    textarea.setSelectionRange(5, 5);

    await user.click(
      await screen.findByRole("button", { name: "Dictar en Subjetivo" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_start", {
        field: "subjetivo",
      }),
    );
    expect(screen.getByText("Preparando dictado…")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Dictar en Objetivo" }),
    ).toBeDisabled();
    expect(screen.getByRole("button", { name: "Crear Entry" })).toBeDisabled();

    emitDictado("dictado:partial", {
      field: "subjetivo",
      text: "Hola paciente",
    });
    expect(screen.getByText("Hola paciente")).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: "Detener dictado en Subjetivo" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_stop"),
    );

    emitDictado("dictado:final", {
      field: "subjetivo",
      text: "paciente refiere cefalea",
    });
    await waitFor(() =>
      expect(textarea.value).toBe("Hola paciente refiere cefalea"),
    );
    expect(
      screen.getByRole("button", { name: "Dictar en Subjetivo" }),
    ).toBeInTheDocument();
    expect(screen.queryByText("Transcribiendo…")).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith("create_entry", expect.anything());
  });

  it("reemplaza la selección capturada al iniciar", async () => {
    const user = userEvent.setup();
    mockBackend(true);
    render(<EntryForm lockedCategory="SOAP_NOTE" />);

    const textarea = (await screen.findByRole("textbox", {
      name: /Objetivo/,
    })) as HTMLTextAreaElement;
    await user.type(textarea, "abc XYZ def");
    textarea.setSelectionRange(4, 7);

    await user.click(
      await screen.findByRole("button", { name: "Dictar en Objetivo" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_start", {
        field: "objetivo",
      }),
    );
    emitDictado("dictado:partial", { field: "objetivo", text: "TA 130/80" });
    await user.click(
      screen.getByRole("button", { name: "Detener dictado en Objetivo" }),
    );
    emitDictado("dictado:final", { field: "objetivo", text: "TA 130/80" });
    await waitFor(() => expect(textarea.value).toBe("abc TA 130/80 def"));
  });

  it("cancelar descarta el parcial y no inserta texto", async () => {
    const user = userEvent.setup();
    mockBackend(true);
    render(<EntryForm lockedCategory="SOAP_NOTE" />);

    const textarea = (await screen.findByRole("textbox", {
      name: /Plan/,
    })) as HTMLTextAreaElement;
    await user.type(textarea, "Reposo");

    await user.click(
      await screen.findByRole("button", { name: "Dictar en Plan" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_start", {
        field: "plan",
      }),
    );
    emitDictado("dictado:partial", { field: "plan", text: "Reposo absoluto" });
    await user.click(
      screen.getByRole("button", { name: "Cancelar dictado en Plan" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_cancel"),
    );

    emitDictado("dictado:final", { field: "plan", text: "Reposo absoluto" });
    expect(textarea.value).toBe("Reposo");
    expect(screen.queryByText("Reposo absoluto")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Dictar en Plan" }),
    ).toBeInTheDocument();
  });

  it("muestra errores del dictado y vuelve a idle", async () => {
    const user = userEvent.setup();
    mockBackend(true);
    render(<EntryForm lockedCategory="SOAP_NOTE" />);

    await user.click(
      await screen.findByRole("button", { name: "Dictar en Subjetivo" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_start", {
        field: "subjetivo",
      }),
    );
    emitDictado("dictado:error", {
      field: "subjetivo",
      code: "ERR_DICTADO_MICROPHONE",
      params: { detail: "PermissionDenied" },
    });
    expect(await screen.findByText(/PermissionDenied/)).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Dictar en Subjetivo" }),
    ).toBeInTheDocument();
    expect(screen.queryByText("Preparando dictado…")).not.toBeInTheDocument();
  });

  it("rechazo de dictado_start muestra el error traducido", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_my_profile") return Promise.resolve(FULL_PROFILE);
      if (command === "is_module_available") return Promise.resolve(true);
      if (command === "dictado_start") {
        return Promise.reject({ code: "ERR_DICTADO_MODEL_MISSING" });
      }
      return Promise.resolve(null);
    });
    render(<EntryForm lockedCategory="SOAP_NOTE" />);

    await user.click(
      await screen.findByRole("button", { name: "Dictar en Subjetivo" }),
    );
    expect(
      await screen.findByText(/modelo de dictado no está instalado/i),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Dictar en Subjetivo" }),
    ).toBeInTheDocument();
  });

  it("cancela al cambiar de paciente y al desmontar", async () => {
    const user = userEvent.setup();
    mockBackend(true);
    const { unmount } = render(<EntryForm lockedCategory="SOAP_NOTE" />);

    await user.click(
      await screen.findByRole("button", { name: "Dictar en Subjetivo" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_start", {
        field: "subjetivo",
      }),
    );
    emitDictado("dictado:partial", { field: "subjetivo", text: "Hola" });

    act(() => {
      usePatientStore.setState({
        selected: { patient: { ...PATIENT, id: 2 } },
      });
    });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("dictado_cancel"),
    );
    expect(
      screen.queryByRole("button", { name: "Cancelar dictado en Subjetivo" }),
    ).not.toBeInTheDocument();

    await user.click(
      await screen.findByRole("button", { name: "Dictar en Subjetivo" }),
    );
    await waitFor(() =>
      expect(
        invokeMock.mock.calls.filter(([cmd]) => cmd === "dictado_start"),
      ).toHaveLength(2),
    );
    unmount();
    await waitFor(() =>
      expect(
        invokeMock.mock.calls.filter(([cmd]) => cmd === "dictado_cancel")
          .length,
      ).toBeGreaterThanOrEqual(2),
    );
  });
});
