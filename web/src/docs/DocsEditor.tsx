// Editor de RustMail Documentos (/docs/:id): TipTap sobre Yjs con el armazón común (web/src/office).
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useParams } from "react-router-dom";
import * as Y from "yjs";
import { useEditor, EditorContent, useEditorState } from "@tiptap/react";
import type { Editor } from "@tiptap/core";
import Collaboration from "@tiptap/extension-collaboration";
import CollaborationCaret from "@tiptap/extension-collaboration-caret";
import { absolutePositionToRelativePosition, relativePositionToAbsolutePosition, ySyncPluginKey } from "@tiptap/y-tiptap";
import {
  AlignCenter,
  AlignJustify,
  AlignLeft,
  AlignRight,
  Bold,
  CheckSquare,
  ChevronDown,
  Code,
  Highlighter,
  Image as ImageIcon,
  Indent as IndentIcon,
  Italic,
  Link2,
  List,
  ListOrdered,
  MessageSquarePlus,
  Minus,
  Outdent,
  Plus,
  Printer,
  Redo2,
  RemoveFormatting,
  Search,
  Strikethrough,
  Underline as UnderlineIcon,
  Undo2,
  X,
} from "lucide-react";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { useMedia } from "../lib/useMedia";
import { AiIcon } from "../lib/AiIcon";
import { useWritingAi } from "../mail/ai/write/aiWriteApi";
import { DrivePicker } from "../drive/Picker";
import { driveApi, errText } from "../drive/driveApi";
import { EditorShell, useCollab, useOfficeShell, userColor, type CollabState, type CommentAnchorAdapter, type MenuDef, type MenuEntry, type OfficeProvider } from "../office";
import { baseExtensions, FONTS, footnotes, headings, isSuggesting, scrollToPos, setHighlights, setSuggesting, type Heading } from "./extensions";
import { GAP, marginsPx, Pagination, pageSizePx, paginationKey, printCss, setLayout, headerText, type PageLayout } from "./pagination";
import { FIELD, readLayout } from "./formats";
import { FindReplace, FootnoteDialog, LinkDialog, PageSetupDialog, ShortcutsDialog, SpecialCharsDialog, WordCountDialog } from "./DocsDialogs";
import { DocsAi, type AiTask } from "./DocsAi";
import { SlashMenu } from "./SlashMenu";
import { VersionPreview } from "./VersionPreview";
import "./docs.css";

type Mode = "edit" | "suggest" | "view";
type DialogKind = "link" | "setup" | "count" | "chars" | "keys" | "footnote" | null;

const SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 60, 72];
const TEXT_COLORS = ["#000000", "#434343", "#666666", "#999999", "#b91c1c", "#ea580c", "#ca8a04", "#16a34a", "#0d9488", "#2563eb", "#4f46e5", "#9333ea", "#db2777", "#7f1d1d", "#14532d", "#1e3a8a"];
const HIGHLIGHTS = ["#fef08a", "#bbf7d0", "#bfdbfe", "#fbcfe8", "#fed7aa", "#e9d5ff", "#e5e7eb", "#fecaca"];
const SPACINGS = ["1", "1.15", "1.5", "2", "2.5", "3"];

// ---------- Imágenes ----------

const MAX_IMG = 1600;

async function imageToDataUrl(file: Blob): Promise<string> {
  if (!file.type.startsWith("image/")) throw new Error("No es una imagen");
  const raw = () =>
    new Promise<string>((res, rej) => {
      const fr = new FileReader();
      fr.onload = () => res(fr.result as string);
      fr.onerror = () => rej(fr.error);
      fr.readAsDataURL(file);
    });
  if (file.type === "image/svg+xml" || file.type === "image/gif") {
    if (file.size > 2 * 1024 * 1024) throw new Error("La imagen es demasiado grande (máximo 2 MB)");
    return raw();
  }
  const bmp = await createImageBitmap(file);
  const scale = Math.min(1, MAX_IMG / Math.max(bmp.width, bmp.height));
  if (scale === 1 && file.size < 400 * 1024) {
    bmp.close();
    return raw();
  }
  const c = document.createElement("canvas");
  c.width = Math.round(bmp.width * scale);
  c.height = Math.round(bmp.height * scale);
  c.getContext("2d")!.drawImage(bmp, 0, 0, c.width, c.height);
  bmp.close();
  return file.type === "image/png" ? c.toDataURL("image/png") : c.toDataURL("image/jpeg", 0.85);
}

// ---------- Página ----------

export default function DocsEditorPage() {
  const { id = "" } = useParams();
  const { user } = useAuth();
  const collabUser = useMemo(() => (user ? { name: user.name || user.email, email: user.email } : null), [user]);
  const { provider, state } = useCollab(id, collabUser);
  if (!provider || !state)
    return (
      <EditorShell kind="doc" itemId={id} provider={null} state={null} menus={[]}>
        {null}
      </EditorShell>
    );
  return <DocWorkspace key={`${id}:${state.generation}`} id={id} provider={provider} state={state} user={collabUser!} userId={user?.id ?? ""} />;
}

