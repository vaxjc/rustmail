// Diálogos y paneles de Documentos: enlace, configurar página, contar palabras, caracteres especiales,
// nota al pie, combinaciones de teclas y buscar y reemplazar.
import { useEffect, useMemo, useRef, useState } from "react";
import type { Editor } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { ChevronDown, ChevronUp, X } from "lucide-react";
import { Dialog } from "../lib/ui";
import { setHighlights } from "./extensions";
import { pageCount, type PageLayout } from "./pagination";

// ---------- Enlace ----------

export function LinkDialog({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  const { from, to, empty } = editor.state.selection;
  const [url, setUrl] = useState<string>((editor.getAttributes("link").href as string) ?? "");
  const [text, setText] = useState(empty ? "" : editor.state.doc.textBetween(from, to, " "));
  const save = () => {
    let href = url.trim();
    if (!href) {
      editor.chain().focus().extendMarkRange("link").unsetLink().run();
      onClose();
      return;
    }
    if (!/^(https?:|mailto:|tel:|#|\/)/i.test(href)) href = /@/.test(href) && !/\//.test(href) ? `mailto:${href}` : `https://${href}`;
    if (empty && !editor.isActive("link")) {
      const label = text.trim() || href;
      editor.chain().focus().insertContent({ type: "text", text: label, marks: [{ type: "link", attrs: { href } }] }).run();
    } else editor.chain().focus().extendMarkRange("link").setLink({ href }).run();
    onClose();
  };
  return (
    <Dialog
      title="Enlace"
      onClose={onClose}
      footer={
        <>
          {editor.isActive("link") && (
            <button type="button" className="btn outline" onClick={() => { editor.chain().focus().extendMarkRange("link").unsetLink().run(); onClose(); }}>
              Quitar enlace
            </button>
          )}
          <button type="button" className="btn primary" onClick={save}>
            Aplicar
          </button>
        </>
      }
    >
      {empty && !editor.isActive("link") && (
        <label className="field">
          <span>Texto</span>
          <input value={text} onChange={(e) => setText(e.target.value)} />
        </label>
      )}
      <label className="field">
        <span>Dirección (URL o correo)</span>
        <input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://…" onKeyDown={(e) => e.key === "Enter" && save()} />
      </label>
    </Dialog>
  );
}

// ---------- Configurar página ----------

export function PageSetupDialog({ layout, canEdit, onSave, onClose }: { layout: PageLayout; canEdit: boolean; onSave: (l: PageLayout) => void; onClose: () => void }) {
  const [l, setL] = useState<PageLayout>(layout);
  const margin = (k: keyof PageLayout["margins"], label: string) => (
    <label className="field">
      <span>{label} (mm)</span>
      <input type="number" min={5} max={80} value={l.margins[k]} disabled={!canEdit} onChange={(e) => setL({ ...l, margins: { ...l.margins, [k]: Math.max(5, Math.min(80, Number(e.target.value) || 0)) } })} />
    </label>
  );
  return (
    <Dialog
      title="Configurar página"
      onClose={onClose}
      width={520}
      footer={
        canEdit ? (
          <button type="button" className="btn primary" onClick={() => { onSave(l); onClose(); }}>
            Aceptar
          </button>
        ) : undefined
      }
    >
      <div className="doc-setup">
        <fieldset className="doc-setup-row" disabled={!canEdit}>
          <legend>Formato</legend>
          <label className="doc-radio">
            <input type="radio" checked={!l.pageless} onChange={() => setL({ ...l, pageless: false })} /> Páginas
          </label>
          <label className="doc-radio">
            <input type="radio" checked={l.pageless} onChange={() => setL({ ...l, pageless: true })} /> Sin páginas
          </label>
        </fieldset>
        <label className="field">
          <span>Tamaño del papel</span>
          <select value={l.size} disabled={!canEdit} onChange={(e) => setL({ ...l, size: e.target.value as PageLayout["size"] })}>
            <option value="a4">A4 (21 × 29,7 cm)</option>
            <option value="letter">Carta (21,6 × 27,9 cm)</option>
          </select>
        </label>
        <div className="doc-setup-grid">
          {margin("top", "Superior")}
          {margin("bottom", "Inferior")}
          {margin("left", "Izquierdo")}
          {margin("right", "Derecho")}
        </div>
        <label className="field">
          <span>Encabezado</span>
          <input value={l.header} disabled={!canEdit} onChange={(e) => setL({ ...l, header: e.target.value })} placeholder="Texto en la parte superior de cada página" />
        </label>
        <label className="field">
          <span>Pie de página</span>
          <input value={l.footer} disabled={!canEdit} onChange={(e) => setL({ ...l, footer: e.target.value })} placeholder="Ej.: Página {n} de {total}" />
        </label>
        <label className="doc-radio">
          <input type="checkbox" checked={l.pageNumbers} disabled={!canEdit} onChange={(e) => setL({ ...l, pageNumbers: e.target.checked })} /> Números de página (si el pie está vacío)
        </label>
        <p className="muted small">En el encabezado y el pie, {"{n}"} es el número de página y {"{total}"} el total.</p>
      </div>
    </Dialog>
  );
}

// ---------- Contar palabras ----------

function countWords(t: string) {
  return (t.match(/[\p{L}\p{N}][\p{L}\p{N}'’-]*/gu) ?? []).length;
}

export function WordCountDialog({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  const doc = editor.state.doc;
  const all = doc.textBetween(0, doc.content.size, "\n", " ");
  const { from, to, empty } = editor.state.selection;
  const sel = empty ? "" : doc.textBetween(from, to, "\n", " ");
  const rows: [string, number, number | null][] = [
    ["Páginas", pageCount(editor), null],
    ["Palabras", countWords(all), sel ? countWords(sel) : null],
    ["Caracteres", all.replace(/\n/g, "").length, sel ? sel.replace(/\n/g, "").length : null],
    ["Caracteres sin espacios", all.replace(/\s/g, "").length, sel ? sel.replace(/\s/g, "").length : null],
  ];
  return (
    <Dialog title="Contar palabras" onClose={onClose}>
      <table className="doc-count">
        <thead>
          <tr>
            <th />
            <th>Documento</th>
            {sel && <th>Selección</th>}
          </tr>
        </thead>
        <tbody>
          {rows.map(([k, v, s]) => (
            <tr key={k}>
              <th scope="row">{k}</th>
              <td>{v.toLocaleString("es-ES")}</td>
              {sel && <td>{s === null ? "—" : s.toLocaleString("es-ES")}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </Dialog>
  );
}

// ---------- Caracteres especiales ----------

const SPECIAL: [string, string][] = [
  ["Puntuación", "«»“”‘’—–…•·¿¡§¶†‡‰№"],
  ["Símbolos", "©®™°±×÷≠≤≥≈∞√∑∏∫πµΩ∆∂"],
  ["Monedas", "€£$¥¢₿₹₩"],
  ["Flechas", "←→↑↓↔↕⇐⇒⇔↩↪"],
  ["Fracciones e índices", "½⅓⅔¼¾⅛¹²³⁴⁰₀₁₂₃"],
  ["Letras", "áéíóúüñÁÉÍÓÚÜÑçÇàèìòùâêîôûãõäëïöøåæœß"],
  ["Griego", "αβγδεζηθικλμνξοπρστυφχψω"],
  ["Otros", "✓✗★☆♥♦♣♠☐☑☎✉☀☁☂♪"],
];

export function SpecialCharsDialog({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  return (
    <Dialog title="Caracteres especiales" onClose={onClose} width={520}>
      <div className="doc-chars">
        {SPECIAL.map(([group, chars]) => (
          <section key={group}>
            <h3>{group}</h3>
            <div className="doc-chars-grid">
              {[...chars].map((c) => (
                <button key={c} type="button" title={`Insertar ${c}`} onClick={() => editor.chain().focus().insertContent(c).run()}>
                  {c}
                </button>
              ))}
            </div>
          </section>
        ))}
      </div>
    </Dialog>
  );
}

// ---------- Nota al pie ----------

export function FootnoteDialog({ initial, onSave, onDelete, onClose }: { initial: string; onSave: (t: string) => void; onDelete?: () => void; onClose: () => void }) {
  const [t, setT] = useState(initial);
  return (
    <Dialog
      title="Nota al pie"
      onClose={onClose}
      footer={
        <>
          {onDelete && (
            <button type="button" className="btn outline" onClick={() => { onDelete(); onClose(); }}>
              Eliminar nota
            </button>
          )}
          <button type="button" className="btn primary" disabled={!t.trim()} onClick={() => { onSave(t.trim()); onClose(); }}>
            Guardar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Texto de la nota</span>
        <textarea rows={3} value={t} onChange={(e) => setT(e.target.value)} />
      </label>
    </Dialog>
  );
}

// ---------- Combinaciones de teclas ----------

const SHORTCUTS: [string, string][] = [
  ["Negrita / cursiva / subrayado", "Ctrl+B / Ctrl+I / Ctrl+U"],
  ["Tachado", "Ctrl+Mayús+S"],
  ["Título 1 – 6", "Ctrl+Alt+1 … 6"],
  ["Texto normal", "Ctrl+Alt+0"],
  ["Lista con viñetas / numerada / de tareas", "Ctrl+Mayús+8 / 7 / 9"],
  ["Aumentar / reducir sangría", "Tab / Mayús+Tab"],
  ["Alinear izquierda / centro / derecha / justificar", "Ctrl+Mayús+L / E / R / J"],
  ["Enlace", "Ctrl+K"],
  ["Comentario", "Ctrl+Alt+M"],
  ["Salto de página", "Ctrl+Intro"],
  ["Buscar / buscar y reemplazar", "Ctrl+F / Ctrl+H"],
  ["Deshacer / rehacer", "Ctrl+Z / Ctrl+Y"],
  ["Imprimir", "Ctrl+P"],
  ["Guardar ya en Drive", "Ctrl+S"],
  ["Insertar (menú rápido)", "/ al principio de una línea"],
  ["Markdown", "# título, - lista, 1. lista, [ ] tarea, > cita, ``` código, --- línea, **negrita**, *cursiva*"],
];

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Dialog title="Combinaciones de teclas" onClose={onClose} width={600}>
      <table className="doc-count doc-keys">
        <tbody>
          {SHORTCUTS.map(([k, v]) => (
            <tr key={k}>
              <th scope="row">{k}</th>
              <td>
                <kbd>{v}</kbd>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="muted small">En Mac, usa ⌘ en lugar de Ctrl.</p>
    </Dialog>
  );
}

// ---------- Buscar y reemplazar ----------

type Match = { from: number; to: number };

export function findMatches(doc: PMNode, query: string, matchCase: boolean): Match[] {
  if (!query) return [];
  const q = matchCase ? query : query.toLocaleLowerCase();
  const out: Match[] = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    let text = "";
    const map: number[] = [];
    node.forEach((child, off) => {
      if (child.isText) {
        const t = child.text ?? "";
        for (let i = 0; i < t.length; i++) map.push(pos + 1 + off + i);
        text += t;
      } else {
        map.push(pos + 1 + off);
        text += "￼";
      }
    });
    const hay = matchCase ? text : text.toLocaleLowerCase();
    let i = hay.indexOf(q);
    while (i >= 0) {
      out.push({ from: map[i], to: map[i + q.length - 1] + 1 });
      i = hay.indexOf(q, i + Math.max(1, q.length));
    }
    return false;
  });
  return out;
}

export function FindReplace({ editor, replace: showReplace, canEdit, onClose }: { editor: Editor; replace: boolean; canEdit: boolean; onClose: () => void }) {
  const [q, setQ] = useState(() => {
    const { from, to, empty } = editor.state.selection;
    return empty ? "" : editor.state.doc.textBetween(from, to, " ").slice(0, 100);
  });
  const [r, setR] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  const [withReplace, setWithReplace] = useState(showReplace && canEdit);
  const [idx, setIdx] = useState(0);
  const [version, setVersion] = useState(0);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const bump = () => setVersion((v) => v + 1);
    editor.on("update", bump);
    return () => {
      editor.off("update", bump);
    };
  }, [editor]);
  useEffect(() => setWithReplace((w) => w || (showReplace && canEdit)), [showReplace, canEdit]);
  useEffect(() => input.current?.select(), []);

  // eslint-disable-next-line react-hooks/exhaustive-deps
  const matches = useMemo(() => findMatches(editor.state.doc, q, matchCase), [editor, q, matchCase, version]);
  const cur = matches.length ? Math.min(idx, matches.length - 1) : -1;

  useEffect(() => {
    setHighlights(editor, "search", matches.map((m, i) => ({ ...m, cls: i === cur ? "doc-find cur" : "doc-find" })));
  }, [editor, matches, cur]);
  useEffect(() => () => setHighlights(editor, "search", []), [editor]);

  const go = (d: number) => {
    if (!matches.length) return;
    const n = (cur + d + matches.length) % matches.length;
    setIdx(n);
    const m = matches[n];
    editor.commands.setTextSelection({ from: m.from, to: m.to });
    const dom = editor.view.domAtPos(m.from).node as HTMLElement;
    (dom.nodeType === 1 ? dom : dom.parentElement)?.scrollIntoView({ block: "center", behavior: "smooth" });
  };

  const replaceOne = () => {
    if (cur < 0) return;
    const m = matches[cur];
    editor.chain().focus().insertContentAt({ from: m.from, to: m.to }, r ? { type: "text", text: r } : "").run();
  };
  const replaceAll = () => {
    if (!matches.length) return;
    let tr = editor.state.tr;
    for (const m of [...matches].reverse()) tr = r ? tr.insertText(r, m.from, m.to) : tr.delete(m.from, m.to);
    editor.view.dispatch(tr);
  };

  return (
    <div className="doc-find-box" role="dialog" aria-label="Buscar y reemplazar">
      <div className="doc-find-row">
        <input
          ref={input}
          className="doc-input"
          value={q}
          aria-label="Buscar"
          placeholder="Buscar en el documento"
          onChange={(e) => { setQ(e.target.value); setIdx(0); }}
          onKeyDown={(e) => {
            if (e.key === "Enter") go(e.shiftKey ? -1 : 1);
            if (e.key === "Escape") onClose();
          }}
        />
        <span className="muted small doc-find-count">{q ? (matches.length ? `${cur + 1} de ${matches.length}` : "0 resultados") : ""}</span>
        <button type="button" className="icon-btn" aria-label="Anterior" onClick={() => go(-1)}>
          <ChevronUp size={18} />
        </button>
        <button type="button" className="icon-btn" aria-label="Siguiente" onClick={() => go(1)}>
          <ChevronDown size={18} />
        </button>
        <button type="button" className="icon-btn" aria-label="Cerrar" onClick={onClose}>
          <X size={18} />
        </button>
      </div>
      {withReplace ? (
        <div className="doc-find-row">
          <input className="doc-input" value={r} aria-label="Reemplazar por" placeholder="Reemplazar por" onChange={(e) => setR(e.target.value)} onKeyDown={(e) => e.key === "Escape" && onClose()} />
          <button type="button" className="btn outline small" disabled={cur < 0} onClick={replaceOne}>
            Reemplazar
          </button>
          <button type="button" className="btn outline small" disabled={!matches.length} onClick={replaceAll}>
            Todos
          </button>
        </div>
      ) : null}
      <div className="doc-find-row small">
        <label className="doc-radio">
          <input type="checkbox" checked={matchCase} onChange={(e) => setMatchCase(e.target.checked)} /> Mayúsculas y minúsculas
        </label>
        {canEdit && !withReplace && (
          <button type="button" className="link-btn" onClick={() => setWithReplace(true)}>
            Reemplazar…
          </button>
        )}
      </div>
    </div>
  );
}
