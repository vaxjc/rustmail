// Extensiones de TipTap de Documentos: el esquema (compartido por el editor, la vista previa de versiones
// y las conversiones) y los complementos propios (salto de página, índice, notas al pie, sangría,
// modo sugerencia, resaltado de comentarios y de búsqueda).
import { Extension, Mark, Node, mergeAttributes, type AnyExtension, type Editor } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { TextStyle, Color, FontFamily, FontSize, BackgroundColor } from "@tiptap/extension-text-style";
import TextAlign from "@tiptap/extension-text-align";
import Highlight from "@tiptap/extension-highlight";
import Image from "@tiptap/extension-image";
import { TaskList, TaskItem } from "@tiptap/extension-list";
import { Table, TableRow, TableCell, TableHeader } from "@tiptap/extension-table";
import { CharacterCount, Placeholder } from "@tiptap/extensions";
import { Plugin, PluginKey, TextSelection, type EditorState, type Transaction } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import type { Node as PMNode } from "@tiptap/pm/model";

declare module "@tiptap/core" {
  interface Commands<ReturnType> {
    docsExtras: {
      setPageBreak: () => ReturnType;
      insertToc: () => ReturnType;
      insertFootnote: (text: string) => ReturnType;
      indent: () => ReturnType;
      setLineSpacing: (value: string | null) => ReturnType;
      outdent: () => ReturnType;
      acceptSuggestion: (all?: boolean) => ReturnType;
      rejectSuggestion: (all?: boolean) => ReturnType;
    };
  }
}

// ---------- Nodos propios ----------

export const PageBreak = Node.create({
  name: "pageBreak",
  group: "block",
  atom: true,
  selectable: true,
  parseHTML: () => [{ tag: "div[data-page-break]" }, { tag: "hr.page-break" }],
  renderHTML: () => ["div", { "data-page-break": "", class: "doc-page-break" }],
  addCommands() {
    return {
      setPageBreak:
        () =>
        ({ chain }) =>
          chain().insertContent({ type: this.name }).focus().run(),
    };
  },
  addKeyboardShortcuts() {
    return { "Mod-Enter": () => this.editor.commands.setPageBreak() };
  },
});

/** Índice: se dibuja con los títulos del documento y se actualiza solo. */
export const TableOfContents = Node.create({
  name: "tableOfContents",
  group: "block",
  atom: true,
  selectable: true,
  parseHTML: () => [{ tag: "div[data-toc]" }],
  renderHTML: () => ["div", { "data-toc": "", class: "doc-toc" }],
  addCommands() {
    return {
      insertToc:
        () =>
        ({ chain }) =>
          chain().insertContent({ type: this.name }).focus().run(),
    };
  },
  addNodeView() {
    return ({ editor }) => {
      const dom = document.createElement("div");
      dom.className = "doc-toc";
      dom.contentEditable = "false";
      const render = () => {
        const heads = headings(editor.state.doc);
        dom.replaceChildren();
        const title = document.createElement("div");
        title.className = "doc-toc-title";
        title.textContent = "Índice";
        dom.appendChild(title);
        if (!heads.length) {
          const p = document.createElement("div");
          p.className = "doc-toc-empty";
          p.textContent = "Añade títulos (Título 1, 2, 3…) y aparecerán aquí.";
          dom.appendChild(p);
        }
        for (const h of heads) {
          const a = document.createElement("a");
          a.className = `doc-toc-item l${h.level}`;
          a.textContent = h.text || "(sin texto)";
          a.href = "#";
          a.onclick = (e) => {
            e.preventDefault();
            scrollToPos(editor, h.pos);
          };
          dom.appendChild(a);
        }
      };
      render();
      editor.on("update", render);
      return { dom, destroy: () => editor.off("update", render), ignoreMutation: () => true };
    };
  },
});

/** Nota al pie: un número en el texto; las notas se listan al final del documento. */
export const Footnote = Node.create({
  name: "footnote",
  group: "inline",
  inline: true,
  atom: true,
  selectable: true,
  addAttributes() {
    return { text: { default: "" } };
  },
  parseHTML: () => [{ tag: "sup[data-footnote]", getAttrs: (el) => ({ text: (el as HTMLElement).getAttribute("data-footnote") ?? "" }) }],
  renderHTML: ({ HTMLAttributes }) => ["sup", { "data-footnote": HTMLAttributes.text, class: "doc-fn", title: HTMLAttributes.text }],
  addCommands() {
    return {
      insertFootnote:
        (text: string) =>
        ({ chain }) =>
          chain().insertContent({ type: this.name, attrs: { text } }).run(),
    };
  },
});

