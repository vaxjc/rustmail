// Registro de conversiones (importar/exportar) de los editores. Cada aplicación registra sus formatos al
// cargarse; el menú «Archivo › Descargar como…» del EditorShell y «Abrir con…» de Drive los usan.
import type * as Y from "yjs";
import type { OfficeKind } from "./officeApi";

export type ExportContext = {
  /** Y.Doc actual del editor. */
  doc: Y.Doc;
  /** Nombre del documento (sin extensión). */
  title: string;
  /** Datos propios del editor (p. ej. la instancia de TipTap). */
  app?: unknown;
};

export type ExportFormat = {
  kind: OfficeKind;
  /** Identificador corto: "docx", "pdf", "md"… */
  id: string;
  label: string;
  ext: string;
  /** Devuelve el archivo, o `null` si lo gestiona por su cuenta (p. ej. PDF con el diálogo de impresión). */
  export: (ctx: ExportContext) => Promise<Blob | null>;
};

export type ImportFormat = {
  kind: OfficeKind;
  id: string;
  label: string;
  /** Extensiones (en minúsculas, con punto) y tipos MIME que acepta. */
  exts: string[];
  mimes: string[];
  /** Convierte el archivo en el estado Yjs inicial (`Y.encodeStateAsUpdate`) y un texto de vista previa. */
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

/** Importador para un archivo (por extensión o MIME), si alguna aplicación lo admite. */
export function importerFor(name: string, mime: string): ImportFormat | undefined {
  const n = name.toLowerCase();
  return importers.find((x) => x.exts.some((e) => n.endsWith(e)) || x.mimes.includes(mime.toLowerCase()));
}

/** Importadores que se registran sin abrir el editor (para Drive): cada app añade aquí su carga diferida. */
const lazyImporters: { kind: OfficeKind; exts: string[]; mimes: string[]; load: () => Promise<unknown> }[] = [];

export function registerLazyImport(kind: OfficeKind, exts: string[], mimes: string[], load: () => Promise<unknown>) {
  lazyImporters.push({ kind, exts, mimes, load });
}

/** ¿Qué aplicación puede abrir este archivo? (sin cargar el editor). */
export function convertibleKind(name: string, mime: string): OfficeKind | null {
  const n = name.toLowerCase();
  const m = mime.toLowerCase();
  return lazyImporters.find((x) => x.exts.some((e) => n.endsWith(e)) || x.mimes.includes(m))?.kind ?? null;
}

/** Carga el editor que importa este archivo y devuelve su importador. */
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

/** Nombre de archivo seguro a partir del título. */
export function fileName(title: string, ext: string): string {
  const base = title.replace(/[\\/:*?"<>|]+/g, " ").trim() || "documento";
  return `${base}.${ext}`;
}
