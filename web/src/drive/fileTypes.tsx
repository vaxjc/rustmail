// Icons, colours and preview types of Drive files.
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
import { formatNumber, formatTime, intlLocale } from "../lib/i18n";
import { t, type DriveKey } from "./i18n";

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

const LABELS: Record<FileClass, DriveKey> = {
  folder: "type.folder",
  image: "type.image",
  pdf: "type.pdf",
  video: "type.video",
  audio: "type.audio",
  text: "type.text",
  code: "type.code",
  archive: "type.archive",
  doc: "type.doc",
  sheet: "type.sheet",
  slides: "type.slides",
  "office-doc": "type.doc",
  "office-sheet": "type.sheet",
  "office-slides": "type.slides",
  other: "type.other",
};

export function typeLabel(it: Typed): string {
  return t(LABELS[classify(it)]);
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

/** How it's previewed: the server serves exactly these types inline. */
export type PreviewMode = "image" | "pdf" | "video" | "audio" | "text" | null;
export function previewMode(it: Typed): PreviewMode {
  const c = classify(it);
  if (c === "image" || c === "pdf" || c === "video" || c === "audio") return c;
  if (c === "text" || c === "code") return "text";
  return null;
}

/** Human-readable size (up to TB). */
export function humanSize(n: number): string {
  if (n < 1024) return `${formatNumber(n)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const digits = v >= 100 || i === 0 ? 0 : 1;
  return `${formatNumber(v, { minimumFractionDigits: digits, maximumFractionDigits: digits })} ${units[i]}`;
}

/** Name of a role in the active language. */
export function roleLabel(role: string | null | undefined): string {
  const r = role ?? "viewer";
  return r === "viewer" || r === "commenter" || r === "editor" || r === "owner" ? t(`role.${r}`) : r;
}

/** Short date for lists: today → time; this year → "Dec 3"; other → "Dec 3, 2024". */
export function shortDate(unix: number): string {
  const d = new Date(unix * 1000);
  const now = new Date();
  if (d.toDateString() === now.toDateString()) return formatTime(d);
  const opts: Intl.DateTimeFormatOptions = d.getFullYear() === now.getFullYear() ? { day: "numeric", month: "short" } : { day: "numeric", month: "short", year: "numeric" };
  return d.toLocaleDateString(intlLocale(), opts);
}
