import { LoaderCircle, Mic, Plus, Square, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useEntryStore, EntryCategory, EntryStatus } from "../stores/useEntryStore";
import { usePatientStore } from "../stores/usePatientStore";
import { useNavigationStore } from "../stores/useNavigationStore";
import { Button } from "./ui/Button";
import { Alert } from "./ui/Alert";
import { CloseButton } from "./ui/CloseButton";
import { CATEGORY_ICONS } from "../utils/entryIcons";
import { useModuleAvailable } from "../hooks/useModuleAvailable";
import { useDictado } from "../hooks/useDictado";
import {
  DICTADO_MODULE_ID,
  insertDictadoText,
  isDictadoField,
  type SoapDictadoField,
} from "../utils/dictado";

interface EntryFormProps {
  onSuccess?: () => void;
  // Atajo contextual: fija la categoría y oculta el selector (ej. "Nueva
  // nota SOAP" desde la ficha del paciente). Sin la prop el formulario se
  // comporta igual que en la tab Entries.
  lockedCategory?: EntryCategory;
}

interface TemplateField {
  name: string;
  label: string;
  type: "text" | "textarea" | "select";
  required: boolean;
  placeholder?: string;
  options?: string[];
}

interface Template {
  category: EntryCategory;
  label: string;
  fields: TemplateField[];
}

type EntryTemplateJson = Template & {
  description?: string;
  signature_payload_order?: string[];
  immutable?: boolean;
  requires_signature?: boolean;
};

const CATEGORY_ORDER: EntryCategory[] = ["SOAP_NOTE", "ALLERGY", "MEDICATION", "CONDITION"];

const TEMPLATE_MODULES = import.meta.glob("../../config/entry_templates/*.json", {
  eager: true,
  import: "default",
});

function loadTemplates(): Record<EntryCategory, Template> {
  const templates = {} as Partial<Record<EntryCategory, Template>>;

  for (const path of Object.keys(TEMPLATE_MODULES)) {
    const raw = TEMPLATE_MODULES[path] as EntryTemplateJson;
    const valid =
      (CATEGORY_ORDER as string[]).includes(raw?.category) &&
      typeof raw?.label === "string" &&
      Array.isArray(raw?.fields);
    if (!valid) {
      console.error(`[EntryTemplates] Template inválido: ${path}`);
      continue;
    }
    templates[raw.category] = { category: raw.category, label: raw.label, fields: raw.fields };
  }

  const missing = CATEGORY_ORDER.filter((c) => !templates[c]);
  if (missing.length > 0) {
    console.error(`[EntryTemplates] Faltan templates: ${missing.join(", ")}`);
  }

  return templates as Record<EntryCategory, Template>;
}

const TEMPLATES = loadTemplates();
const MISSING_TEMPLATES = CATEGORY_ORDER.filter((c) => !TEMPLATES[c]);

