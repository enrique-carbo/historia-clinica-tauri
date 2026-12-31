import { ReactNode } from "react";

export interface Tab {
  id: string;
  label: string;
  icon?: ReactNode;
}

interface NavbarProps {
  tabs: Tab[];
  activeTab: string;
  onTabChange: (tabId: string) => void;
  children: ReactNode;
}

export function Navbar({
  tabs,
  activeTab,
  onTabChange,
  children,
}: NavbarProps) {
  return (
    <div className="flex flex-col h-full w-full overflow-hidden bg-canvas">
      {/* Contenedor del Navbar con flex-wrap — select-none acá y no en el
          raíz: el shell no debe impedir seleccionar texto del contenido
          (copiar DNIs, diagnósticos, etc.). */}
      <div className="w-full border-b border-border bg-canvas p-3 sm:px-4 sm:pt-3 select-none">
        {/* El toggle de tema vive solo en el Drawer/sidebar (también en
            tablets: evita duplicarlo en la barra de tabs). */}
        <nav role="tablist" aria-label="Secciones" className="flex flex-wrap gap-2 sm:gap-1.5 w-full">
          {tabs.map((tab) => {
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                role="tab"
                aria-selected={isActive}
                onClick={() => onTabChange(tab.id)}
                className={`
                  flex-1 sm:flex-none
                  flex items-center justify-center gap-2 px-3.5 py-2.5 min-h-11 text-sm font-medium transition-colors
                  rounded-t-lg rounded-b-none
                  ${
                    isActive
                      ? "text-text-primary bg-surface border-b-2 border-focus"
                      : "text-text-secondary hover:text-text-primary bg-surface/40 hover:bg-surface border-b-2 border-transparent"
                  }
                `}
              >
                {tab.icon && (
                  <span className="inline-flex shrink-0 items-center" aria-hidden="true">
                    {tab.icon}
                  </span>
                )}
                <span className="truncate">{tab.label}</span>
              </button>
            );
          })}
        </nav>
      </div>

      {/* Contenido principal */}
      <div className="flex-1 w-full overflow-auto bg-canvas p-4">
        {children}
      </div>
    </div>
  );
}
