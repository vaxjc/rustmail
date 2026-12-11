// Iconos, colores y tipos de vista previa de los archivos de Drive.
import {
  File,
  FileArchive,
  FileAudio,
  FileCode,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Folder,
  FolderOpen,
  Presentation,
  FileType2,
} from "lucide-react";

type Typed = { kind: string; mime: string; name: string };

export type FileClass = "folder" | "image" | "pdf" | "video" | "audio" | "text" | "code" | "archive" | "doc" | "sheet" | "slides" | "office-doc" | "office-sheet" | "office-slides" | "other";

const CODE_EXT = /\.(js|jsx|ts|tsx|rs|py|go|java|c|h|cpp|cs|rb|php|sh|sql|toml|yaml|yml|ini|css|scss|html|xml|json|swift|kt)$/i;

export function classify(it: Typed): FileClass {
  if (it.kind === "folder") return "folder";
  if (it.kind === "doc" || it.kind === "sheet" || it.kind === "slides") return it.kind;
  const m = it.mime.toLowerCase();
  if (m.startsWith("image/")) return "image";
  if (m === "application/pdf") return "pdf";
  if (m.startsWith("video/")) return "video";
  if (m.startsWith("audio/")) return "audio";
  if (/zip|x-tar|gzip|x-7z|x-rar|compressed/.test(m)) return "archive";
  if (/wordprocessing|msword|opendocument\.text|rtf/.test(m)) return "office-doc";
  if (/spreadsheet|ms-excel|text\/csv/.test(m)) return m === "text/csv" ? "text" : "office-sheet";
  if (/presentation|powerpoint/.test(m)) return "office-slides";
  if (CODE_EXT.test(it.name) || m === "application/json" || m === "application/xml" || m === "text/html") return "code";
  if (m.startsWith("text/")) return "text";
  return "other";
}

const LABELS: Record<FileClass, string> = {
  folder: "Carpeta",
  image: "Imagen",
  pdf: "PDF",
  video: "Vídeo",
  audio: "Audio",
  text: "Texto",
  code: "Código",
  archive: "Archivo comprimido",
  doc: "Documento",
  sheet: "Hoja de cálculo",
  slides: "Presentación",
  "office-doc": "Documento",
  "office-sheet": "Hoja de cálculo",
  "office-slides": "Presentación",
  other: "Archivo",
};

export function typeLabel(it: Typed): string {
  return LABELS[classify(it)];
}

export function FileIcon({ item, size = 20, open }: { item: Typed; size?: number; open?: boolean }) {
  const c = classify(item);
  const props = { size, className: `drv-ic drv-ic-${c}`, "aria-hidden": true as const };
  switch (c) {
    case "folder":
      return open ? <FolderOpen {...props} /> : <Folder {...props} />;
    case "image":
      return <FileImage {...props} />;
    case "pdf":
      return <FileType2 {...props} />;
    case "video":
      return <FileVideo {...props} />;
    case "audio":
      return <FileAudio {...props} />;
    case "code":
      return <FileCode {...props} />;
    case "archive":
      return <FileArchive {...props} />;
    case "doc":
    case "office-doc":
    case "text":
      return <FileText {...props} />;
    case "sheet":
    case "office-sheet":
      return <FileSpreadsheet {...props} />;
    case "slides":
    case "office-slides":
      return <Presentation {...props} />;
    default:
      return <File {...props} />;
  }
}

/** Cómo se previsualiza: el servidor sirve en línea exactamente estos tipos. */
export type PreviewMode = "image" | "pdf" | "video" | "audio" | "text" | null;
export function previewMode(it: Typed): PreviewMode {
  const c = classify(it);
  if (c === "image" || c === "pdf" || c === "video" || c === "audio") return c;
  if (c === "text" || c === "code") return "text";
  return null;
}

/** Tamaño legible (hasta TB). */
export function humanSize(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`.replace(".", ",");
}

export const ROLE_LABEL: Record<string, string> = { viewer: "Lector", commenter: "Comentarista", editor: "Editor", owner: "Propietario" };

/** Fecha corta para listas: hoy → hora; este año → «3 dic»; otro → «3 dic 2024». */
export function shortDate(unix: number): string {
  const d = new Date(unix * 1000);
  const now = new Date();
  if (d.toDateString() === now.toDateString()) return d.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" });
  const opts: Intl.DateTimeFormatOptions = d.getFullYear() === now.getFullYear() ? { day: "numeric", month: "short" } : { day: "numeric", month: "short", year: "numeric" };
  return d.toLocaleDateString("es", opts);
}
