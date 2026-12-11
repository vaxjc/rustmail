// IA en Hojas de cálculo (solo si está disponible): generar fórmula, analizar datos y rellenar una columna a
// partir de ejemplos. Nada se escribe en la hoja sin que la persona lo confirme.

import { useEffect, useState } from "react";
import { Dialog, Spinner } from "../../lib/ui";
import { AiIcon } from "../../lib/AiIcon";
import { colName, rangeName, toCanonical, toDisplay, LOCALE_EN } from "../engine";
import { parseInput } from "../model/input";
import { currentRegion } from "./commands";
import type { SheetController } from "./controller";

let cached: Promise<boolean> | null = null;
export function useAiAvailable(): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    if (!cached)
      cached = fetch("/api/ai/status", { credentials: "same-origin" })
        .then((r) => (r.ok ? r.json() : null))
        .then((s: { available?: boolean; features?: { writing?: boolean } } | null) => !!s?.available && !!s.features?.writing)
        .catch(() => false);
    let live = true;
    void cached.then((x) => live && setOn(x));
    return () => {
      live = false;
    };
  }, []);
  return on;
}

async function post<T>(path: string, body: unknown): Promise<T> {
  const res = await fetch(path, { method: "POST", credentials: "same-origin", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error((data as { error?: string }).error || `Error ${res.status}`);
  return data as T;
}

/** Muestra de la tabla alrededor de la selección (TSV con letras de columna). */
function tableSample(ctl: SheetController, maxRows = 60) {
  const v = ctl.view;
  const rect = ctl.range.r1 === ctl.range.r2 && ctl.range.c1 === ctl.range.c2 ? currentRegion(ctl) : ctl.range;
  const used = v.usedBounds();
  const r2 = Math.min(rect.r2, used.rows - 1, rect.r1 + maxRows - 1);
  const c2 = Math.min(rect.c2, used.cols - 1, rect.c1 + 25);
  const lines: string[] = [];
  const head = ["fila"];
  for (let c = rect.c1; c <= c2; c++) head.push(colName(c));
  lines.push(head.join("\t"));
  for (let r = rect.r1; r <= r2; r++) {
    const row = [String(r + 1)];
    for (let c = rect.c1; c <= c2; c++) row.push(v.display(r, c).text.replace(/[\t\n]/g, " ").slice(0, 200));
    lines.push(row.join("\t"));
  }
  return { rect: { ...rect, r2: Math.max(rect.r1, r2), c2: Math.max(rect.c1, c2) }, tsv: lines.join("\n") };
}

export function AiDialog({ ctl, mode: initialMode, onClose }: { ctl: SheetController; mode: "formula" | "analyze" | "fill"; onClose: () => void }) {
  const model = ctl.model;
  const [mode, setMode] = useState(initialMode);
  const [prompt, setPrompt] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [formula, setFormula] = useState<{ formula: string; explanation: string } | null>(null);
  const [analysis, setAnalysis] = useState<string | null>(null);
  const [fill, setFill] = useState<{ col: number; rows: { r: number; value: string }[] } | null>(null);
  const target = ctl.sel.active;

  const run = async () => {
    setBusy(true);
    setError("");
    try {
      const sample = tableSample(ctl);
      if (mode === "formula") {
        const res = await post<{ formula: string; explanation: string }>("/api/sheets/ai/formula", { request: prompt, table: sample.tsv, cell: rangeName({ r1: target.r, c1: target.c, r2: target.r, c2: target.c }), sheet: ctl.view.name });
        const canon = toCanonical(res.formula.startsWith("=") ? res.formula : "=" + res.formula, LOCALE_EN);
        setFormula({ formula: toDisplay(canon, model.formulaLocale), explanation: res.explanation });
      } else if (mode === "analyze") {
        const res = await post<{ summary: string }>("/api/sheets/ai/analyze", { request: prompt, table: sample.tsv, sheet: ctl.view.name });
        setAnalysis(res.summary);
      } else {
        // Columna activa: las filas con valor son ejemplos; las vacías se rellenan.
        const v = ctl.view;
        const col = target.c;
        const rect = sample.rect;
        const examples: { r: number; value: string }[] = [];
        const todo: number[] = [];
        for (let r = rect.r1; r <= rect.r2; r++) {
          const t = v.display(r, col).text;
          if (t) examples.push({ r: r + 1, value: t });
          else todo.push(r + 1);
        }
        if (!examples.length || !todo.length) throw new Error("Escribe algunos ejemplos en la columna activa y deja vacías las celdas que quieres rellenar");
        const res = await post<{ values: { row: number; value: string }[] }>("/api/sheets/ai/fill", { table: sample.tsv, column: colName(col), rows: todo.slice(0, 200), instructions: prompt });
        setFill({ col, rows: res.values.filter((x) => todo.includes(x.row)).map((x) => ({ r: x.row - 1, value: x.value })) });
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const insertFormula = () => {
    if (!formula) return;
    ctl.select(target);
    model.setInput(ctl.sheetId, target.r, target.c, formula.formula);
    onClose();
  };
  const applyFill = () => {
    if (!fill) return;
    model.setCells(
      ctl.sheetId,
      fill.rows.map((x) => ({ r: x.r, c: fill.col, raw: parseInput(x.value, model.formulaLocale).raw })),
    );
    onClose();
  };

  return (
    <Dialog
      title="IA de RustMail"
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            Cerrar
          </button>
          {formula && mode === "formula" && !ctl.readOnly && (
            <button type="button" className="btn primary" onClick={insertFormula}>
              Insertar en {rangeName({ r1: target.r, c1: target.c, r2: target.r, c2: target.c })}
            </button>
          )}
          {fill && mode === "fill" && fill.rows.length > 0 && !ctl.readOnly && (
            <button type="button" className="btn primary" onClick={applyFill}>
              Escribir {fill.rows.length} valores
            </button>
          )}
          {!(formula && mode === "formula") && !(fill && mode === "fill") && (
            <button type="button" className="btn primary" disabled={busy || (mode === "formula" && !prompt.trim())} onClick={() => void run()}>
              <AiIcon size={16} /> {mode === "analyze" ? "Analizar" : mode === "fill" ? "Proponer valores" : "Generar"}
            </button>
          )}
        </>
      }
    >
      <div className="sh-ai-modes" role="tablist">
        {(["formula", "analyze", "fill"] as const).map((m) => (
          <button
            type="button"
            role="tab"
            key={m}
            aria-selected={mode === m}
            className={"btn small " + (mode === m ? "primary" : "outline")}
            disabled={ctl.readOnly && m !== "analyze"}
            onClick={() => {
              setMode(m);
              setFormula(null);
              setAnalysis(null);
              setFill(null);
              setError("");
            }}
          >
            {m === "formula" ? "Generar fórmula" : m === "analyze" ? "Analizar datos" : "Rellenar columna"}
          </button>
        ))}
      </div>
      <label className="field">
        <span>{mode === "formula" ? "¿Qué quieres calcular?" : mode === "analyze" ? "Pregunta (opcional)" : "Indicaciones (opcional)"}</span>
        <textarea
          rows={3}
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          placeholder={mode === "formula" ? "p. ej. suma de los importes de la columna C cuando la B es «Pagado»" : mode === "analyze" ? "p. ej. ¿qué mes tuvo más gastos?" : "p. ej. extrae el dominio del correo"}
        />
      </label>
      <p className="ofc-hint">Se envía a la IA una muestra de la tabla alrededor de la selección. Revisa el resultado antes de escribirlo en la hoja.</p>
      {busy && <Spinner />}
      {error && <p className="form-error">{error}</p>}
      {formula && (
        <div className="sh-ai-result">
          <code>{formula.formula}</code>
          <p>{formula.explanation}</p>
        </div>
      )}
      {analysis && <div className="sh-ai-result sh-ai-text">{analysis}</div>}
      {fill && (
        <div className="sh-ai-result">
          <table className="sh-keys">
            <tbody>
              {fill.rows.slice(0, 50).map((x) => (
                <tr key={x.r}>
                  <td>{`${colName(fill.col)}${x.r + 1}`}</td>
                  <td>{x.value}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {fill.rows.length > 50 && <p className="ofc-hint">…y {fill.rows.length - 50} más</p>}
        </div>
      )}
    </Dialog>
  );
}
