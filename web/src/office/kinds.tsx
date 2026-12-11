// Los tres tipos de documento de RustMail: nombre, ruta, icono y color. Lo usan Drive, el selector de
// aplicaciones y el EditorShell.
import type { ReactNode } from "react";
import { FileSpreadsheet, FileText, Presentation } from "lucide-react";
import type { OfficeKind } from "./officeApi";

export type KindInfo = {
  kind: OfficeKind;
  /** Nombre de la aplicación. */
  app: string;
  /** Un documento de este tipo («Documento»). */
  noun: string;
  /** Género gramatical de `noun`, para «un/una … nuevo/nueva». */
  fem: boolean;
  /** Título por defecto al crear. */
  untitled: string;
  /** Ruta base: /docs, /sheets, /slides. */
  path: string;
  color: string;
  icon: (size?: number) => ReactNode;
};

export const KINDS: Record<OfficeKind, KindInfo> = {
  doc: {
    kind: "doc",
    app: "Documentos",
    noun: "Documento",
    fem: false,
    untitled: "Documento sin título",
    path: "/docs",
    color: "#2563eb",
    icon: (s = 22) => <FileText size={s} />,
  },
  sheet: {
    kind: "sheet",
    app: "Hojas de cálculo",
    noun: "Hoja de cálculo",
    fem: true,
    untitled: "Hoja de cálculo sin título",
    path: "/sheets",
    color: "#16a34a",
    icon: (s = 22) => <FileSpreadsheet size={s} />,
  },
  slides: {
    kind: "slides",
    app: "Presentaciones",
    noun: "Presentación",
    fem: true,
    untitled: "Presentación sin título",
    path: "/slides",
    color: "#d97706",
    icon: (s = 22) => <Presentation size={s} />,
  },
};

export function isOfficeKind(k: string): k is OfficeKind {
  return k === "doc" || k === "sheet" || k === "slides";
}

/** Ruta del editor de un elemento de Drive (o `null` si no es un documento de RustMail). */
export function editorPath(item: { id: string; kind: string }): string | null {
  return isOfficeKind(item.kind) ? `${KINDS[item.kind].path}/${encodeURIComponent(item.id)}` : null;
}