/** Sangría de párrafos y títulos (fuera de listas): 0–8 niveles. */
export const Indent = Extension.create({
  name: "indent",
  addGlobalAttributes() {
    return [
      {
        types: ["paragraph", "heading"],
        attributes: {
          indent: {
            default: 0,
            parseHTML: (el) => Math.min(8, Math.round((parseInt((el as HTMLElement).style.marginLeft || "0", 10) || 0) / 36)),
            renderHTML: (a) => (a.indent ? { style: `margin-left: ${a.indent * 36}px` } : {}),
          },
          // Interlineado del párrafo (1, 1.15, 1.5, 2…).
          lineHeight: {
            default: null,
            parseHTML: (el) => {
              const v = parseFloat((el as HTMLElement).style.lineHeight || "");
              return v && v < 5 ? String(v) : null;
            },
            renderHTML: (a) => (a.lineHeight ? { style: `line-height: ${a.lineHeight}` } : {}),
          },
        },
      },
    ];
  },
  addCommands() {
    const change =
      (delta: number) =>
      () =>
      ({ state, tr, dispatch }: { state: EditorState; tr: Transaction; dispatch?: (tr: Transaction) => void }) => {
        let changed = false;
        state.doc.nodesBetween(state.selection.from, state.selection.to, (node, pos) => {
          if (node.type.name === "paragraph" || node.type.name === "heading") {
            const v = Math.max(0, Math.min(8, (node.attrs.indent ?? 0) + delta));
            if (v !== node.attrs.indent) {
              tr.setNodeMarkup(pos, undefined, { ...node.attrs, indent: v });
              changed = true;
            }
            return false;
          }
          return true;
        });
        if (changed && dispatch) dispatch(tr);
        return changed;
      };
    const setLineSpacing =
      (value: string | null) =>
      ({ state, tr, dispatch }: { state: EditorState; tr: Transaction; dispatch?: (tr: Transaction) => void }) => {
        state.doc.nodesBetween(state.selection.from, state.selection.to, (node, pos) => {
          if (node.type.name === "paragraph" || node.type.name === "heading") {
            tr.setNodeMarkup(pos, undefined, { ...node.attrs, lineHeight: value });
            return false;
          }
          return true;
        });
        if (dispatch) dispatch(tr);
        return true;
      };
    return { indent: change(1), outdent: change(-1), setLineSpacing };
  },
  addKeyboardShortcuts() {
    return {
      Tab: () => {
        const e = this.editor;
        if (e.isActive("listItem")) return e.commands.sinkListItem("listItem");
        if (e.isActive("taskItem")) return e.commands.sinkListItem("taskItem");
        if (e.isActive("table")) return false;
        return e.commands.indent();
      },
      "Shift-Tab": () => {
        const e = this.editor;
        if (e.isActive("listItem")) return e.commands.liftListItem("listItem");
        if (e.isActive("taskItem")) return e.commands.liftListItem("taskItem");
        if (e.isActive("table")) return false;
        return e.commands.outdent();
      },
    };
  },
});

// ---------- Modo sugerencia (control de cambios) ----------

const suggestionAttrs = {
  user: { default: "" },
  name: { default: "" },
  at: { default: 0 },
};

export const Insertion = Mark.create({
  name: "insertion",
  inclusive: true,
  excludes: "deletion",
  addAttributes: () => suggestionAttrs,
  parseHTML: () => [{ tag: "ins[data-suggestion]" }],
  renderHTML: ({ HTMLAttributes }) => ["ins", mergeAttributes({ "data-suggestion": "", class: "doc-ins", title: `Sugerido por ${HTMLAttributes.name}` }, {})],
});

export const Deletion = Mark.create({
  name: "deletion",
  inclusive: false,
  excludes: "insertion",
  addAttributes: () => suggestionAttrs,
  parseHTML: () => [{ tag: "del[data-suggestion]" }],
  renderHTML: ({ HTMLAttributes }) => ["del", { "data-suggestion": "", class: "doc-del", title: `Eliminación sugerida por ${HTMLAttributes.name}` }],
});

export type SuggestUser = { id: string; name: string };
export const suggestKey = new PluginKey<{ on: boolean; user: SuggestUser | null }>("suggesting");

/**
 * Con el modo sugerencia activo, lo que se escribe queda marcado como inserción y lo que se borra
 * como eliminación (tachado) en vez de desaparecer. Aceptar/Rechazar lo aplica o lo deshace.
 */
