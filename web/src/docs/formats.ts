// Documents conversions: export to .docx, PDF (printing), HTML, Markdown and text; import .docx
// (mammoth), HTML, Markdown and text. All in the browser, from the Y.Doc ("default" fragment).
import * as Y from "yjs";
import { generateHTML, generateJSON, getSchema, type JSONContent } from "@tiptap/core";
import { prosemirrorJSONToYDoc, yXmlFragmentToProsemirrorJSON } from "@tiptap/y-tiptap";
import { registerExport, registerImport } from "../office/convert";
import { baseExtensions } from "./extensions";
import { DEFAULT_LAYOUT, pageSizePx, type PageLayout } from "./pagination";
import { t } from "./i18n";

export const FIELD = "default";
let ext: ReturnType<typeof baseExtensions> | null = null;
const extensions = () => (ext ??= baseExtensions());
export const docSchema = () => getSchema(extensions());

// ---------- Y.Doc <-> JSON/HTML ----------

export function docJSON(doc: Y.Doc): JSONContent {
  return yXmlFragmentToProsemirrorJSON(doc.getXmlFragment(FIELD)) as JSONContent;
}

export function readLayout(doc: Y.Doc): PageLayout {
  const m = doc.getMap<unknown>("settings");
  const raw = m.get("layout") as Partial<PageLayout> | undefined;
  return { ...DEFAULT_LAYOUT, ...(raw ?? {}), margins: { ...DEFAULT_LAYOUT.margins, ...(raw?.margins ?? {}) } };
}

export function docHTML(doc: Y.Doc): string {
  return generateHTML(docJSON(doc), extensions());
}

/** Initial Yjs state from HTML (templates, .docx, .html, .md). */
export function htmlToUpdate(html: string, layout?: Partial<PageLayout>): { update: Uint8Array; preview: string } {
  const json = generateJSON(html, extensions());
  const doc = prosemirrorJSONToYDoc(docSchema(), json, FIELD);
  if (layout) doc.getMap("settings").set("layout", { ...DEFAULT_LAYOUT, ...layout });
  const preview = plainText(json).slice(0, 1200);
  return { update: Y.encodeStateAsUpdate(doc), preview };
}

// ---------- Text and Markdown ----------

const BLOCKS = new Set(["paragraph", "heading", "codeBlock", "blockquote", "listItem", "taskItem", "tableRow", "horizontalRule", "pageBreak", "image"]);

