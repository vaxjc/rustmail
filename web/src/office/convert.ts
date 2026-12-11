// Conversion registry (import/export) for the editors. Each app registers its formats when
// loaded; the EditorShell's "File › Download as…" menu and Drive's "Open with…" use them.
import type * as Y from "yjs";
import type { OfficeKind } from "./officeApi";
import { t } from "./i18n";

export type ExportContext = {
  /** The editor's current Y.Doc. */
  doc: Y.Doc;
  /** Document name (without extension). */
  title: string;
  /** Editor-specific data (e.g. the TipTap instance). */
  app?: unknown;
};

export type ExportFormat = {
  kind: OfficeKind;
  /** Short identifier: "docx", "pdf", "md"… */
  id: string;
  /** Format name; preferably a getter that calls `t()` so it follows the language. */
  readonly label: string;
  ext: string;
  /** Returns the file, or `null` if it handles it on its own (e.g. PDF with the print dialog). */
  export: (ctx: ExportContext) => Promise<Blob | null>;
};

export type ImportFormat = {
  kind: OfficeKind;
  id: string;
  readonly label: string;
  /** Extensions (lowercase, with dot) and MIME types it accepts. */
  exts: string[];
  mimes: string[];
  /** Converts the file into the initial Yjs state (`Y.encodeStateAsUpdate`) and a preview text. */
  import: (file: Blob, name: string) => Promise<{ update: Uint8Array; preview?: string }>;
};

const exporters: ExportFormat[] = [];
const importers: ImportFormat[] = [];

export function registerExport(f: ExportFormat) {
  if (!exporters.some((x) => x.kind === f.kind && x.id === f.id)) exporters.push(f);
}

export function registerImport(f: ImportFormat) {
  if (!importers.some((x) => x.kind === f.kind && x.id === f.id)) importers.push(f);
}

export function exportsFor(kind: OfficeKind): ExportFormat[] {
  return exporters.filter((x) => x.kind === kind);
}

/** Importer for a file (by extension or MIME), if any app supports it. */
export function importerFor(name: string, mime: string): ImportFormat | undefined {
  const n = name.toLowerCase();
  return importers.find((x) => x.exts.some((e) => n.endsWith(e)) || x.mimes.includes(mime.toLowerCase()));
}

/** Importers registered without opening the editor (for Drive): each app adds its lazy loader here. */
const lazyImporters: { kind: OfficeKind; exts: string[]; mimes: string[]; load: () => Promise<unknown> }[] = [];

export function registerLazyImport(kind: OfficeKind, exts: string[], mimes: string[], load: () => Promise<unknown>) {
  lazyImporters.push({ kind, exts, mimes, load });
}

/** Which app can open this file? (without loading the editor). */
export function convertibleKind(name: string, mime: string): OfficeKind | null {
  const n = name.toLowerCase();
  const m = mime.toLowerCase();
  return lazyImporters.find((x) => x.exts.some((e) => n.endsWith(e)) || x.mimes.includes(m))?.kind ?? null;
}

/** Loads the editor that imports this file and returns its importer. */
export async function loadImporter(name: string, mime: string): Promise<ImportFormat | undefined> {
  const n = name.toLowerCase();
  const m = mime.toLowerCase();
  const lazy = lazyImporters.find((x) => x.exts.some((e) => n.endsWith(e)) || x.mimes.includes(m));
  if (lazy) await lazy.load();
  return importerFor(name, mime);
}

export function downloadBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 10000);
}

/** Safe file name from the title. */
export function fileName(title: string, ext: string): string {
  const base = title.replace(/[\\/:*?"<>|]+/g, " ").trim() || t("file.defaultName");
  return `${base}.${ext}`;
}