export const Suggesting = Extension.create({
  name: "suggesting",
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: suggestKey,
        state: {
          init: () => ({ on: false, user: null as SuggestUser | null }),
          apply: (tr, v) => (tr.getMeta(suggestKey) as typeof v | undefined) ?? v,
        },
        props: {
          handleTextInput(view, from, to, text) {
            const st = suggestKey.getState(view.state);
            if (!st?.on || !st.user) return false;
            const { schema } = view.state;
            const attrs = { user: st.user.id, name: st.user.name, at: Date.now() };
            let tr = view.state.tr;
            if (from !== to) tr = markDeleted(tr, from, to, attrs, view.state);
            const at = tr.mapping.map(to);
            tr.insert(at, schema.text(text, [schema.marks.insertion.create(attrs)]));
            tr.setSelection(TextSelection.create(tr.doc, at + text.length));
            view.dispatch(tr);
            return true;
          },
          handleKeyDown(view, event) {
            const st = suggestKey.getState(view.state);
            if (!st?.on || !st.user) return false;
            if (event.key !== "Backspace" && event.key !== "Delete") return false;
            const { from, to, empty } = view.state.selection;
            const attrs = { user: st.user.id, name: st.user.name, at: Date.now() };
            let a = from;
            let b = to;
            if (empty) {
              if (event.key === "Backspace") a = Math.max(0, from - 1);
              else b = Math.min(view.state.doc.content.size, to + 1);
              // No cruza límites de párrafo en modo sugerencia.
              const $a = view.state.doc.resolve(a);
              const $b = view.state.doc.resolve(b);
              if ($a.parent !== $b.parent || !$a.parent.isTextblock) return true;
            }
            const tr = markDeleted(view.state.tr, a, b, attrs, view.state);
            const cursor = event.key === "Backspace" ? tr.mapping.map(a, -1) : tr.mapping.map(b, 1);
            tr.setSelection(TextSelection.create(tr.doc, cursor));
            view.dispatch(tr);
            return true;
          },
          handlePaste(view, _event, slice) {
            const st = suggestKey.getState(view.state);
            if (!st?.on || !st.user) return false;
            const text = slice.content.textBetween(0, slice.content.size, "\n");
            if (!text) return true;
            const { from, to } = view.state.selection;
            const attrs = { user: st.user.id, name: st.user.name, at: Date.now() };
            let tr = view.state.tr;
            if (from !== to) tr = markDeleted(tr, from, to, attrs, view.state);
            const at = tr.mapping.map(to);
            tr.insert(at, view.state.schema.text(text.replace(/\n+/g, " "), [view.state.schema.marks.insertion.create(attrs)]));
            view.dispatch(tr);
            return true;
          },
        },
      }),
    ];
  },
  addCommands() {
    const resolve =
      (accept: boolean) =>
      (all = false) =>
      ({ state, tr, dispatch }: { state: EditorState; tr: Transaction; dispatch?: (tr: Transaction) => void }) => {
        const { from, to } = state.selection;
        const a = all ? 0 : from;
        const b = all ? state.doc.content.size : Math.max(to, from + 1);
        const ranges: { from: number; to: number; kind: "insertion" | "deletion" }[] = [];
        state.doc.nodesBetween(a, Math.min(b, state.doc.content.size), (node, pos) => {
          if (!node.isText) return true;
          for (const m of node.marks) {
            if (m.type.name === "insertion" || m.type.name === "deletion") ranges.push({ from: pos, to: pos + node.nodeSize, kind: m.type.name });
          }
          return false;
        });
        // Si el cursor está dentro de una sugerencia, se toma entera.
        if (!all && ranges.length === 0) return false;
        for (const r of ranges.sort((x, y) => y.from - x.from)) {
          const keep = accept ? r.kind === "insertion" : r.kind === "deletion";
          if (keep) tr.removeMark(r.from, r.to, state.schema.marks[r.kind]);
          else tr.delete(r.from, r.to);
        }
        if (dispatch) dispatch(tr);
        return true;
      };
    return { acceptSuggestion: resolve(true), rejectSuggestion: resolve(false) };
  },
});

function markDeleted(tr: Transaction, from: number, to: number, attrs: Record<string, unknown>, state: EditorState): Transaction {
  const del = state.schema.marks.deletion.create(attrs);
  // Lo insertado como sugerencia por la misma persona se borra de verdad; lo demás se tacha.
  const own: { from: number; to: number }[] = [];
  state.doc.nodesBetween(from, to, (node, pos) => {
    if (node.isText && node.marks.some((m) => m.type.name === "insertion" && m.attrs.user === attrs.user)) {
      own.push({ from: Math.max(pos, from), to: Math.min(pos + node.nodeSize, to) });
    }
  });
  tr.addMark(from, to, del);
  for (const r of own.reverse()) tr.delete(r.from, r.to);
  return tr;
}

export function setSuggesting(editor: Editor, on: boolean, user: SuggestUser | null) {
  editor.view.dispatch(editor.state.tr.setMeta(suggestKey, { on, user }));
}

export function isSuggesting(editor: Editor): boolean {
  return !!suggestKey.getState(editor.state)?.on;
}

// ---------- Resaltados (comentarios, búsqueda) ----------

export const highlightKey = new PluginKey<DecorationSet>("docHighlights");
type HighlightRange = { from: number; to: number; cls: string; id?: string };

