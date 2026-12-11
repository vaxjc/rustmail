// IA en Documentos: «Ayúdame a escribir», reescribir la selección y resumir el documento. Reutiliza
// /api/ai/write/rewrite (SSE); el resultado se revisa antes de insertarlo: nunca cambia nada solo.
import { useEffect, useRef, useState } from "react";
import type { Editor } from "@tiptap/core";
import { Dialog, Spinner } from "../lib/ui";
import { AiIcon } from "../lib/AiIcon";
import { errText } from "../drive/driveApi";
import { aiWrite, type RewriteMode } from "../mail/ai/write/aiWriteApi";

export type AiTask = "write" | "rewrite" | "summary";

const REWRITES: { mode: RewriteMode; label: string }[] = [
  { mode: "proofread", label: "Corregir" },
  { mode: "formal", label: "Más formal" },
  { mode: "friendly", label: "Más cercano" },
  { mode: "shorter", label: "Más corto" },
  { mode: "longer", label: "Más largo" },
  { mode: "bullets", label: "En viñetas" },
];

const MAX = 19000;

function toHTML(text: string): string {
  const esc = (s: string) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]!);
  const blocks = text.trim().split(/\n{2,}/);
  return blocks
    .map((b) => {
      const lines = b.split("\n");
      if (lines.every((l) => /^\s*[-•*]\s+/.test(l))) return `<ul>${lines.map((l) => `<li><p>${esc(l.replace(/^\s*[-•*]\s+/, ""))}</p></li>`).join("")}</ul>`;
      if (lines.every((l) => /^\s*\d+[.)]\s+/.test(l))) return `<ol>${lines.map((l) => `<li><p>${esc(l.replace(/^\s*\d+[.)]\s+/, ""))}</p></li>`).join("")}</ol>`;
      return lines
        .map((l) => {
          const lead = esc(l.replace(/^- /, ""));
          return l.startsWith("- ") ? `<ul><li><p>${lead}</p></li></ul>` : `<p>${esc(l)}</p>`;
        })
        .join("");
    })
    .join("");
}

