// RustMail Presentations themes: custom designs (system colours and typefaces, no external fonts).
import type { SlidesKey } from "../i18n";
import type { Background, Color, Theme, ThemeColorKey, ThemeColors } from "./types";

const SANS = "'Segoe UI', 'Helvetica Neue', Arial, sans-serif";
const SERIF = "Georgia, 'Times New Roman', serif";
const ROUNDED = "'Trebuchet MS', 'Segoe UI', sans-serif";
const MONO = "'Courier New', Courier, monospace";
const CONDENSED = "'Arial Narrow', 'Helvetica Neue', Arial, sans-serif";
const BOOK = "'Palatino Linotype', Palatino, 'Book Antiqua', Georgia, serif";
const VERDANA = "Verdana, Geneva, sans-serif";

export const FONT_CHOICES: { labelKey: SlidesKey; value: string }[] = [
  { labelKey: "font.sans", value: SANS },
  { labelKey: "font.serif", value: SERIF },
  { labelKey: "font.rounded", value: ROUNDED },
  { labelKey: "font.book", value: BOOK },
  { labelKey: "font.condensed", value: CONDENSED },
  { labelKey: "font.verdana", value: VERDANA },
  { labelKey: "font.mono", value: MONO },
];

export const THEMES: Theme[] = [
  {
    id: "rustmail",
    name: "RustMail",
    colors: { bg: "#ffffff", surface: "#f1f3fb", text: "#1f2433", muted: "#5d6478", title: "#1b1f3b", accent1: "#4f5bd5", accent2: "#14a38b", accent3: "#f2994a", accent4: "#e0556b" },
    fonts: { heading: SANS, body: SANS },
    titleWeight: 700,
    accentBar: true,
  },
  {
    id: "medianoche",
    name: "Medianoche",
    colors: { bg: "#0f1629", surface: "#1a2440", text: "#e6ebf7", muted: "#9aa6c4", title: "#ffffff", accent1: "#5cc8ff", accent2: "#ffc857", accent3: "#9b8cff", accent4: "#ff7a90" },
    fonts: { heading: SANS, body: SANS },
    background: { kind: "gradient", from: "#0f1629", to: "#1c2a52", angle: 135 },
    titleWeight: 700,
  },
  {
    id: "terracota",
    name: "Terracota",
    colors: { bg: "#fbf4ec", surface: "#f3e3d3", text: "#3b2a20", muted: "#7a6152", title: "#8c3b1f", accent1: "#c8553d", accent2: "#588b8b", accent3: "#f2a65a", accent4: "#6d4c41" },
    fonts: { heading: SERIF, body: SANS },
    titleWeight: 700,
  },
  {
    id: "bosque",
    name: "Bosque",
    colors: { bg: "#12261e", surface: "#1d3a2e", text: "#e8efe6", muted: "#a9bfb1", title: "#f3d98b", accent1: "#e2b950", accent2: "#7fc8a9", accent3: "#d97b5c", accent4: "#b6d36b" },
    fonts: { heading: BOOK, body: SANS },
    titleWeight: 700,
  },
  {
    id: "papel",
    name: "Papel",
    colors: { bg: "#fbfaf7", surface: "#efece4", text: "#222222", muted: "#6b6b6b", title: "#111111", accent1: "#c0392b", accent2: "#2c3e50", accent3: "#8e7d5b", accent4: "#16a085" },
    fonts: { heading: SERIF, body: SERIF },
    titleWeight: 400,
    accentBar: true,
  },
  {
    id: "coral",
    name: "Coral",
    colors: { bg: "#ffffff", surface: "#fff0ec", text: "#2d2a32", muted: "#6f6a78", title: "#2d2a32", accent1: "#ff6f59", accent2: "#3d5a80", accent3: "#ffb347", accent4: "#43aa8b" },
    fonts: { heading: ROUNDED, body: SANS },
    background: { kind: "gradient", from: "#ffffff", to: "#ffe9e3", angle: 160 },
    titleWeight: 700,
  },
  {
    id: "grafito",
    name: "Grafito",
    colors: { bg: "#202124", surface: "#2c2d31", text: "#e9e9ea", muted: "#a3a3a8", title: "#ffffff", accent1: "#b5e550", accent2: "#5fd3c6", accent3: "#f78e69", accent4: "#c792ea" },
    fonts: { heading: CONDENSED, body: SANS },
    titleCaps: true,
    titleWeight: 700,
    accentBar: true,
  },
  {
    id: "lavanda",
    name: "Lavanda",
    colors: { bg: "#f7f4ff", surface: "#ebe4ff", text: "#2e2645", muted: "#6c6390", title: "#3f2b84", accent1: "#7c5cff", accent2: "#ff8fab", accent3: "#4cc9a6", accent4: "#ffb703" },
    fonts: { heading: ROUNDED, body: ROUNDED },
    titleWeight: 700,
  },
  {
    id: "oceano",
    name: "Océano",
    colors: { bg: "#0b4f6c", surface: "#0e6280", text: "#f2fbff", muted: "#bfe3ef", title: "#ffffff", accent1: "#ffd166", accent2: "#06d6a0", accent3: "#ef476f", accent4: "#9bf6ff" },
    fonts: { heading: VERDANA, body: VERDANA },
    background: { kind: "gradient", from: "#0b4f6c", to: "#01baef", angle: 120 },
    titleWeight: 700,
  },
  {
    id: "arena",
    name: "Arena",
    colors: { bg: "#f4ede1", surface: "#e9dcc7", text: "#3d3428", muted: "#7c6d58", title: "#4a3f2f", accent1: "#7b8f4b", accent2: "#b5651d", accent3: "#4f6d7a", accent4: "#a44a3f" },
    fonts: { heading: BOOK, body: BOOK },
    titleWeight: 400,
  },
  {
    id: "mono",
    name: "Monocromo",
    colors: { bg: "#ffffff", surface: "#f2f2f2", text: "#111111", muted: "#666666", title: "#000000", accent1: "#000000", accent2: "#555555", accent3: "#999999", accent4: "#cccccc" },
    fonts: { heading: CONDENSED, body: SANS },
    titleCaps: true,
    titleWeight: 700,
  },
  {
    id: "maquina",
    name: "Máquina",
    colors: { bg: "#fdf6e3", surface: "#eee8d5", text: "#3c3836", muted: "#7c6f64", title: "#282828", accent1: "#d65d0e", accent2: "#458588", accent3: "#98971a", accent4: "#b16286" },
    fonts: { heading: MONO, body: MONO },
    titleWeight: 700,
  },
];

