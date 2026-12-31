import { ButtonHTMLAttributes, ReactNode } from "react";

// Permitimos que reciba cualquier prop nativa de un botón HTML (como disabled, type, onClick)
interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "primary" | "secondary" | "ghost" | "success" | "danger" | "ghost-danger";
  size?: "sm" | "md" | "icon";
  isLoading?: boolean;
  children: ReactNode;
}

export function Button({
  variant = "primary",
  size = "md",
  isLoading,
  children,
  className = "",
  // Un <button> dentro de un <form> es submit por defecto en HTML. Acá
  // queremos lo contrario: solo envía quien diga explícitamente
  // `type="submit"` (acciones como "Volver" o "Cancelar" no deben disparar el
  // onSubmit del form que las contiene).
  type = "button",
  ...props
}: ButtonProps) {
  // Definimos los estilos base para cada variante
  const variants = {
    primary: "bg-action-primary hover:bg-action-primary-hover text-text-inverse",
    secondary:
      "bg-surface-raised hover:bg-border-strong text-text-primary border border-border-strong",
    ghost: "bg-transparent hover:bg-surface-raised text-text-secondary",
    success: "bg-emerald-700 hover:bg-emerald-600 text-text-inverse",
    danger: "bg-red-600 hover:bg-red-700 text-text-inverse",
    "ghost-danger":
      "bg-transparent hover:bg-danger-tint/40 text-danger-text hover:text-danger-text",
  };

  const sizes = {
    // Targets táctiles cómodos en tablet (≥44px los principales).
    sm: "px-3 py-2 text-xs min-h-10",
    md: "px-4 py-2.5 text-sm min-h-11",
    // Controles solo-ícono: cuadrado 44×44.
    icon: "p-1.5 min-h-11 min-w-11 inline-flex items-center justify-center",
  };

  return (
    <button
      type={type}
      className={`rounded font-semibold transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed ${sizes[size]} ${variants[variant]} ${className}`}
      {...props}
      disabled={isLoading || props.disabled}
    >
      {isLoading ? "Procesando..." : children}
    </button>
  );
}