export function DocsAi({ editor, task: initial, title, onClose }: { editor: Editor; task: AiTask; title: string; onClose: () => void }) {
  const [task, setTask] = useState<AiTask>(initial);
  const [prompt, setPrompt] = useState("");
  const [out, setOut] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const abort = useRef<AbortController | null>(null);
  const sel = useRef({ from: editor.state.selection.from, to: editor.state.selection.to });
  const selected = editor.state.doc.textBetween(sel.current.from, sel.current.to, "\n\n").trim();

  useEffect(() => () => abort.current?.abort(), []);

  const run = async (body: { text: string; mode: RewriteMode; instruction?: string }) => {
    abort.current?.abort();
    const ctl = new AbortController();
    abort.current = ctl;
    setBusy(true);
    setError(null);
    setOut("");
    try {
      await aiWrite.rewrite({ ...body, text: body.text.slice(0, MAX) }, { delta: (t) => setOut((o) => o + t) }, ctl.signal);
    } catch (e) {
      if (!ctl.signal.aborted) setError(errText(e));
    } finally {
      if (abort.current === ctl) setBusy(false);
    }
  };

  const contextText = () => {
    const before = editor.state.doc.textBetween(Math.max(0, sel.current.from - 3000), sel.current.from, "\n\n").trim();
    return before || `Documento titulado «${title}» (todavía vacío).`;
  };

  const write = () => {
    if (!prompt.trim()) return;
    void run({
      text: contextText(),
      mode: "custom",
      instruction: `No reescribas el texto dado: úsalo solo como contexto. Escribe un texto nuevo para continuar el documento, en el mismo idioma, siguiendo esta petición: ${prompt.trim()}`,
    });
  };

  const summary = () => {
    const all = editor.state.doc.textBetween(0, editor.state.doc.content.size, "\n\n").trim();
    if (!all) {
      setError("El documento está vacío");
      return;
    }
    void run({ text: all, mode: "custom", instruction: "Resume el texto en un párrafo breve seguido de los puntos clave como lista de viñetas (cada una empieza por «- »)." });
  };

  const insert = (how: "replace" | "after" | "cursor" | "top") => {
    const html = toHTML(out);
    const chain = editor.chain().focus();
    if (how === "replace") chain.insertContentAt({ from: sel.current.from, to: sel.current.to }, html).run();
    else if (how === "after") chain.insertContentAt(editor.state.doc.resolve(sel.current.to).after(1), html).run();
    else if (how === "top") chain.insertContentAt(0, `<h2>Resumen</h2>${html}`).run();
    else chain.insertContentAt(sel.current.to, html).run();
    onClose();
  };

  return (
    <Dialog
      title="IA para escribir"
      onClose={onClose}
      width={560}
      footer={
        out && !busy ? (
          <>
            <button type="button" className="btn outline" onClick={() => void navigator.clipboard?.writeText(out)}>
              Copiar
            </button>
            {task === "rewrite" && (
              <button type="button" className="btn outline" onClick={() => insert("after")}>
                Insertar debajo
              </button>
            )}
            <button type="button" className="btn primary" onClick={() => insert(task === "rewrite" ? "replace" : task === "summary" ? "top" : "cursor")}>
              {task === "rewrite" ? "Reemplazar" : task === "summary" ? "Insertar al principio" : "Insertar"}
            </button>
          </>
        ) : undefined
      }
    >
      <div className="doc-ai">
        <div className="doc-ai-tabs" role="tablist">
          {(
            [
              ["write", "Ayúdame a escribir"],
              ["rewrite", "Reescribir selección"],
              ["summary", "Resumir"],
            ] as [AiTask, string][]
          ).map(([t, l]) => (
            <button key={t} type="button" role="tab" aria-selected={task === t} className={`doc-chip${task === t ? " active" : ""}`} onClick={() => { setTask(t); setOut(""); setError(null); }}>
              {l}
            </button>
          ))}
        </div>
        {task === "write" && (
          <>
            <textarea className="doc-input" rows={3} value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Describe qué quieres escribir: «una introducción sobre…», «tres ideas para…»" onKeyDown={(e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) write(); }} />
            <button type="button" className="btn primary" disabled={busy || !prompt.trim()} onClick={write}>
              <AiIcon size={16} /> Generar
            </button>
          </>
        )}
        {task === "rewrite" &&
          (selected ? (
            <>
              <blockquote className="doc-ai-quote">{selected.length > 400 ? selected.slice(0, 400) + "…" : selected}</blockquote>
              <div className="doc-ai-modes">
                {REWRITES.map((r) => (
                  <button key={r.mode} type="button" className="doc-chip" disabled={busy} onClick={() => void run({ text: selected, mode: r.mode })}>
                    {r.label}
                  </button>
                ))}
              </div>
              <div className="doc-ai-custom">
                <input className="doc-input" value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Otro cambio: «tradúcelo al inglés», «hazlo más claro»…" onKeyDown={(e) => { if (e.key === "Enter" && prompt.trim()) void run({ text: selected, mode: "custom", instruction: prompt.trim() }); }} />
                <button type="button" className="btn outline" disabled={busy || !prompt.trim()} onClick={() => void run({ text: selected, mode: "custom", instruction: prompt.trim() })}>
                  Aplicar
                </button>
              </div>
            </>
          ) : (
            <p className="muted">Selecciona en el documento el texto que quieres reescribir.</p>
          ))}
        {task === "summary" && (
          <button type="button" className="btn primary" disabled={busy} onClick={summary}>
            <AiIcon size={16} /> Resumir el documento
          </button>
        )}
        {(busy || out) && (
          <div className="doc-ai-out" aria-live="polite">
            {out || <Spinner />}
          </div>
        )}
        {error && <p className="form-error">{error}</p>}
        <p className="muted small">La IA puede equivocarse: revisa el texto antes de usarlo.</p>
      </div>
    </Dialog>
  );
}
