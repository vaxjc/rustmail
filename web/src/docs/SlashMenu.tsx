// Menú «/»: al escribir «/» al principio de una línea (o tras un espacio) aparece una lista de bloques
// para insertar; se filtra al seguir escribiendo y se elige con las flechas e Intro.
import { useEffect, useMemo, useState } from "react";
import type { Editor } from "@tiptap/core";

type Item = { id: string; label: string; hint: string; keys: string; run: (e: Editor) => void };

const ITEMS: Item[] = [
  { id: "p", label: "Texto", hint: "Párrafo normal", keys: "texto parrafo normal", run: (e) => e.chain().focus().setParagraph().run() },
  { id: "h1", label: "Título 1", hint: "Título grande", keys: "titulo 1 h1 encabezado", run: (e) => e.chain().focus().setHeading({ level: 1 }).run() },
  { id: "h2", label: "Título 2", hint: "Título mediano", keys: "titulo 2 h2 encabezado", run: (e) => e.chain().focus().setHeading({ level: 2 }).run() },
  { id: "h3", label: "Título 3", hint: "Título pequeño", keys: "titulo 3 h3 encabezado", run: (e) => e.chain().focus().setHeading({ level: 3 }).run() },
  { id: "ul", label: "Lista con viñetas", hint: "Lista simple", keys: "lista viñetas puntos bullet", run: (e) => e.chain().focus().toggleBulletList().run() },
  { id: "ol", label: "Lista numerada", hint: "1, 2, 3…", keys: "lista numerada numeros", run: (e) => e.chain().focus().toggleOrderedList().run() },
  { id: "task", label: "Lista de tareas", hint: "Casillas para marcar", keys: "tareas checklist casillas pendientes", run: (e) => e.chain().focus().toggleTaskList().run() },
  { id: "table", label: "Tabla", hint: "3 × 3", keys: "tabla table", run: (e) => e.chain().focus().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run() },
  { id: "quote", label: "Cita", hint: "Texto destacado", keys: "cita quote", run: (e) => e.chain().focus().setParagraph().setBlockquote().run() },
  { id: "code", label: "Bloque de código", hint: "Texto monoespaciado", keys: "codigo code", run: (e) => e.chain().focus().setCodeBlock().run() },
  { id: "hr", label: "Línea horizontal", hint: "Separador", keys: "linea separador hr", run: (e) => e.chain().focus().setHorizontalRule().run() },
  { id: "pb", label: "Salto de página", hint: "Empieza una página nueva", keys: "salto pagina", run: (e) => e.chain().focus().setPageBreak().run() },
  { id: "toc", label: "Índice", hint: "Con los títulos del documento", keys: "indice tabla de contenidos toc", run: (e) => e.chain().focus().insertToc().run() },
  {
    id: "date",
    label: "Fecha de hoy",
    hint: new Date().toLocaleDateString("es-ES"),
    keys: "fecha hoy",
    run: (e) => e.chain().focus().insertContent(new Date().toLocaleDateString("es-ES", { day: "numeric", month: "long", year: "numeric" })).run(),
  },
];

const norm = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

type State = { from: number; to: number; query: string; x: number; y: number } | null;

function detect(editor: Editor): State {
  const { selection } = editor.state;
  if (!selection.empty || !editor.isEditable) return null;
  const $p = selection.$from;
  if (!$p.parent.isTextblock || $p.parent.type.name === "codeBlock") return null;
  const before = $p.parent.textBetween(0, $p.parentOffset, undefined, "￼");
  const m = before.match(/(?:^|\s)\/([\p{L}\d ]{0,20})$/u);
  if (!m || m[1].endsWith("  ")) return null;
  const from = selection.from - m[1].length - 1;
  const coords = editor.view.coordsAtPos(from);
  const host = editor.view.dom.closest(".doc-page")?.getBoundingClientRect();
  return { from, to: selection.from, query: m[1], x: coords.left - (host?.left ?? 0), y: coords.bottom - (host?.top ?? 0) };
}

export function SlashMenu({ editor }: { editor: Editor }) {
  const [st, setSt] = useState<State>(null);
  const [idx, setIdx] = useState(0);
  const [closedAt, setClosedAt] = useState<number | null>(null);

  useEffect(() => {
    const upd = () => {
      const s = detect(editor);
      setSt(s && s.from !== closedAt ? s : null);
    };
    editor.on("transaction", upd);
    return () => {
      editor.off("transaction", upd);
    };
  }, [editor, closedAt]);

  const items = useMemo(() => {
    if (!st) return [];
    const q = norm(st.query.trim());
    return ITEMS.filter((i) => !q || norm(i.label).includes(q) || i.keys.includes(q));
  }, [st]);
  useEffect(() => setIdx(0), [st?.query]);

  const pick = (it: Item | undefined) => {
    if (!it || !st) return;
    editor.chain().focus().deleteRange({ from: st.from, to: st.to }).run();
    it.run(editor);
    setSt(null);
  };

  useEffect(() => {
    if (!st || !items.length) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "ArrowDown") setIdx((i) => (i + 1) % items.length);
      else if (e.key === "ArrowUp") setIdx((i) => (i - 1 + items.length) % items.length);
      else if (e.key === "Enter" || e.key === "Tab") pick(items[idx]);
      else if (e.key === "Escape") {
        setClosedAt(st.from);
        setSt(null);
      } else return;
      e.preventDefault();
      e.stopPropagation();
    };
    editor.view.dom.addEventListener("keydown", onKey, true);
    return () => editor.view.dom.removeEventListener("keydown", onKey, true);
  });

  if (!st || !items.length) return null;
  return (
    <div className="doc-slash popover" role="listbox" aria-label="Insertar" style={{ left: Math.max(0, st.x), top: st.y + 4 }}>
      {items.map((it, i) => (
        <button
          key={it.id}
          type="button"
          role="option"
          aria-selected={i === idx}
          className={i === idx ? "on" : ""}
          onMouseDown={(e) => e.preventDefault()}
          onMouseEnter={() => setIdx(i)}
          onClick={() => pick(it)}
        >
          <span>{it.label}</span>
          <span className="muted small">{it.hint}</span>
        </button>
      ))}
    </div>
  );
}