/** Decoraciones puestas desde fuera (comentarios y búsqueda): `setHighlights(editor, grupo, rangos)`. */
export const Highlights = Extension.create({
  name: "docHighlights",
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: highlightKey,
        state: {
          init: () => ({ groups: {} as Record<string, HighlightRange[]>, set: DecorationSet.empty }),
          apply(tr, v, _old, state) {
            const meta = tr.getMeta(highlightKey) as { group: string; ranges: HighlightRange[] } | undefined;
            if (!meta) {
              if (!tr.docChanged) return v;
              const groups: Record<string, HighlightRange[]> = {};
              for (const [g, rs] of Object.entries(v.groups)) groups[g] = rs.map((r) => ({ ...r, from: tr.mapping.map(r.from), to: tr.mapping.map(r.to) })).filter((r) => r.to > r.from);
              return { groups, set: build(state, groups) };
            }
            const groups = { ...v.groups, [meta.group]: meta.ranges };
            return { groups, set: build(state, groups) };
          },
        },
        props: {
          decorations(state) {
            return (this.getState(state) as unknown as { set: DecorationSet }).set;
          },
        },
      }),
    ];
  },
});

function build(state: EditorState, groups: Record<string, HighlightRange[]>): DecorationSet {
  const decos: Decoration[] = [];
  const max = state.doc.content.size;
  for (const rs of Object.values(groups))
    for (const r of rs) {
      const from = Math.max(0, Math.min(r.from, max));
      const to = Math.max(from, Math.min(r.to, max));
      if (to > from) decos.push(Decoration.inline(from, to, { class: r.cls, ...(r.id ? { "data-hl": r.id } : {}) }));
    }
  return DecorationSet.create(state.doc, decos);
}

export function setHighlights(editor: Editor, group: string, ranges: HighlightRange[]) {
  if (editor.isDestroyed) return;
  const cur = (highlightKey.getState(editor.state) as unknown as { groups: Record<string, HighlightRange[]> } | undefined)?.groups[group] ?? [];
  const same = cur.length === ranges.length && cur.every((r, i) => r.from === ranges[i].from && r.to === ranges[i].to && r.cls === ranges[i].cls && r.id === ranges[i].id);
  if (same) return;
  editor.view.dispatch(editor.state.tr.setMeta(highlightKey, { group, ranges }).setMeta("addToHistory", false));
}

// ---------- Utilidades ----------

export type Heading = { level: number; text: string; pos: number };

export function headings(doc: PMNode): Heading[] {
  const out: Heading[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name === "heading") {
      out.push({ level: node.attrs.level as number, text: node.textContent, pos });
      return false;
    }
    return node.type.name !== "table";
  });
  return out;
}

export function scrollToPos(editor: Editor, pos: number) {
  editor.chain().focus().setTextSelection(pos + 1).run();
  const dom = editor.view.nodeDOM(pos) as HTMLElement | null;
  dom?.scrollIntoView?.({ behavior: "smooth", block: "center" });
}

export type Footnotes = { pos: number; text: string }[];

export function footnotes(doc: PMNode): Footnotes {
  const out: Footnotes = [];
  doc.descendants((node, pos) => {
    if (node.type.name === "footnote") out.push({ pos, text: node.attrs.text as string });
  });
  return out;
}

export const FONTS = ["Arial", "Georgia", "Times New Roman", "Verdana", "Courier New", "Trebuchet MS", "Garamond", "Calibri", "Roboto"];

/** Esquema común (sin colaboración): editor, vista previa, conversión de HTML y plantillas. */
export function baseExtensions(opts: { placeholder?: string; collab?: boolean } = {}): AnyExtension[] {
  return [
    StarterKit.configure({
      // Con colaboración, deshacer/rehacer lo lleva Yjs.
      undoRedo: opts.collab ? false : undefined,
      link: { openOnClick: false, autolink: true, defaultProtocol: "https", HTMLAttributes: { rel: "noopener noreferrer nofollow", target: "_blank" } },
      heading: { levels: [1, 2, 3, 4, 5, 6] },
    }),
    TextStyle,
    Color,
    BackgroundColor,
    FontFamily,
    FontSize,
    Highlight.configure({ multicolor: true }),
    TextAlign.configure({ types: ["heading", "paragraph"], alignments: ["left", "center", "right", "justify"] }),
    Image.configure({ inline: false, allowBase64: true }),
    TaskList,
    TaskItem.configure({ nested: true }),
    Table.configure({ resizable: true, allowTableNodeSelection: true }),
    TableRow,
    TableHeader,
    TableCell,
    CharacterCount,
    Placeholder.configure({ placeholder: opts.placeholder ?? "Escribe o pulsa «/» para insertar…" }),
    PageBreak,
    TableOfContents,
    Footnote,
    Indent,
    Insertion,
    Deletion,
    Suggesting,
    Highlights,
  ];
}
