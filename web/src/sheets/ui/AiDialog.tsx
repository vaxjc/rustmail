// AI in Spreadsheets (only if available): generate a formula, analyze data and fill a column from
// examples. Nothing is written to the sheet without the person confirming it.

import { useEffect, useState } from "react";
import { Dialog, Spinner } from "../../lib/ui";
import { AiIcon } from "../../lib/AiIcon";
import { colName, rangeName, toCanonical, toDisplay, LOCALE_EN } from "../engine";
import { parseInput } from "../model/input";
import { currentRegion } from "./commands";
import type { SheetController } from "./controller";
import { t as tr, useT } from "../i18n";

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
  if (!res.ok) throw new Error((data as { error?: string }).error || tr("ai.httpError", { status: res.status }));
  return data as T;
}

/** Sample of the table around the selection (TSV with column letters). */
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
  const t = useT();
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
        // Active column: rows with a value are examples; empty ones get filled.
        const v = ctl.view;
        const col = target.c;
        const rect = sample.rect;
        const examples: { r: number; value: string }[] = [];
        const todo: number[] = [];
        for (let r = rect.r1; r <= rect.r2; r++) {
          const text = v.display(r, col).text;
          if (text) examples.push({ r: r + 1, value: text });
          else todo.push(r + 1);
        }
        if (!examples.length || !todo.length) throw new Error(t("ai.needExamples"));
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
      title={t("ai.title")}
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            {t("action.close")}
          </button>
          {formula && mode === "formula" && !ctl.readOnly && (
            <button type="button" className="btn primary" onClick={insertFormula}>
              {t("ai.insertIn", { cell: rangeName({ r1: target.r, c1: target.c, r2: target.r, c2: target.c }) })}
            </button>
          )}
          {fill && mode === "fill" && fill.rows.length > 0 && !ctl.readOnly && (
            <button type="button" className="btn primary" onClick={applyFill}>
              {t("ai.writeValues", { count: fill.rows.length })}
            </button>
          )}
          {!(formula && mode === "formula") && !(fill && mode === "fill") && (
            <button type="button" className="btn primary" disabled={busy || (mode === "formula" && !prompt.trim())} onClick={() => void run()}>
              <AiIcon size={16} /> {mode === "analyze" ? t("ai.analyze") : mode === "fill" ? t("ai.propose") : t("ai.generate")}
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
            {m === "formula" ? t("tools.aiFormula") : m === "analyze" ? t("tools.aiAnalyze") : t("tools.aiFill")}
          </button>
        ))}
      </div>
      <label className="field">
        <span>{mode === "formula" ? t("ai.promptFormula") : mode === "analyze" ? t("ai.promptAnalyze") : t("ai.promptFill")}</span>
        <textarea
          rows={3}
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          placeholder={mode === "formula" ? t("ai.placeholderFormula") : mode === "analyze" ? t("ai.placeholderAnalyze") : t("ai.placeholderFill")}
        />
      </label>
      <p className="ofc-hint">{t("ai.hint")}</p>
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
          {fill.rows.length > 50 && <p className="ofc-hint">{t("ai.more", { count: fill.rows.length - 50 })}</p>}
        </div>
      )}
    </Dialog>
  );
}
