// RustMail's three document kinds: name, path, icon and colour. Used by Drive, the app
// switcher and the EditorShell.
import type { ReactNode } from "react";
import { FileSpreadsheet, FileText, Presentation } from "lucide-react";
import type { OfficeKind } from "./officeApi";
import { t } from "./i18n";

export type KindInfo = {
  kind: OfficeKind;
  /** App name (in the active language: read when used). */
  readonly app: string;
  /** A document of this kind ("Document"). */
  readonly noun: string;
  /** Default title when creating. */
  readonly untitled: string;
  /** "New document" / "New spreadsheet". */
  readonly newLabel: string;
  /** Base path: /docs, /sheets, /slides. */
  path: string;
  color: string;
  icon: (size?: number) => ReactNode;
};

export const KINDS: Record<OfficeKind, KindInfo> = {
  doc: {
    kind: "doc",
    get app() {
      return t("app.docs");
    },
    get noun() {
      return t("kind.doc.noun");
    },
    get untitled() {
      return t("kind.doc.untitled");
    },
    get newLabel() {
      return t("kind.doc.new");
    },
    path: "/docs",
    color: "#2563eb",
    icon: (s = 22) => <FileText size={s} />,
  },
  sheet: {
    kind: "sheet",
    get app() {
      return t("app.sheets");
    },
    get noun() {
      return t("kind.sheet.noun");
    },
    get untitled() {
      return t("kind.sheet.untitled");
    },
    get newLabel() {
      return t("kind.sheet.new");
    },
    path: "/sheets",
    color: "#16a34a",
    icon: (s = 22) => <FileSpreadsheet size={s} />,
  },
  slides: {
    kind: "slides",
    get app() {
      return t("app.slides");
    },
    get noun() {
      return t("kind.slides.noun");
    },
    get untitled() {
      return t("kind.slides.untitled");
    },
    get newLabel() {
      return t("kind.slides.new");
    },
    path: "/slides",
    color: "#d97706",
    icon: (s = 22) => <Presentation size={s} />,
  },
};

export function isOfficeKind(k: string): k is OfficeKind {
  return k === "doc" || k === "sheet" || k === "slides";
}

/** Editor path for a Drive item (or `null` if it isn't a RustMail document). */
export function editorPath(item: { id: string; kind: string }): string | null {
  return isOfficeKind(item.kind) ? `${KINDS[item.kind].path}/${encodeURIComponent(item.id)}` : null;
}