export function plainText(node: JSONContent): string {
  const out: string[] = [];
  const walk = (n: JSONContent) => {
    if (n.type === "text") out.push(n.text ?? "");
    else if (n.type === "hardBreak") out.push("\n");
    else if (n.type === "footnote") out.push(`[${(n.attrs?.text as string) ?? ""}]`);
    else if (n.type === "tableCell" || n.type === "tableHeader") {
      n.content?.forEach(walk);
      out.push("\t");
      return;
    }
    if (n.type !== "text" && n.type !== "deletion") n.content?.forEach(walk);
    if (n.type && BLOCKS.has(n.type)) out.push("\n");
  };
  walk(node);
  return out
    .join("")
    .replace(/\t\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function isDeleted(n: JSONContent) {
  return n.marks?.some((m) => m.type === "deletion");
}

function mdInline(nodes: JSONContent[] | undefined, notes: string[]): string {
  let s = "";
  for (const n of nodes ?? []) {
    if (n.type === "hardBreak") s += "  \n";
    else if (n.type === "footnote") {
      notes.push((n.attrs?.text as string) ?? "");
      s += `[^${notes.length}]`;
    } else if (n.type === "image") s += `![${n.attrs?.alt ?? ""}](${n.attrs?.src ?? ""})`;
    else if (n.type === "text" && !isDeleted(n)) {
      let t = (n.text ?? "").replace(/([\\`*_[\]])/g, "\\$1");
      const marks = n.marks ?? [];
      const has = (k: string) => marks.some((m) => m.type === k);
      if (has("code")) t = "`" + (n.text ?? "") + "`";
      if (has("bold")) t = `**${t}**`;
      if (has("italic")) t = `*${t}*`;
      if (has("strike")) t = `~~${t}~~`;
      const link = marks.find((m) => m.type === "link");
      if (link) t = `[${t}](${link.attrs?.href ?? ""})`;
      s += t;
    }
  }
  return s;
}

export function toMarkdown(root: JSONContent): string {
  const notes: string[] = [];
  const block = (n: JSONContent, indent: string): string => {
    switch (n.type) {
      case "heading":
        return `${"#".repeat((n.attrs?.level as number) ?? 1)} ${mdInline(n.content, notes)}`;
      case "paragraph":
        return mdInline(n.content, notes);
      case "blockquote":
        return (n.content ?? []).map((c) => block(c, "")).join("\n\n").split("\n").map((l) => `> ${l}`).join("\n");
      case "codeBlock":
        return "```" + ((n.attrs?.language as string) ?? "") + "\n" + (n.content ?? []).map((c) => c.text ?? "").join("") + "\n```";
      case "horizontalRule":
        return "---";
      case "pageBreak":
        return "<div style=\"page-break-after: always\"></div>";
      case "tableOfContents":
        return "";
      case "image":
        return `![${n.attrs?.alt ?? ""}](${n.attrs?.src ?? ""})`;
      case "bulletList":
      case "orderedList":
      case "taskList": {
        let i = (n.attrs?.start as number) ?? 1;
        return (n.content ?? [])
          .map((li) => {
            const marker = n.type === "orderedList" ? `${i++}.` : n.type === "taskList" ? `- [${li.attrs?.checked ? "x" : " "}]` : "-";
            const inner = (li.content ?? []).map((c) => block(c, indent + "   ")).join("\n");
            return `${indent}${marker} ${inner.replace(new RegExp(`^${indent}   `), "")}`;
          })
          .join("\n");
      }
      case "table": {
        const rows = (n.content ?? []).map((r) => (r.content ?? []).map((c) => (c.content ?? []).map((p) => mdInline(p.content, notes)).join(" ").replace(/\|/g, "\\|")));
        if (!rows.length) return "";
        const w = Math.max(...rows.map((r) => r.length));
        const line = (r: string[]) => `| ${Array.from({ length: w }, (_, k) => r[k] ?? "").join(" | ")} |`;
        return [line(rows[0]), `|${" --- |".repeat(w)}`, ...rows.slice(1).map(line)].join("\n");
      }
      default:
        return (n.content ?? []).map((c) => block(c, indent)).join("\n\n");
    }
  };
  let md = (root.content ?? []).map((c) => block(c, "")).filter((s) => s !== "").join("\n\n");
  if (notes.length) md += "\n\n" + notes.map((t, i) => `[^${i + 1}]: ${t}`).join("\n");
  return md + "\n";
}

// ---------- Standalone HTML (also the basis for PDF) ----------

export function standaloneHTML(title: string, doc: Y.Doc): string {
  const l = readLayout(doc);
  const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
  const notes: string[] = [];
  let body = docHTML(doc).replace(/<sup data-footnote="([^"]*)"[^>]*><\/sup>/g, (_m, t: string) => {
    notes.push(t);
    return `<sup class="fn"><a href="#fn${notes.length}" id="fnref${notes.length}">${notes.length}</a></sup>`;
  });
  body = body.replace(/<div data-toc="" class="doc-toc"><\/div>/g, () => tocHTML(docJSON(doc)));
  if (notes.length) body += `<hr><ol class="footnotes">${notes.map((t, i) => `<li id="fn${i + 1}">${t} <a href="#fnref${i + 1}">↩</a></li>`).join("")}</ol>`;
  const size = l.size === "letter" ? "letter" : "A4";
  return `<!DOCTYPE html>
<html lang="es"><head><meta charset="utf-8"><title>${esc(title)}</title>
<style>
@page { size: ${size}; margin: ${l.margins.top}mm ${l.margins.right}mm ${l.margins.bottom}mm ${l.margins.left}mm; }
body { font-family: Arial, Helvetica, sans-serif; font-size: 11pt; line-height: 1.5; color: #111; max-width: ${pageSizePx(l.size).w}px; margin: 0 auto; }
table { border-collapse: collapse; width: 100%; } td, th { border: 1px solid #999; padding: 4px 8px; vertical-align: top; }
img { max-width: 100%; } blockquote { border-left: 3px solid #ccc; margin-left: 0; padding-left: 12px; color: #444; }
pre { background: #f4f4f5; padding: 10px; border-radius: 4px; white-space: pre-wrap; }
ul[data-type="taskList"] { list-style: none; padding-left: 4px; } ul[data-type="taskList"] li { display: flex; gap: 6px; }
ul[data-type="taskList"] li > label { flex: none; } ul[data-type="taskList"] li > div > p { margin: 0; }
div[data-page-break] { break-after: page; page-break-after: always; }
ins.doc-ins { color: #15803d; } del.doc-del { color: #b91c1c; }
.footnotes { font-size: 9pt; }
</style></head><body>
${body}
</body></html>`;
}

function tocHTML(json: JSONContent): string {
  const heads = (json.content ?? []).filter((n) => n.type === "heading");
  return `<nav class="toc"><p><strong>Índice</strong></p>${heads.map((h) => `<p style="margin:2px 0 2px ${((h.attrs?.level as number) - 1) * 16}px">${plainText(h)}</p>`).join("")}</nav>`;
}

// ---------- .docx ----------

function hex(c: unknown): string | undefined {
  if (typeof c !== "string" || !c) return undefined;
  const s = c.trim();
  if (/^#[0-9a-f]{6}$/i.test(s)) return s.slice(1).toUpperCase();
  if (/^#[0-9a-f]{3}$/i.test(s)) return s.slice(1).split("").map((x) => x + x).join("").toUpperCase();
  const m = s.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)/);
  if (m) return [m[1], m[2], m[3]].map((x) => Number(x).toString(16).padStart(2, "0")).join("").toUpperCase();
  return undefined;
}

function halfPoints(size: unknown): number | undefined {
  if (typeof size !== "string") return undefined;
  const n = parseFloat(size);
  if (!n) return undefined;
  return Math.round((size.endsWith("px") ? n * 0.75 : n) * 2);
}

async function imageData(src: string): Promise<{ data: Uint8Array; type: "png" | "jpg" | "gif" | "bmp"; w: number; h: number } | null> {
  try {
    let blob: Blob;
    const m = src.match(/^data:([^;,]+)(;base64)?,(.*)$/s);
    if (m) {
      // No fetch: the CSP (connect-src 'self') doesn't allow reading data: URLs with fetch.
      const raw = m[2] ? atob(m[3]) : decodeURIComponent(m[3]);
      const bytes = new Uint8Array(raw.length);
      for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
      blob = new Blob([bytes], { type: m[1] });
    } else {
      if (new URL(src, location.href).origin !== location.origin) return null;
      blob = await (await fetch(src, { credentials: "same-origin" })).blob();
    }
    const data = new Uint8Array(await blob.arrayBuffer());
    const t = blob.type.includes("png") ? "png" : blob.type.includes("gif") ? "gif" : blob.type.includes("bmp") ? "bmp" : blob.type.includes("jpeg") || blob.type.includes("jpg") ? "jpg" : null;
    if (!t) return null;
    const bmp = await createImageBitmap(blob).catch(() => null);
    const w = bmp?.width ?? 400;
    const h = bmp?.height ?? 300;
    bmp?.close();
    return { data, type: t, w, h };
  } catch {
    return null;
  }
}

export async function toDocx(title: string, doc: Y.Doc): Promise<Blob> {
  const d = await import("docx");
  const json = docJSON(doc);
  const l = readLayout(doc);
  const notes: Record<string, { children: InstanceType<typeof d.Paragraph>[] }> = {};
  let noteId = 0;
  let revId = 0;
  const maxImgW = pageSizePx(l.size).w - (l.margins.left + l.margins.right) * (96 / 25.4);
  type Run = InstanceType<typeof d.TextRun> | InstanceType<typeof d.ExternalHyperlink> | InstanceType<typeof d.ImageRun> | InstanceType<typeof d.FootnoteReferenceRun> | InstanceType<typeof d.InsertedTextRun> | InstanceType<typeof d.DeletedTextRun>;

  const runs = async (nodes: JSONContent[] | undefined, base: Record<string, unknown> = {}): Promise<Run[]> => {
    const out: Run[] = [];
    for (const n of nodes ?? []) {
      if (n.type === "hardBreak") out.push(new d.TextRun({ text: "", break: 1 }));
      else if (n.type === "footnote") {
        noteId++;
        notes[String(noteId)] = { children: [new d.Paragraph({ text: (n.attrs?.text as string) ?? "" })] };
        out.push(new d.FootnoteReferenceRun(noteId));
      } else if (n.type === "image") {
        const img = await imageData(n.attrs?.src as string);
        if (img) {
          const scale = Math.min(1, maxImgW / img.w);
          out.push(new d.ImageRun({ type: img.type, data: img.data, transformation: { width: Math.round(img.w * scale), height: Math.round(img.h * scale) } }));
        }
      } else if (n.type === "text") {
        const marks = n.marks ?? [];
        const get = (k: string) => marks.find((m) => m.type === k);
        const style = get("textStyle")?.attrs ?? {};
        const hl = get("highlight");
        const opts: Record<string, unknown> = {
          ...base,
          text: n.text ?? "",
          bold: !!get("bold") || undefined,
          italics: !!get("italic") || undefined,
          strike: !!get("strike") || undefined,
          underline: get("underline") ? {} : undefined,
          color: hex(style.color),
          size: halfPoints(style.fontSize),
          font: typeof style.fontFamily === "string" ? style.fontFamily.split(",")[0].replace(/["']/g, "").trim() : get("code") ? "Courier New" : undefined,
          shading: hl || style.backgroundColor ? { type: d.ShadingType.CLEAR, color: "auto", fill: hex(hl?.attrs?.color) ?? hex(style.backgroundColor) ?? "FFF59D" } : undefined,
        };
        const link = get("link");
        const ins = get("insertion");
        const del = get("deletion");
        const rev = (m: typeof ins) => ({ id: ++revId, author: String(m?.attrs?.name || "RustMail"), date: new Date(Number(m?.attrs?.at) || Date.now()).toISOString() });
        if (ins) out.push(new d.InsertedTextRun({ ...(opts as object), ...rev(ins) } as ConstructorParameters<typeof d.InsertedTextRun>[0]));
        else if (del) out.push(new d.DeletedTextRun({ ...(opts as object), ...rev(del) } as ConstructorParameters<typeof d.DeletedTextRun>[0]));
        else if (link) out.push(new d.ExternalHyperlink({ link: String(link.attrs?.href ?? ""), children: [new d.TextRun({ ...(opts as object), style: "Hyperlink" } as ConstructorParameters<typeof d.TextRun>[0])] }));
        else out.push(new d.TextRun(opts as ConstructorParameters<typeof d.TextRun>[0]));
      }
    }
    return out;
  };

  const align = (a: unknown) =>
    a === "center" ? d.AlignmentType.CENTER : a === "right" ? d.AlignmentType.RIGHT : a === "justify" ? d.AlignmentType.JUSTIFIED : undefined;
  const headingLevel = [d.HeadingLevel.HEADING_1, d.HeadingLevel.HEADING_2, d.HeadingLevel.HEADING_3, d.HeadingLevel.HEADING_4, d.HeadingLevel.HEADING_5, d.HeadingLevel.HEADING_6];
  const spacing = (lh: unknown) => {
    const v = parseFloat(String(lh ?? ""));
    return v ? { line: Math.round(v * 240) } : undefined;
  };

  type Child = InstanceType<typeof d.Paragraph> | InstanceType<typeof d.Table> | InstanceType<typeof d.TableOfContents>;
  let orderedInstance = 0;
  const blocks = async (nodes: JSONContent[] | undefined, list?: { kind: "bullet" | "ordered" | "task"; level: number; instance: number; checked?: boolean }): Promise<Child[]> => {
    const out: Child[] = [];
    for (const n of nodes ?? []) {
      const a = n.attrs ?? {};
      const listProps = list
        ? list.kind === "ordered"
          ? { numbering: { reference: "rustmail-num", level: Math.min(list.level, 8), instance: list.instance } }
          : list.kind === "bullet"
            ? { bullet: { level: Math.min(list.level, 8) } }
            : { indent: { left: 360 * (list.level + 1) } }
        : {};
      switch (n.type) {
        case "paragraph":
        case "heading": {
          const pre = list?.kind === "task" ? [new d.TextRun({ text: list.checked ? "☑ " : "☐ " })] : [];
          out.push(
            new d.Paragraph({
              children: [...pre, ...(await runs(n.content))],
              heading: n.type === "heading" ? headingLevel[((a.level as number) ?? 1) - 1] : undefined,
              alignment: align(a.textAlign),
              spacing: spacing(a.lineHeight),
              indent: a.indent ? { left: 720 * (a.indent as number) } : undefined,
              ...listProps,
            }),
          );
          if (list?.kind === "task") list = { ...list, checked: undefined };
          break;
        }
        case "codeBlock":
          for (const line of (n.content ?? []).map((c) => c.text ?? "").join("").split("\n"))
            out.push(new d.Paragraph({ children: [new d.TextRun({ text: line, font: "Courier New", size: 20 })], shading: { type: d.ShadingType.CLEAR, color: "auto", fill: "F4F4F5" } }));
          break;
        case "blockquote":
          for (const c of await blocks(n.content)) out.push(c);
          break;
        case "horizontalRule":
          out.push(new d.Paragraph({ children: [], border: { bottom: { style: d.BorderStyle.SINGLE, size: 6, color: "999999", space: 1 } } }));
          break;
        case "pageBreak":
          out.push(new d.Paragraph({ children: [new d.PageBreak()] }));
          break;
        case "tableOfContents":
          out.push(new d.TableOfContents(t("toc.title"), { hyperlink: true, headingStyleRange: "1-3" }));
          break;
        case "image":
          out.push(new d.Paragraph({ children: await runs([n]) }));
          break;
        case "bulletList":
        case "orderedList":
        case "taskList": {
          const kind = n.type === "bulletList" ? "bullet" : n.type === "orderedList" ? "ordered" : "task";
          const level = list ? list.level + 1 : 0;
          const instance = kind === "ordered" ? ++orderedInstance : 0;
          for (const li of n.content ?? []) for (const c of await blocks(li.content, { kind, level, instance, checked: kind === "task" ? !!li.attrs?.checked : undefined })) out.push(c);
          break;
        }
        case "table": {
          const rows = [];
          for (const r of n.content ?? []) {
            const cells = [];
            for (const c of r.content ?? []) {
              const kids = (await blocks(c.content)).filter((x): x is InstanceType<typeof d.Paragraph> | InstanceType<typeof d.Table> => !(x instanceof d.TableOfContents));
              cells.push(
                new d.TableCell({
                  children: kids.length ? kids : [new d.Paragraph("")],
                  columnSpan: (c.attrs?.colspan as number) > 1 ? (c.attrs?.colspan as number) : undefined,
                  rowSpan: (c.attrs?.rowspan as number) > 1 ? (c.attrs?.rowspan as number) : undefined,
                  shading: c.type === "tableHeader" ? { type: d.ShadingType.CLEAR, color: "auto", fill: "F1F5F9" } : undefined,
                }),
              );
            }
            rows.push(new d.TableRow({ children: cells, tableHeader: r.content?.[0]?.type === "tableHeader" }));
          }
          if (rows.length) out.push(new d.Table({ rows, width: { size: 100, type: d.WidthType.PERCENTAGE } }));
          break;
        }
        default:
          for (const c of await blocks(n.content, list)) out.push(c);
      }
    }
    return out;
  };

  const children = await blocks(json.content);
  const field = (tpl: string) => {
    const parts: (string | (typeof d.PageNumber)[keyof typeof d.PageNumber])[] = [];
    tpl.split(/(\{n\}|\{total\})/).forEach((p) => {
      if (p === "{n}") parts.push(d.PageNumber.CURRENT);
      else if (p === "{total}") parts.push(d.PageNumber.TOTAL_PAGES);
      else if (p) parts.push(p);
    });
    return new d.Paragraph({ alignment: d.AlignmentType.CENTER, children: [new d.TextRun({ children: parts, color: "666666", size: 18 })] });
  };
  const footTpl = l.footer || (l.pageNumbers ? "{n}" : "");
  const twip = (mm: number) => Math.round((mm / 25.4) * 1440);
  const document = new d.Document({
    title,
    creator: "RustMail",
    features: { updateFields: children.some((c) => c instanceof d.TableOfContents) },
    footnotes: notes,
    numbering: {
      config: [
        {
          reference: "rustmail-num",
          levels: Array.from({ length: 9 }, (_, i) => ({
            level: i,
            format: [d.LevelFormat.DECIMAL, d.LevelFormat.LOWER_LETTER, d.LevelFormat.LOWER_ROMAN][i % 3],
            text: `%${i + 1}.`,
            alignment: d.AlignmentType.START,
            style: { paragraph: { indent: { left: 720 * (i + 1), hanging: 360 } } },
          })),
        },
      ],
    },
    sections: [
      {
        properties: {
          page: {
            size: l.size === "letter" ? { width: 12240, height: 15840 } : { width: 11906, height: 16838 },
            margin: { top: twip(l.margins.top), right: twip(l.margins.right), bottom: twip(l.margins.bottom), left: twip(l.margins.left) },
          },
        },
        headers: l.header ? { default: new d.Header({ children: [field(l.header)] }) } : undefined,
        footers: footTpl ? { default: new d.Footer({ children: [field(footTpl)] }) } : undefined,
        children: children.length ? children : [new d.Paragraph("")],
      },
    ],
  });
  return d.Packer.toBlob(document);
}

// ---------- Import ----------

export async function fromDocx(file: Blob): Promise<{ update: Uint8Array; preview: string }> {
  const mammoth = (await import("mammoth")).default;
  const r = await mammoth.convertToHtml(
    { arrayBuffer: await file.arrayBuffer() },
    {
      styleMap: ["p[style-name='Title'] => h1:fresh", "p[style-name='Subtitle'] => h2:fresh", "u => u", "strike => s"],
    },
  );
  return htmlToUpdate(r.value || "<p></p>");
}

export async function markdownToHTML(md: string): Promise<string> {
  const { marked } = await import("marked");
  return marked.parse(md, { gfm: true, breaks: false, async: false }) as string;
}

function textToHTML(t: string): string {
  const esc = (s: string) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]!);
  return t
    .replace(/\r\n?/g, "\n")
    .split(/\n{2,}/)
    .map((p) => `<p>${esc(p).replace(/\n/g, "<br>")}</p>`)
    .join("");
}

/** Extracts the body of foreign HTML and removes scripts and styles (the editor schema filters the rest). */
function cleanHTML(html: string): string {
  const d = new DOMParser().parseFromString(html, "text/html");
  d.querySelectorAll("script, style, link, meta, iframe, object, embed").forEach((e) => e.remove());
  return d.body.innerHTML;
}

// ---------- Registration ----------

let registered = false;

export function registerDocFormats() {
  if (registered) return;
  registered = true;
  registerExport({ kind: "doc", id: "docx", label: "Document (.docx)", ext: "docx", export: ({ doc, title }) => toDocx(title, doc) });
  registerExport({
    kind: "doc",
    id: "pdf",
    get label() {
      return t("format.pdf");
    },
    ext: "pdf",
    export: async () => {
      // The PDF is produced by the browser's print dialog with the print stylesheet.
      window.dispatchEvent(new CustomEvent("rustmail:docs-print", { detail: { pdf: true } }));
      return null;
    },
  });
  registerExport({ kind: "doc", id: "html", get label() {
      return t("format.html");
    }, ext: "html", export: async ({ doc, title }) => new Blob([standaloneHTML(title, doc)], { type: "text/html;charset=utf-8" }) });
  registerExport({ kind: "doc", id: "md", label: "Markdown (.md)", ext: "md", export: async ({ doc }) => new Blob([toMarkdown(docJSON(doc))], { type: "text/markdown;charset=utf-8" }) });
  registerExport({ kind: "doc", id: "txt", get label() {
      return t("format.txtExport");
    }, ext: "txt", export: async ({ doc }) => new Blob([plainText(docJSON(doc)) + "\n"], { type: "text/plain;charset=utf-8" }) });

  registerImport({
    kind: "doc",
    id: "docx",
    label: "Document (.docx)",
    exts: [".docx"],
    mimes: ["application/vnd.openxmlformats-officedocument.wordprocessingml.document"],
    import: (file) => fromDocx(file),
  });
  registerImport({ kind: "doc", id: "html", get label() {
      return t("format.html");
    }, exts: [".html", ".htm"], mimes: ["text/html"], import: async (file) => htmlToUpdate(cleanHTML(await file.text())) });
  registerImport({ kind: "doc", id: "md", label: "Markdown (.md)", exts: [".md", ".markdown"], mimes: ["text/markdown"], import: async (file) => htmlToUpdate(cleanHTML(await markdownToHTML(await file.text()))) });
  registerImport({ kind: "doc", id: "txt", get label() {
      return t("format.txtImport");
    }, exts: [".txt"], mimes: ["text/plain"], import: async (file) => htmlToUpdate(textToHTML(await file.text())) });
}

registerDocFormats();