export function EntryForm({ onSuccess, lockedCategory }: EntryFormProps) {
  const [selectedCategory, setSelectedCategory] = useState<EntryCategory | null>(
    lockedCategory ?? null,
  );
  const [formData, setFormData] = useState<Record<string, string>>({});
  const [title, setTitle] = useState("");
  const [status, setStatus] = useState<EntryStatus>("ACTIVE");
  const [error, setError] = useState<string | null>(null);

  const { createEntry, isLoading } = useEntryStore();
  const selectedPatient = usePatientStore((s) => s.selected);
  const setActiveMedicoTab = useNavigationStore((s) => s.setActiveMedicoTab);
  const [profileBlocked, setProfileBlocked] = useState<boolean | null>(null);
  const textareaRefs = useRef<Record<string, HTMLTextAreaElement | null>>({});

  // Dictado solo en SOAP y solo si el módulo está activo para el profesional.
  // Los hooks van siempre arriba de los returns condicionales.
  const dictadoAvailable = useModuleAvailable(DICTADO_MODULE_ID) === true;
  const dictadoEnabled = dictadoAvailable && selectedCategory === "SOAP_NOTE";
  const {
    active: dictado,
    error: dictadoError,
    clearError: clearDictadoError,
    start: startDictadoUi,
    stop: stopDictadoUi,
    cancel: cancelDictadoUi,
  } = useDictado({
    // Los listeners viven mientras el módulo está activo (no por categoría):
    // evita perder eventos si se empieza a dictar apenas se entra a SOAP.
    // El botón solo se renderiza en SOAP y el cambio de categoría cancela.
    enabled: dictadoAvailable,
    onFinal: (field, text, selection) => {
      if (!text.trim()) return;
      setFormData((prev) => ({
        ...prev,
        [field]: insertDictadoText(
          prev[field] ?? "",
          text,
          selection.start,
          selection.end,
        ),
      }));
    },
  });

  const patientId = selectedPatient?.patient.id ?? null;
  useEffect(() => {
    // Cambiar de paciente o de categoría corta cualquier dictado en curso y
    // limpia errores del módulo (en el montaje no hay sesión: es no-op).
    void cancelDictadoUi();
    clearDictadoError();
  }, [patientId, selectedCategory, cancelDictadoUi, clearDictadoError]);

  useEffect(() => {
    let cancelled = false;
    invoke<{ full_name: string; profession: string; licenses: { number: string }[] }>(
      "get_my_profile"
    )
      .then((p) => {
        if (cancelled) return;
        const hasLicense = (p.licenses ?? []).some((l) => l.number?.trim());
        setProfileBlocked(
          !(p.full_name?.trim() && p.profession?.trim() && hasLicense)
        );
      })
      .catch(() => {
        // Sin perfil (o error): el backend también rechaza — mostrar gate.
        if (!cancelled) setProfileBlocked(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const template = selectedCategory ? TEMPLATES[selectedCategory] : null;

  const handleCategoryChange = (category: EntryCategory) => {
    void cancelDictadoUi();
    setSelectedCategory(category);
    setFormData({});
    setTitle("");
    setError(null);
  };

  const handleFieldChange = (fieldName: string, value: string) => {
    setFormData((prev) => ({ ...prev, [fieldName]: value }));
  };

  const handleToggleDictado = async (field: SoapDictadoField) => {
    if (dictado) {
      if (dictado.field === field && dictado.status === "recording") {
        await stopDictadoUi();
      }
      return;
    }
    clearDictadoError();
    const textarea = textareaRefs.current[field];
    const value = formData[field] ?? "";
    const start = textarea?.selectionStart ?? value.length;
    const end = textarea?.selectionEnd ?? start;
    await startDictadoUi(field, { start, end });
  };

  const handleSubmit = async (e: React.SubmitEvent) => {
    e.preventDefault();
    setError(null);

    if (!selectedPatient) {
      setError("No hay paciente seleccionado");
      return;
    }

    if (!selectedCategory || !template) {
      setError("Seleccioná una categoría");
      return;
    }

    if (!title.trim()) {
      setError("El título es requerido");
      return;
    }

    // Validar campos requeridos
    for (const field of template.fields) {
      if (field.required && !formData[field.name]?.trim()) {
        setError(`El campo "${field.label}" es requerido`);
        return;
      }
    }

    const result = await createEntry({
      category: selectedCategory,
      subjectId: selectedPatient.patient.id,
      title: title.trim(),
      status,
      payload: formData,
    });

    if (result) {
      // Éxito
      setFormData({});
      setTitle("");
      setSelectedCategory(lockedCategory ?? null);
      onSuccess?.();
    }
  };

  if (profileBlocked) {
    return (
      <div className="p-4 rounded-lg bg-warning-tint border border-warning-border text-warning-text text-sm flex flex-col gap-3">
        <p>
          Para crear entries necesitás completar tu perfil profesional:
          <strong> nombre, profesión y matrícula</strong>.
        </p>
        <div>
          <Button onClick={() => setActiveMedicoTab("perfil")}>
            Completar mi perfil
          </Button>
        </div>
      </div>
    );
  }

  if (!selectedPatient) {
    return (
      <div className="p-4 rounded-lg bg-surface border border-border text-text-muted text-sm">
        Seleccioná un paciente primero para crear una entry.
      </div>
    );
  }

  return (
    <div className="bg-surface border border-border rounded-xl p-6">
      {MISSING_TEMPLATES.length > 0 && (
        <Alert variant="error" className="mb-4">
          Faltan templates de entry: {MISSING_TEMPLATES.join(", ")}. Revisá
          config/entry_templates/.
        </Alert>
      )}
      <h3 className="text-lg font-semibold text-text-primary mb-4 flex items-center gap-2">
        <Plus size={28} aria-hidden="true" />
        {lockedCategory
          ? `Nueva ${TEMPLATES[lockedCategory]?.label ?? "Entry"}`
          : "Nueva Entry"}
      </h3>

      {dictadoError && (
        <Alert variant="error" className="mb-4">
          <div className="flex items-start justify-between gap-3">
            <span>{dictadoError}</span>
            <CloseButton
              onClick={clearDictadoError}
              aria-label="Cerrar error de dictado"
            />
          </div>
        </Alert>
      )}

      {/* Selector de categoría (se oculta cuando el contexto ya la fija) */}
      {!lockedCategory && (
        <div className="mb-6">
          <span
            id="entry-category-label"
            className="block text-sm font-medium text-text-secondary mb-2"
          >
            Categoría
          </span>
          <div
            role="group"
            aria-labelledby="entry-category-label"
            className="grid grid-cols-1 sm:grid-cols-4 gap-2"
          >
            {CATEGORY_ORDER.filter((category) => TEMPLATES[category]).map((category) => (
              <button
                key={category}
                type="button"
                onClick={() => handleCategoryChange(category)}
                className={`p-3 rounded-lg border text-sm font-medium transition-colors ${
                  selectedCategory === category
                    ? "bg-selected-tint border-selected-border text-selected-text"
                    : "bg-field border-border text-text-secondary hover:border-border-strong"
                }`}
              >
                {(() => {
                  const Icon = CATEGORY_ICONS[category];
                  return <Icon size={20} className="mx-auto mb-1" aria-hidden="true" />;
                })()}
                {TEMPLATES[category].label}
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Formulario */}
      {template && (
        <form onSubmit={handleSubmit} className="space-y-4">
          {/* Título */}
          <div>
            <label
              htmlFor="entry-title"
              className="block text-sm font-medium text-text-secondary mb-1"
            >
              Título *
            </label>
            <input
              id="entry-title"
              type="text"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="Resumen de la entry..."
              className="w-full px-3 py-2 bg-field border border-border-strong rounded-lg text-text-primary text-sm placeholder:text-text-placeholder focus:outline-none focus:border-focus"
            />
          </div>

          {/* Status */}
          <div>
            <label
              htmlFor="entry-status"
              className="block text-sm font-medium text-text-secondary mb-1"
            >
              Estado
            </label>
            <select
              id="entry-status"
              value={status}
              onChange={(e) => setStatus(e.target.value as EntryStatus)}
              className="w-full px-3 py-2 bg-field border border-border-strong rounded-lg text-text-primary text-sm focus:outline-none focus:border-focus appearance-none"
            >
              <option value="ACTIVE">Activo</option>
              <option value="RESOLVED">Resuelto</option>
              <option value="COMPLETED">Completado</option>
            </select>
          </div>

          {/* Campos dinámicos */}
          {template.fields.map((field) => {
            const dictable =
              dictadoEnabled &&
              field.type === "textarea" &&
              isDictadoField(field.name);
            const isActiveField = dictado?.field === field.name;
            const status = dictado?.status;
            const dictadoBusy =
              dictado !== null &&
              (!isActiveField || status !== "recording");
            const dictadoLabel =
              isActiveField && status === "recording"
                ? `Detener dictado en ${field.label}`
                : `Dictar en ${field.label}`;
            return (
            <div key={field.name}>
              <div className="flex items-center justify-between gap-2 mb-1">
                <label
                  htmlFor={`entry-${field.name}`}
                  className="block text-sm font-medium text-text-secondary"
                >
                  {field.label} {field.required && "*"}
                </label>
                {dictable && (
                  <div className="flex items-center gap-1">
                    <Button
                      type="button"
                      size="icon"
                      variant={isActiveField ? "secondary" : "ghost"}
                      className={
                        isActiveField && status === "recording"
                          ? "text-danger-text"
                          : ""
                      }
                      disabled={dictadoBusy}
                      aria-label={dictadoLabel}
                      title={dictadoLabel}
                      onClick={() => void handleToggleDictado(field.name as SoapDictadoField)}
                    >
                      {isActiveField && status !== "recording" ? (
                        <LoaderCircle
                          size={16}
                          className="animate-spin"
                          aria-hidden="true"
                        />
                      ) : isActiveField ? (
                        <Square size={14} fill="currentColor" aria-hidden="true" />
                      ) : (
                        <Mic size={16} aria-hidden="true" />
                      )}
                    </Button>
                    {isActiveField && (
                      <Button
                        type="button"
                        size="icon"
                        variant="ghost"
                        aria-label={`Cancelar dictado en ${field.label}`}
                        title="Cancelar dictado"
                        onClick={() => void cancelDictadoUi()}
                      >
                        <X size={16} aria-hidden="true" />
                      </Button>
                    )}
                  </div>
                )}
              </div>
              {field.type === "textarea" ? (
                <>
                  <textarea
                    ref={(el) => {
                      textareaRefs.current[field.name] = el;
                    }}
                    id={`entry-${field.name}`}
                    value={formData[field.name] || ""}
                    onChange={(e) => handleFieldChange(field.name, e.target.value)}
                    placeholder={field.placeholder}
                    className="w-full px-3 py-2 min-h-20 bg-field border border-border-strong rounded-lg text-text-primary text-sm antialiased field-sizing-content max-h-96 placeholder:text-text-placeholder focus:outline-none focus:border-focus resize-none"
                  />
                  {isActiveField && dictado && (
                    <div
                      role="status"
                      aria-live="polite"
                      className="mt-2 rounded-lg border border-border bg-field px-3 py-2 text-xs text-text-secondary"
                    >
                      <div className="flex items-center gap-2 text-text-muted">
                        <span
                          className={`inline-block h-2 w-2 rounded-full ${
                            dictado.status === "recording"
                              ? "bg-danger-text animate-pulse"
                              : "bg-text-placeholder"
                          }`}
                          aria-hidden="true"
                        />
                        {dictado.status === "starting"
                          ? "Preparando dictado…"
                          : dictado.status === "stopping"
                            ? "Deteniendo…"
                            : dictado.partial
                              ? "Transcribiendo…"
                              : "Escuchando…"}
                      </div>
                      {dictado.partial && (
                        <p className="mt-1 text-text-secondary wrap-break-words whitespace-pre-wrap">
                          {dictado.partial}
                        </p>
                      )}
                      <p className="mt-1 text-[11px] text-text-muted">
                        Dictado en español · revisá antes de firmar
                      </p>
                    </div>
                  )}
                </>
              ) : field.type === "select" ? (
                <select
                  id={`entry-${field.name}`}
                  value={formData[field.name] || ""}
                  onChange={(e) => handleFieldChange(field.name, e.target.value)}
                  className="w-full px-3 py-2 bg-field border border-border-strong rounded-lg text-text-primary text-sm focus:outline-none focus:border-focus appearance-none"
                >
                  <option value="">Seleccionar...</option>
                  {field.options?.map((opt) => (
                    <option key={opt} value={opt}>
                      {opt}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  id={`entry-${field.name}`}
                  type="text"
                  value={formData[field.name] || ""}
                  onChange={(e) => handleFieldChange(field.name, e.target.value)}
                  placeholder={field.placeholder}
                  className="w-full px-3 py-2 bg-field border border-border-strong rounded-lg text-text-primary text-sm placeholder:text-text-placeholder focus:outline-none focus:border-focus"
                />
              )}
            </div>
            );
          })}

          {/* Error */}
          {error && <Alert variant="error">{error}</Alert>}

          {/* Submit */}
          <Button
            type="submit"
            disabled={isLoading || dictado !== null}
            className="w-full"
          >
            {isLoading ? "Creando..." : "Crear Entry"}
          </Button>
        </form>
      )}
    </div>
  );
}