function DocWorkspace({ id, provider, state, user, userId }: { id: string; provider: OfficeProvider; state: CollabState; user: { name: string; email: string }; userId: string }) {
  const toast = useToast();
  const narrow = useMedia("(max-width: 900px)");
  const ai = useWritingAi();
  const [layout, setLayoutState] = useState<PageLayout>(() => readLayout(provider.doc));
  const [mode, setMode] = useState<Mode>("edit");
  const [outline, setOutline] = useState(() => localStorage.getItem("docs.outline") === "1");
  const [spell, setSpell] = useState(() => localStorage.getItem("docs.spell") !== "0");
  const [dialog, setDialog] = useState<DialogKind>(null);
  const [footnoteEdit, setFootnoteEdit] = useState<{ pos: number; text: string } | null>(null);
  const [find, setFind] = useState<null | "find" | "replace">(null);
  const [aiTask, setAiTask] = useState<AiTask | null>(null);
  const [picker, setPicker] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const canEdit = state.role === "editor" || state.role === "owner";
  const editable = canEdit && mode !== "view" && !state.denied;

  // Inserción de imágenes (subir, pegar, arrastrar) — referencia estable para editorProps.
  const insertImages = useRef<(files: File[], pos?: number) => void>(() => {});

  const editor = useEditor(
    {
      extensions: [
        ...baseExtensions({ collab: true }),
        Pagination,
        Collaboration.configure({ document: provider.doc, field: FIELD }),
        CollaborationCaret.configure({
          provider: { awareness: provider.awareness },
          user: { name: user.name, email: user.email, color: userColor(user.email) },
          render: (u: Record<string, string>) => {
            const caret = document.createElement("span");
            caret.className = "collaboration-carets__caret";
            caret.style.borderColor = u.color;
            const label = document.createElement("div");
            label.className = "collaboration-carets__label";
            label.style.backgroundColor = u.color;
            label.textContent = u.name;
            caret.appendChild(label);
            return caret;
          },
        }),
      ],
      editable: false,
      immediatelyRender: true,
      shouldRerenderOnTransaction: false,
      editorProps: {
        attributes: { class: "doc-prose", lang: "es", "aria-label": "Contenido del documento" },
        handlePaste: (_view, event) => {
          const files = [...(event.clipboardData?.files ?? [])].filter((f) => f.type.startsWith("image/"));
          if (!files.length) return false;
          insertImages.current(files);
          return true;
        },
        handleDrop: (view, event) => {
          const files = [...(event.dataTransfer?.files ?? [])].filter((f) => f.type.startsWith("image/"));
          if (!files.length) return false;
          const pos = view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos;
          insertImages.current(files, pos);
          return true;
        },
      },
    },
    [provider],
  );

  insertImages.current = (files, pos) => {
    if (!editor || !editable) return;
    void (async () => {
      for (const f of files) {
        try {
          const src = await imageToDataUrl(f);
          const content = { type: "image", attrs: { src, alt: f.name.replace(/\.[^.]+$/, "") } };
          if (pos !== undefined) editor.chain().focus().insertContentAt(pos, content).run();
          else editor.chain().focus().insertContent(content).run();
        } catch (e) {
          toast(`No se pudo insertar la imagen: ${errText(e)}`);
        }
      }
    })();
  };

  // Edición, modo sugerencia y revisión ortográfica.
  useEffect(() => {
    if (!editor) return;
    editor.setEditable(editable && state.synced);
  }, [editor, editable, state.synced]);
  useEffect(() => {
    if (!editor) return;
    setSuggesting(editor, mode === "suggest" && canEdit, { id: userId, name: user.name });
  }, [editor, mode, canEdit, userId, user.name]);
  useEffect(() => {
    editor?.view.dom.setAttribute("spellcheck", spell ? "true" : "false");
    localStorage.setItem("docs.spell", spell ? "1" : "0");
  }, [editor, spell]);
  useEffect(() => localStorage.setItem("docs.outline", outline ? "1" : "0"), [outline]);

  // Configuración de página compartida (Y.Map «settings»).
  useEffect(() => {
    const m = provider.doc.getMap<unknown>("settings");
    const on = () => setLayoutState(readLayout(provider.doc));
    m.observe(on);
    return () => m.unobserve(on);
  }, [provider]);
  const paged = !layout.pageless && !narrow;
  useEffect(() => {
    if (editor) setLayout(editor, { ...layout, pageless: !paged });
  }, [editor, layout, paged]);
  const saveLayout = (l: PageLayout) => provider.doc.getMap("settings").set("layout", l);

  // Impresión / PDF con @page según la configuración.
  const print = useCallback(() => {
    const style = document.createElement("style");
    style.textContent = printCss(layout);
    document.head.appendChild(style);
    document.body.classList.add("doc-printing");
    const done = () => {
      style.remove();
      document.body.classList.remove("doc-printing");
      window.removeEventListener("afterprint", done);
    };
    window.addEventListener("afterprint", done);
    window.print();
    setTimeout(done, 1000);
  }, [layout]);
  useEffect(() => {
    const on = () => {
      toast("Elige «Guardar como PDF» en el diálogo de impresión");
      print();
    };
    window.addEventListener("rustmail:docs-print", on);
    return () => window.removeEventListener("rustmail:docs-print", on);
  }, [print, toast]);

  // Atajos propios del editor.
  useEffect(() => {
    if (!editor) return;
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (!mod || e.altKey) return;
      const k = e.key.toLowerCase();
      if (k === "c" && e.shiftKey) {
        e.preventDefault();
        setDialog("count");
      } else if (e.key === "/") {
        e.preventDefault();
        setDialog("keys");
      } else if (e.key === "\\" && editable) {
        e.preventDefault();
        editor.chain().focus().unsetAllMarks().setLineSpacing(null).run();
      } else if (k === "f" && !e.shiftKey) {
        e.preventDefault();
        setFind("find");
      } else if (k === "h" && !e.shiftKey) {
        e.preventDefault();
        setFind("replace");
      } else if (k === "k" && !e.shiftKey && editor.isFocused && editable) {
        e.preventDefault();
        setDialog("link");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [editor, editable]);

  // Notas al pie: clic para editarlas.
  useEffect(() => {
    if (!editor) return;
    const onClick = (e: MouseEvent) => {
      const t = (e.target as HTMLElement).closest?.("sup.doc-fn");
      if (!t || !editor.isEditable) return;
      const pos = editor.view.posAtDOM(t, 0);
      const node = editor.state.doc.nodeAt(pos);
      if (node?.type.name === "footnote") setFootnoteEdit({ pos, text: node.attrs.text as string });
    };
    editor.view.dom.addEventListener("click", onClick);
    return () => editor.view.dom.removeEventListener("click", onClick);
  }, [editor]);

  // Comentarios anclados con posiciones relativas de Yjs.
  const lastThreads = useRef<{ threads: { id: string; anchor: string }[]; active: string | null }>({ threads: [], active: null });
  const comments = useMemo<CommentAnchorAdapter | undefined>(() => {
    if (!editor) return undefined;
    const frag = provider.doc.getXmlFragment(FIELD);
    const mapping = () => ySyncPluginKey.getState(editor.state)?.binding?.mapping;
    const resolve = (anchor: string): { from: number; to: number } | null => {
      const map = mapping();
      if (!map) return null;
      try {
        const a = JSON.parse(anchor) as { from: unknown; to: unknown };
        const from = relativePositionToAbsolutePosition(provider.doc, frag, Y.createRelativePositionFromJSON(a.from), map);
        const to = relativePositionToAbsolutePosition(provider.doc, frag, Y.createRelativePositionFromJSON(a.to), map);
        return from !== null && to !== null && to > from ? { from, to } : null;
      } catch {
        return null;
      }
    };
    return {
      capture: () => {
        const { from, to, empty } = editor.state.selection;
        const map = mapping();
        if (empty || !map) return null;
        const a = absolutePositionToRelativePosition(from, frag, map);
        const b = absolutePositionToRelativePosition(to, frag, map);
        return { anchor: JSON.stringify({ from: Y.relativePositionToJSON(a), to: Y.relativePositionToJSON(b) }), quote: editor.state.doc.textBetween(from, to, " ").slice(0, 500) };
      },
      exists: (anchor) => !!resolve(anchor),
      focus: (anchor) => {
        const r = resolve(anchor);
        if (!r) return;
        editor.commands.setTextSelection(r);
        const dom = editor.view.domAtPos(r.from).node;
        (dom.nodeType === 1 ? (dom as HTMLElement) : dom.parentElement)?.scrollIntoView({ block: "center", behavior: "smooth" });
      },
      highlight: (threads, active) => {
        lastThreads.current = { threads, active };
        const ranges = threads.flatMap((t) => {
          const r = resolve(t.anchor);
          return r ? [{ ...r, cls: t.id === active ? "doc-cmt active" : "doc-cmt", id: t.id }] : [];
        });
        setHighlights(editor, "comments", ranges);
      },
    };
  }, [editor, provider]);
  useEffect(() => {
    if (state.synced && comments) comments.highlight?.(lastThreads.current.threads, lastThreads.current.active);
  }, [state.synced, comments]);

  const pickFromDrive = async (files: { id: string; name: string; mime: string }[]) => {
    setPicker(false);
    for (const f of files) {
      if (!f.mime.startsWith("image/")) {
        toast(`«${f.name}» no es una imagen`);
        continue;
      }
      try {
        const res = await fetch(driveApi.contentUrl(f.id), { credentials: "same-origin" });
        if (!res.ok) throw new Error(`Error ${res.status}`);
        insertImages.current([new File([await res.blob()], f.name, { type: f.mime })]);
      } catch (e) {
        toast(errText(e));
      }
    }
  };

  const menus = useDocMenus({
    editor,
    canEdit: editable,
    ai,
    mode,
    setMode,
    outline,
    setOutline,
    spell,
    setSpell,
    paged: !layout.pageless,
    setPaged: (p) => saveLayout({ ...layout, pageless: !p }),
    setDialog,
    setFind,
    setAiTask,
    onImageUpload: () => fileInput.current?.click(),
    onImageDrive: () => setPicker(true),
  });

  return (
    <EditorShell
      kind="doc"
      itemId={id}
      provider={provider}
      state={state}
      menus={menus}
      fileExtra={[{ label: "Configurar página…", onClick: () => setDialog("setup") }]}
      exportApp={() => editor}
      onPrint={print}
      comments={comments}
      toolbar={editor ? <Toolbar editor={editor} canEdit={editable} mode={mode} setMode={setMode} canSuggest={canEdit} onLink={() => setDialog("link")} onImage={() => fileInput.current?.click()} onPrint={print} onFind={() => setFind("find")} /> : null}
      leftPanel={outline && editor && !narrow ? <Outline editor={editor} onClose={() => setOutline(false)} /> : null}
      headerExtra={
        ai && editor ? (
          <button type="button" className="icon-btn" aria-label="IA para escribir" title="IA para escribir" onClick={() => setAiTask(editor.state.selection.empty ? "write" : "rewrite")}>
            <AiIcon size={20} />
          </button>
        ) : null
      }
      renderPreview={(doc) => <VersionPreview doc={doc} />}
    >
      {editor && (
        <DocCanvas editor={editor} layout={layout} paged={paged} state={state} canEdit={editable}>
          {find && <FindReplace editor={editor} replace={find === "replace"} canEdit={editable} onClose={() => setFind(null)} />}
        </DocCanvas>
      )}
      <input
        ref={fileInput}
        type="file"
        accept="image/*"
        multiple
        hidden
        onChange={(e) => {
          insertImages.current([...(e.target.files ?? [])]);
          e.target.value = "";
        }}
      />
      {picker && <DrivePicker title="Insertar imagen desde Drive" mode="files" confirmLabel="Insertar" onClose={() => setPicker(false)} onPick={(_f, files) => pickFromDrive(files)} />}
      {editor && dialog === "link" && <LinkDialog editor={editor} onClose={() => setDialog(null)} />}
      {dialog === "setup" && <PageSetupDialog layout={layout} canEdit={canEdit} onSave={saveLayout} onClose={() => setDialog(null)} />}
      {editor && dialog === "count" && <WordCountDialog editor={editor} onClose={() => setDialog(null)} />}
      {editor && dialog === "chars" && <SpecialCharsDialog editor={editor} onClose={() => setDialog(null)} />}
      {dialog === "keys" && <ShortcutsDialog onClose={() => setDialog(null)} />}
      {editor && dialog === "footnote" && <FootnoteDialog initial="" onSave={(t) => editor.chain().focus().insertFootnote(t).run()} onClose={() => setDialog(null)} />}
      {editor && footnoteEdit && (
        <FootnoteDialog
          initial={footnoteEdit.text}
          onSave={(t) => editor.view.dispatch(editor.state.tr.setNodeAttribute(footnoteEdit.pos, "text", t))}
          onDelete={() => editor.view.dispatch(editor.state.tr.delete(footnoteEdit.pos, footnoteEdit.pos + 1))}
          onClose={() => setFootnoteEdit(null)}
        />
      )}
      {editor && aiTask && <DocsAi editor={editor} task={aiTask} title={document.title.replace(/ · [^·]* · RustMail$/, "")} onClose={() => setAiTask(null)} />}
    </EditorShell>
  );
}

// ---------- Lienzo (página) ----------

function DocCanvas({ editor, layout, paged, state, canEdit, children }: { editor: Editor; layout: PageLayout; paged: boolean; state: CollabState; canEdit: boolean; children?: ReactNode }) {
  const shell = useOfficeShell();
  const pages = useEditorState({ editor, selector: (c) => (paginationKey.getState(c.editor.state)?.breaks.length ?? 0) + 1 });
  const notes = useEditorState({ editor, selector: (c) => footnotes(c.editor.state.doc).map((n) => n.text).join("\u0000") });
  const m = marginsPx(layout);
  const size = pageSizePx(layout.size);

  // Clic en un texto comentado: abre su hilo.
  useEffect(() => {
    const onClick = (e: MouseEvent) => {
      const el = (e.target as HTMLElement).closest?.("[data-hl]");
      const id = el?.getAttribute("data-hl");
      if (id) {
        shell.setActiveComment(id);
        shell.openPanel("comments");
      }
    };
    editor.view.dom.addEventListener("click", onClick);
    return () => editor.view.dom.removeEventListener("click", onClick);
  }, [editor, shell]);

  const style = paged
    ? { width: size.w, minHeight: pages * size.h + (pages - 1) * GAP, padding: `${m.top}px ${m.right}px ${m.bottom}px ${m.left}px` }
    : undefined;
  const footLabel = layout.footer ? headerText(layout.footer, pages, pages) : layout.pageNumbers ? String(pages) : "";
  const noteList = notes ? notes.split("\u0000") : [];

  return (
    <div className={`doc-canvas${paged ? " paged" : " pageless"}`}>
      {children}
      {!state.synced && <div className="doc-loading muted small">{state.status === "offline" ? "Sin conexión: se mostrará en cuanto vuelva la red" : "Cargando…"}</div>}
      <div className="doc-page" style={style}>
        {paged && layout.header && (
          <div className="doc-page-head first" style={{ height: m.top, padding: `0 ${m.right}px 0 ${m.left}px` }}>
            {headerText(layout.header, 1, pages)}
          </div>
        )}
        <EditorContent editor={editor} />
        {noteList.length > 0 && (
          <ol className="doc-footnotes" aria-label="Notas al pie">
            {noteList.map((t, i) => (
              <li key={i}>{t}</li>
            ))}
          </ol>
        )}
        {paged && footLabel && (
          <div className="doc-page-foot last" style={{ height: m.bottom, padding: `0 ${m.right}px 0 ${m.left}px` }}>
            {footLabel}
          </div>
        )}
        {canEdit && <SlashMenu editor={editor} />}
      </div>
    </div>
  );
}

// ---------- Esquema ----------

function Outline({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  const heads = useEditorState({ editor, selector: (c) => headings(c.editor.state.doc), equalityFn: (a: Heading[], b: Heading[] | null) => !!b && a.length === b.length && a.every((h, i) => h.pos === b[i].pos && h.text === b[i].text && h.level === b[i].level) });
  const min = Math.min(...heads.map((h) => h.level), 6);
  return (
    <aside className="doc-outline" aria-label="Esquema del documento">
      <div className="doc-outline-head">
        <strong>Esquema</strong>
        <button type="button" className="icon-btn" aria-label="Cerrar esquema" onClick={onClose}>
          <X size={18} />
        </button>
      </div>
      {heads.length === 0 ? (
        <p className="muted small">Los títulos que añadas al documento aparecerán aquí.</p>
      ) : (
        <nav>
          {heads.map((h) => (
            <button key={h.pos} type="button" className={`doc-outline-item l${h.level - min}`} onClick={() => scrollToPos(editor, h.pos)}>
              {h.text || "(sin texto)"}
            </button>
          ))}
        </nav>
      )}
    </aside>
  );
}

// ---------- Barra de herramientas ----------

function useActive(editor: Editor) {
  return useEditorState({
    editor,
    selector: ({ editor: e }) => {
      const ts = e.getAttributes("textStyle");
      const block = e.isActive("heading", { level: 1 }) ? "h1" : e.isActive("heading", { level: 2 }) ? "h2" : e.isActive("heading", { level: 3 }) ? "h3" : e.isActive("heading", { level: 4 }) ? "h4" : e.isActive("codeBlock") ? "code" : e.isActive("blockquote") ? "quote" : "p";
      const para = e.state.selection.$from.parent;
      return {
        bold: e.isActive("bold"),
        italic: e.isActive("italic"),
        underline: e.isActive("underline"),
        strike: e.isActive("strike"),
        code: e.isActive("code"),
        link: e.isActive("link"),
        bullet: e.isActive("bulletList"),
        ordered: e.isActive("orderedList"),
        task: e.isActive("taskList"),
        align: (["center", "right", "justify"].find((a) => e.isActive({ textAlign: a })) ?? "left") as string,
        block,
        font: ((ts.fontFamily as string) ?? "").split(",")[0].replace(/["']/g, ""),
        size: ts.fontSize ? Math.round(parseFloat(ts.fontSize as string) * ((ts.fontSize as string).endsWith("px") ? 0.75 : 1)) : 11,
        color: (ts.color as string) ?? "",
        lineHeight: (para.attrs.lineHeight as string | null) ?? "",
        canUndo: e.can().undo(),
        canRedo: e.can().redo(),
        table: e.isActive("table"),
      };
    },
  });
}

function TB({ label, icon, onClick, active, disabled }: { label: string; icon: ReactNode; onClick: () => void; active?: boolean; disabled?: boolean }) {
  return (
    <button type="button" className={`ofc-tb${active ? " on" : ""}`} aria-label={label} title={label} aria-pressed={active} disabled={disabled} onMouseDown={(e) => e.preventDefault()} onClick={onClick}>
      {icon}
    </button>
  );
}

function Swatches({ colors, onPick, onClear, clearLabel }: { colors: string[]; onPick: (c: string) => void; onClear: () => void; clearLabel: string }) {
  return (
    <div className="doc-swatches">
      <button type="button" className="doc-swatch-clear" onMouseDown={(e) => e.preventDefault()} onClick={onClear}>
        {clearLabel}
      </button>
      <div className="doc-swatch-grid">
        {colors.map((c) => (
          <button key={c} type="button" className="doc-swatch" style={{ background: c }} aria-label={c} title={c} onMouseDown={(e) => e.preventDefault()} onClick={() => onPick(c)} />
        ))}
        <label className="doc-swatch doc-swatch-custom" title="Otro color">
          +
          <input type="color" onChange={(e) => onPick(e.target.value)} />
        </label>
      </div>
    </div>
  );
}

function Pop({ label, trigger, children }: { label: string; trigger: ReactNode; children: (close: () => void) => ReactNode }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false);
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);
  return (
    <div className="doc-pop" ref={ref}>
      <button type="button" className={`ofc-tb${open ? " on" : ""}`} aria-label={label} title={label} aria-haspopup="true" aria-expanded={open} onMouseDown={(e) => e.preventDefault()} onClick={() => setOpen(!open)}>
        {trigger}
      </button>
      {open && <div className="doc-pop-panel popover">{children(() => setOpen(false))}</div>}
    </div>
  );
}

function Toolbar({ editor, canEdit, mode, setMode, canSuggest, onLink, onImage, onPrint, onFind }: { editor: Editor; canEdit: boolean; mode: Mode; setMode: (m: Mode) => void; canSuggest: boolean; onLink: () => void; onImage: () => void; onPrint: () => void; onFind: () => void }) {
  const a = useActive(editor);
  const shell = useOfficeShell();
  const c = () => editor.chain().focus();
  const off = !canEdit;
  const setSize = (n: number) => c().setFontSize(`${Math.max(1, Math.min(400, n))}pt`).run();
  return (
    <>
      <TB label="Deshacer (Ctrl+Z)" icon={<Undo2 size={18} />} disabled={off || !a.canUndo} onClick={() => c().undo().run()} />
      <TB label="Rehacer (Ctrl+Y)" icon={<Redo2 size={18} />} disabled={off || !a.canRedo} onClick={() => c().redo().run()} />
      <TB label="Imprimir (Ctrl+P)" icon={<Printer size={18} />} onClick={onPrint} />
      <TB label="Buscar (Ctrl+F)" icon={<Search size={18} />} onClick={onFind} />
      <span className="ofc-tb-sep" />
      <select
        className="doc-tb-select"
        aria-label="Estilo de párrafo"
        value={a.block}
        disabled={off}
        onChange={(e) => {
          const v = e.target.value;
          if (v === "p") c().setParagraph().run();
          else if (v === "code") c().setCodeBlock().run();
          else if (v === "quote") c().setParagraph().setBlockquote().run();
          else c().setHeading({ level: Number(v.slice(1)) as 1 | 2 | 3 | 4 }).run();
        }}
      >
        <option value="p">Texto normal</option>
        <option value="h1">Título 1</option>
        <option value="h2">Título 2</option>
        <option value="h3">Título 3</option>
        <option value="h4">Título 4</option>
        <option value="quote">Cita</option>
        <option value="code">Código</option>
      </select>
      <select className="doc-tb-select font" aria-label="Fuente" value={FONTS.includes(a.font) ? a.font : ""} disabled={off} onChange={(e) => (e.target.value ? c().setFontFamily(e.target.value).run() : c().unsetFontFamily().run())}>
        <option value="">Predeterminada</option>
        {FONTS.map((f) => (
          <option key={f} value={f} style={{ fontFamily: f }}>
            {f}
          </option>
        ))}
      </select>
      <span className="ofc-tb-sep" />
      <TB label="Reducir tamaño" icon={<Minus size={16} />} disabled={off} onClick={() => setSize([...SIZES].reverse().find((s) => s < a.size) ?? a.size - 1)} />
      <input
        className="doc-tb-size"
        aria-label="Tamaño de fuente"
        key={a.size}
        defaultValue={a.size}
        disabled={off}
        list="doc-sizes"
        inputMode="numeric"
        onKeyDown={(e) => {
          if (e.key === "Enter") setSize(Number((e.target as HTMLInputElement).value) || 11);
        }}
        onBlur={(e) => Number(e.target.value) !== a.size && Number(e.target.value) > 0 && setSize(Number(e.target.value))}
      />
      <datalist id="doc-sizes">
        {SIZES.map((s) => (
          <option key={s} value={s} />
        ))}
      </datalist>
      <TB label="Aumentar tamaño" icon={<Plus size={16} />} disabled={off} onClick={() => setSize(SIZES.find((s) => s > a.size) ?? a.size + 1)} />
      <span className="ofc-tb-sep" />
      <TB label="Negrita (Ctrl+B)" icon={<Bold size={18} />} active={a.bold} disabled={off} onClick={() => c().toggleBold().run()} />
      <TB label="Cursiva (Ctrl+I)" icon={<Italic size={18} />} active={a.italic} disabled={off} onClick={() => c().toggleItalic().run()} />
      <TB label="Subrayado (Ctrl+U)" icon={<UnderlineIcon size={18} />} active={a.underline} disabled={off} onClick={() => c().toggleUnderline().run()} />
      <TB label="Tachado" icon={<Strikethrough size={18} />} active={a.strike} disabled={off} onClick={() => c().toggleStrike().run()} />
      {!off && (
        <>
          <Pop label="Color del texto" trigger={<span className="doc-tb-color" style={{ borderColor: a.color || "currentColor" }}>A</span>}>
            {(close) => <Swatches colors={TEXT_COLORS} clearLabel="Automático" onClear={() => { c().unsetColor().run(); close(); }} onPick={(col) => { c().setColor(col).run(); close(); }} />}
          </Pop>
          <Pop label="Color de resaltado" trigger={<Highlighter size={18} />}>
            {(close) => <Swatches colors={HIGHLIGHTS} clearLabel="Ninguno" onClear={() => { c().unsetHighlight().run(); close(); }} onPick={(col) => { c().setHighlight({ color: col }).run(); close(); }} />}
          </Pop>
        </>
      )}
      <span className="ofc-tb-sep" />
      <TB label="Enlace (Ctrl+K)" icon={<Link2 size={18} />} active={a.link} disabled={off} onClick={onLink} />
      <TB label="Comentario (Ctrl+Alt+M)" icon={<MessageSquarePlus size={18} />} disabled={!shell.canComment} onClick={shell.startComment} />
      <TB label="Imagen" icon={<ImageIcon size={18} />} disabled={off} onClick={onImage} />
      <span className="ofc-tb-sep" />
      <TB label="Alinear a la izquierda" icon={<AlignLeft size={18} />} active={a.align === "left"} disabled={off} onClick={() => c().setTextAlign("left").run()} />
      <TB label="Centrar" icon={<AlignCenter size={18} />} active={a.align === "center"} disabled={off} onClick={() => c().setTextAlign("center").run()} />
      <TB label="Alinear a la derecha" icon={<AlignRight size={18} />} active={a.align === "right"} disabled={off} onClick={() => c().setTextAlign("right").run()} />
      <TB label="Justificar" icon={<AlignJustify size={18} />} active={a.align === "justify"} disabled={off} onClick={() => c().setTextAlign("justify").run()} />
      {!off && (
        <Pop label="Interlineado" trigger={<span className="doc-tb-text">{a.lineHeight || "1,15"} <ChevronDown size={12} /></span>}>
          {(close) => (
            <div className="doc-pop-list">
              {SPACINGS.map((s) => (
                <button key={s} type="button" className={a.lineHeight === s ? "on" : ""} onMouseDown={(e) => e.preventDefault()} onClick={() => { c().setLineSpacing(s === "1.15" ? null : s).run(); close(); }}>
                  {s.replace(".", ",")}
                </button>
              ))}
            </div>
          )}
        </Pop>
      )}
      <span className="ofc-tb-sep" />
      <TB label="Lista de tareas" icon={<CheckSquare size={18} />} active={a.task} disabled={off} onClick={() => c().toggleTaskList().run()} />
      <TB label="Lista con viñetas" icon={<List size={18} />} active={a.bullet} disabled={off} onClick={() => c().toggleBulletList().run()} />
      <TB label="Lista numerada" icon={<ListOrdered size={18} />} active={a.ordered} disabled={off} onClick={() => c().toggleOrderedList().run()} />
      <TB label="Reducir sangría" icon={<Outdent size={18} />} disabled={off} onClick={() => (a.bullet || a.ordered ? c().liftListItem("listItem").run() : a.task ? c().liftListItem("taskItem").run() : c().outdent().run())} />
      <TB label="Aumentar sangría" icon={<IndentIcon size={18} />} disabled={off} onClick={() => (a.bullet || a.ordered ? c().sinkListItem("listItem").run() : a.task ? c().sinkListItem("taskItem").run() : c().indent().run())} />
      <TB label="Código" icon={<Code size={18} />} active={a.code} disabled={off} onClick={() => c().toggleCode().run()} />
      <TB label="Borrar formato" icon={<RemoveFormatting size={18} />} disabled={off} onClick={() => c().unsetAllMarks().setLineSpacing(null).run()} />
      <span className="ofc-tb-grow" />
      {canSuggest && (
        <select className="doc-tb-select mode" aria-label="Modo" value={mode} onChange={(e) => setMode(e.target.value as Mode)}>
          <option value="edit">Edición</option>
          <option value="suggest">Sugerencias</option>
          <option value="view">Lectura</option>
        </select>
      )}
    </>
  );
}

// ---------- Menús ----------

type MenuOpts = {
  editor: Editor | null;
  canEdit: boolean;
  ai: boolean;
  mode: Mode;
  setMode: (m: Mode) => void;
  outline: boolean;
  setOutline: (v: boolean) => void;
  spell: boolean;
  setSpell: (v: boolean) => void;
  paged: boolean;
  setPaged: (v: boolean) => void;
  setDialog: (d: DialogKind) => void;
  setFind: (f: "find" | "replace") => void;
  setAiTask: (t: AiTask) => void;
  onImageUpload: () => void;
  onImageDrive: () => void;
};

function useDocMenus(o: MenuOpts): MenuDef[] {
  const e = o.editor;
  // Se recalculan con cada transacción (estado activo de las opciones).
  useEditorState({ editor: e, selector: (c) => c.transactionNumber });
  if (!e) return [];
  const c = () => e.chain().focus();
  const off = !o.canEdit;
  const table = e.isActive("table");
  const suggest = isSuggesting(e);
  const tableSizes: MenuEntry[] = [
    [2, 2],
    [3, 3],
    [4, 3],
    [5, 4],
    [6, 6],
  ].map(([r, cols]) => ({ label: `${cols} × ${r}`, onClick: () => c().insertTable({ rows: r, cols, withHeaderRow: true }).run() }));
  const tableOps: MenuEntry[] = [
    { label: "Insertar fila encima", onClick: () => c().addRowBefore().run(), disabled: !table },
    { label: "Insertar fila debajo", onClick: () => c().addRowAfter().run(), disabled: !table },
    { label: "Insertar columna a la izquierda", onClick: () => c().addColumnBefore().run(), disabled: !table },
    { label: "Insertar columna a la derecha", onClick: () => c().addColumnAfter().run(), disabled: !table },
    "sep",
    { label: "Eliminar fila", onClick: () => c().deleteRow().run(), disabled: !table },
    { label: "Eliminar columna", onClick: () => c().deleteColumn().run(), disabled: !table },
    { label: "Eliminar tabla", onClick: () => c().deleteTable().run(), disabled: !table },
    "sep",
    { label: "Combinar celdas", onClick: () => c().mergeCells().run(), disabled: !table || !e.can().mergeCells() },
    { label: "Dividir celda", onClick: () => c().splitCell().run(), disabled: !table || !e.can().splitCell() },
    { label: "Fila de encabezado", onClick: () => c().toggleHeaderRow().run(), disabled: !table },
  ];
  return [
    {
      id: "edit",
      label: "Editar",
      items: [
        { label: "Deshacer", shortcut: "Ctrl+Z", disabled: off || !e.can().undo(), onClick: () => c().undo().run() },
        { label: "Rehacer", shortcut: "Ctrl+Y", disabled: off || !e.can().redo(), onClick: () => c().redo().run() },
        "sep",
        { label: "Cortar", shortcut: "Ctrl+X", disabled: off, onClick: () => { e.view.focus(); document.execCommand("cut"); } },
        { label: "Copiar", shortcut: "Ctrl+C", onClick: () => { e.view.focus(); document.execCommand("copy"); } },
        { label: "Pegar", shortcut: "Ctrl+V", disabled: off, onClick: () => alert("Para pegar, usa Ctrl+V (⌘+V en Mac).") },
        { label: "Seleccionar todo", shortcut: "Ctrl+A", onClick: () => c().selectAll().run() },
        "sep",
        { label: "Buscar", shortcut: "Ctrl+F", onClick: () => o.setFind("find") },
        { label: "Buscar y reemplazar", shortcut: "Ctrl+H", disabled: off, onClick: () => o.setFind("replace") },
      ],
    },
    {
      id: "view",
      label: "Ver",
      items: [
        { label: "Diseño de impresión", checked: o.paged, disabled: off, onClick: () => o.setPaged(!o.paged) },
        { label: "Mostrar esquema", checked: o.outline, onClick: () => o.setOutline(!o.outline) },
        "sep",
        { label: "Modo edición", checked: o.mode === "edit", onClick: () => o.setMode("edit"), hidden: off && o.mode !== "view" },
        { label: "Modo sugerencias", checked: o.mode === "suggest", onClick: () => o.setMode("suggest"), hidden: off && o.mode !== "view" },
        { label: "Modo lectura", checked: o.mode === "view", onClick: () => o.setMode("view") },
        "sep",
        { label: "Pantalla completa", onClick: () => void (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen?.()) },
      ],
    },
    {
      id: "insert",
      label: "Insertar",
      items: [
        { label: "Imagen", disabled: off, submenu: [{ label: "Subir desde el ordenador", onClick: o.onImageUpload }, { label: "Desde Drive", onClick: o.onImageDrive }] },
        { label: "Tabla", disabled: off, submenu: tableSizes },
        { label: "Enlace", shortcut: "Ctrl+K", disabled: off, onClick: () => o.setDialog("link") },
        { label: "Comentario", shortcut: "Ctrl+Alt+M", onClick: () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "m", code: "KeyM", ctrlKey: true, altKey: true })) },
        "sep",
        { label: "Línea horizontal", disabled: off, onClick: () => c().setHorizontalRule().run() },
        { label: "Salto de página", shortcut: "Ctrl+Intro", disabled: off, onClick: () => c().setPageBreak().run() },
        { label: "Índice", disabled: off, onClick: () => c().insertToc().run() },
        { label: "Nota al pie", disabled: off, onClick: () => o.setDialog("footnote") },
        { label: "Bloque de código", disabled: off, onClick: () => c().setCodeBlock().run() },
        { label: "Lista de tareas", disabled: off, onClick: () => c().toggleTaskList().run() },
        "sep",
        { label: "Caracteres especiales…", disabled: off, onClick: () => o.setDialog("chars") },
        { label: "Fecha de hoy", disabled: off, onClick: () => c().insertContent(new Date().toLocaleDateString("es-ES", { day: "numeric", month: "long", year: "numeric" })).run() },
      ],
    },
    {
      id: "format",
      label: "Formato",
      items: [
        {
          label: "Texto",
          disabled: off,
          submenu: [
            { label: "Negrita", shortcut: "Ctrl+B", checked: e.isActive("bold"), onClick: () => c().toggleBold().run() },
            { label: "Cursiva", shortcut: "Ctrl+I", checked: e.isActive("italic"), onClick: () => c().toggleItalic().run() },
            { label: "Subrayado", shortcut: "Ctrl+U", checked: e.isActive("underline"), onClick: () => c().toggleUnderline().run() },
            { label: "Tachado", shortcut: "Ctrl+Mayús+S", checked: e.isActive("strike"), onClick: () => c().toggleStrike().run() },
            { label: "Código", shortcut: "Ctrl+E", checked: e.isActive("code"), onClick: () => c().toggleCode().run() },
          ],
        },
        {
          label: "Estilos de párrafo",
          disabled: off,
          submenu: [
            { label: "Texto normal", shortcut: "Ctrl+Alt+0", onClick: () => c().setParagraph().run() },
            ...[1, 2, 3, 4, 5, 6].map((l) => ({ label: `Título ${l}`, shortcut: `Ctrl+Alt+${l}`, checked: e.isActive("heading", { level: l }), onClick: () => c().setHeading({ level: l as 1 }).run() })),
            { label: "Cita", checked: e.isActive("blockquote"), onClick: () => c().toggleBlockquote().run() },
          ],
        },
        {
          label: "Alinear",
          disabled: off,
          submenu: (
            [
              ["left", "Izquierda", "Ctrl+Mayús+L"],
              ["center", "Centro", "Ctrl+Mayús+E"],
              ["right", "Derecha", "Ctrl+Mayús+R"],
              ["justify", "Justificado", "Ctrl+Mayús+J"],
            ] as const
          ).map(([v, l, k]) => ({ label: l, shortcut: k, checked: e.isActive({ textAlign: v }), onClick: () => c().setTextAlign(v).run() })),
        },
        { label: "Interlineado", disabled: off, submenu: SPACINGS.map((s) => ({ label: s.replace(".", ","), onClick: () => c().setLineSpacing(s === "1.15" ? null : s).run() })) },
        {
          label: "Listas",
          disabled: off,
          submenu: [
            { label: "Con viñetas", shortcut: "Ctrl+Mayús+8", checked: e.isActive("bulletList"), onClick: () => c().toggleBulletList().run() },
            { label: "Numerada", shortcut: "Ctrl+Mayús+7", checked: e.isActive("orderedList"), onClick: () => c().toggleOrderedList().run() },
            { label: "De tareas", shortcut: "Ctrl+Mayús+9", checked: e.isActive("taskList"), onClick: () => c().toggleTaskList().run() },
          ],
        },
        { label: "Sangría", disabled: off, submenu: [{ label: "Aumentar", shortcut: "Tab", onClick: () => c().indent().run() }, { label: "Reducir", shortcut: "Mayús+Tab", onClick: () => c().outdent().run() }] },
        { label: "Tabla", disabled: off || !table, submenu: tableOps },
        "sep",
        { label: "Borrar formato", shortcut: "Ctrl+\\", disabled: off, onClick: () => c().unsetAllMarks().setLineSpacing(null).run() },
        { label: "Configurar página…", onClick: () => o.setDialog("setup") },
      ],
    },
    {
      id: "tools",
      label: "Herramientas",
      items: [
        { label: "Contar palabras", shortcut: "Ctrl+Mayús+C", onClick: () => o.setDialog("count") },
        { label: "Revisión ortográfica", checked: o.spell, onClick: () => o.setSpell(!o.spell) },
        "sep",
        {
          label: "Sugerencias",
          hidden: off,
          submenu: [
            { label: suggest ? "Dejar de sugerir" : "Sugerir cambios", onClick: () => o.setMode(suggest ? "edit" : "suggest") },
            "sep",
            { label: "Aceptar la sugerencia seleccionada", onClick: () => c().acceptSuggestion().run() },
            { label: "Rechazar la sugerencia seleccionada", onClick: () => c().rejectSuggestion().run() },
            { label: "Aceptar todas", onClick: () => c().acceptSuggestion(true).run() },
            { label: "Rechazar todas", onClick: () => c().rejectSuggestion(true).run() },
          ],
        },
        {
          label: "IA para escribir",
          icon: <AiIcon size={16} />,
          hidden: !o.ai,
          submenu: [
            { label: "Ayúdame a escribir", disabled: off, onClick: () => o.setAiTask("write") },
            { label: "Reescribir la selección", disabled: off, onClick: () => o.setAiTask("rewrite") },
            { label: "Resumir el documento", onClick: () => o.setAiTask("summary") },
          ],
        },
        "sep",
        { label: "Combinaciones de teclas", shortcut: "Ctrl+/", onClick: () => o.setDialog("keys") },
      ],
    },
  ];
}