export const DEFAULT_THEME = THEMES[0];

export function themeById(id: string): Theme {
  // «orbita»: id of the default theme before the name RustMail.
  const want = id === "orbita" ? "rustmail" : id;
  return THEMES.find((t) => t.id === want) ?? DEFAULT_THEME;
}

/** Resolves "$accent1" and friends with the theme colours. */
export function resolveColor(c: Color | null | undefined, theme: Theme, fallback = "transparent"): string {
  if (!c) return fallback;
  if (c.startsWith("$")) {
    const key = c.slice(1) as ThemeColorKey;
    return (theme.colors as ThemeColors)[key] ?? fallback;
  }
  return c;
}

/** Font: the theme's "heading"/"body", or a specific font stack. */
export function resolveFont(f: string | undefined, theme: Theme, fallback: "heading" | "body" = "body"): string {
  if (!f) return theme.fonts[fallback];
  if (f === "heading" || f === "body") return theme.fonts[f];
  return f;
}

/** First name in a font stack ("'Segoe UI', Arial" → "Segoe UI"). */
export function firstFont(stack: string): string {
  return (stack.split(",")[0] ?? stack).trim().replace(/^['"]|['"]$/g, "");
}

export function backgroundCss(bg: Background | null | undefined, theme: Theme): string {
  const b = bg ?? theme.background ?? { kind: "color", color: "$bg" };
  switch (b.kind) {
    case "color":
      return resolveColor(b.color, theme, theme.colors.bg);
    case "gradient":
      return `linear-gradient(${b.angle}deg, ${resolveColor(b.from, theme)}, ${resolveColor(b.to, theme)})`;
    case "image":
      return `${theme.colors.bg} url("${b.src.replace(/"/g, "%22")}") center / ${b.fit ?? "cover"} no-repeat`;
  }
}

/** Palette for colour pickers: theme colours and a neutral range. */
export const SWATCHES = [
  "#000000", "#434343", "#666666", "#999999", "#cccccc", "#efefef", "#ffffff",
  "#c0392b", "#e67e22", "#f1c40f", "#27ae60", "#16a085", "#2980b9", "#8e44ad",
  "#f5b7b1", "#fad7a0", "#f9e79f", "#abebc6", "#a3e4d7", "#aed6f1", "#d7bde2",
];
