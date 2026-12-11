// Diálogos y paneles: buscar y reemplazar, formato personalizado, formato condicional, validación de datos,
// ordenar intervalo, intervalos con nombre, configuración regional, funciones, atajos, tamaño de filas/columnas,
// desplegable de lista y filtro de columna.

import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Plus, Search, Trash2, X } from "lucide-react";
import { Dialog } from "../../lib/ui";
import { allFunctions, CATEGORY_LABELS, colName, displayName, formatValue, parseRange, quoteSheet, rangeName, toCanonical } from "../engine";
import { parseInput } from "../model/input";
import type { CondFormat, CondRule, Rect, Style, ValidationRule } from "../model/types";
import { currentRegion } from "./commands";
import type { SheetController } from "./controller";
import { Floating } from "./widgets";

// ---------- Buscar y reemplazar ----------

interface FindOpts {
  q: string;
  caseSensitive: boolean;
  whole: boolean;
  formulas: boolean;
  allSheets: boolean;
  regex: boolean;
}

function matcher(o: FindOpts): ((s: string) => boolean) | null {
  if (!o.q) return null;
  try {
    const src = o.regex ? o.q : o.q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const re = new RegExp(o.whole ? `^(?:${src})$` : src, o.caseSensitive ? "" : "i");
    return (s) => re.test(s);
  } catch {
    return null;
  }
}

function cellText(ctl: SheetController, sheet: string, r: number, c: number, formulas: boolean): string {
  const v = ctl.model.view(sheet)!;
  const raw = v.raw(r, c);
  if (formulas && typeof raw === "string" && raw.startsWith("=")) return ctl.model.displayFormula(raw);
  return v.display(r, c).text;
}

/** Celdas con contenido de una hoja, en orden de lectura. */
function orderedCells(ctl: SheetController, sheet: string): { r: number; c: number }[] {
  const v = ctl.model.view(sheet)!;
  const out: { r: number; c: number }[] = [];
  for (const k of v.cells.keys()) {
    const i = k.indexOf(":");
    const r = v.rowIdx.get(k.slice(0, i));
    const c = v.colIdx.get(k.slice(i + 1));
    if (r !== undefined && c !== undefined) out.push({ r, c });
  }
  out.sort((a, b) => a.r - b.r || a.c - b.c);
  return out;
}

export function FindReplace({ ctl, replace: initialReplace, onClose }: { ctl: SheetController; replace?: boolean; onClose: () => void }) {
  const [o, setO] = useState<FindOpts>({ q: "", caseSensitive: false, whole: false, formulas: false, allSheets: false, regex: false });
  const [rep, setRep] = useState("");
  const [showReplace, setShowReplace] = useState(!!initialReplace);
  const [status, setStatus] = useState("");
  const model = ctl.model;

  const sheetsToSearch = () => (o.allSheets ? model.sheetList().filter((s) => !s.hidden).map((s) => s.id) : [ctl.sheetId]);

  const find = (dir: 1 | -1) => {
    const m = matcher(o);
    if (!m) return setStatus(o.q ? "Expresión no válida" : "");
    const sheets = sheetsToSearch();
    const startSheet = Math.max(0, sheets.indexOf(ctl.sheetId));
    const cur = ctl.findHit && ctl.findHit.sheet === ctl.sheetId ? ctl.findHit : { r: ctl.sel.active.r, c: ctl.sel.active.c - (ctl.findHit ? 0 : 1) };
    for (let k = 0; k <= sheets.length; k++) {
      const si = (startSheet + dir * k + sheets.length * 2) % sheets.length;
      const sheet = sheets[si];
      let cells = orderedCells(ctl, sheet);
      if (dir < 0) cells = cells.reverse();
      for (const p of cells) {
        if (k === 0) {
          const after = dir > 0 ? p.r > cur.r || (p.r === cur.r && p.c > cur.c) : p.r < cur.r || (p.r === cur.r && p.c < cur.c);
          if (!after) continue;
        }
        if (m(cellText(ctl, sheet, p.r, p.c, o.formulas))) {
          if (sheet !== ctl.sheetId) ctl.setSheet(sheet);
          ctl.findHit = { sheet, ...p };
          ctl.select(p);
          setStatus("");
          return true;
        }
      }
      if (k === 0 && sheets.length === 1) {
        // Dar la vuelta en la misma hoja.
        for (const p of cells)
          if (m(cellText(ctl, sheet, p.r, p.c, o.formulas))) {
            ctl.findHit = { sheet, ...p };
            ctl.select(p);
            setStatus("Se ha vuelto al principio");
            return true;
          }
        break;
      }
    }
    setStatus("Sin resultados");
    return false;
  };

  const replaceIn = (sheet: string, r: number, c: number): boolean => {
    const v = model.view(sheet)!;
    const raw = v.raw(r, c);
    if (raw === undefined) return false;
    const src = o.regex ? o.q : o.q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const re = new RegExp(o.whole ? `^(?:${src})$` : src, o.caseSensitive ? "g" : "gi");
    if (typeof raw === "string" && raw.startsWith("=")) {
      if (!o.formulas) return false;
      const disp = model.displayFormula(raw);
      const next = disp.replace(re, rep);
      if (next === disp) return false;
      model.setCells(sheet, [{ r, c, raw: toCanonical(next, model.formulaLocale) }]);
      return true;
    }
    const text = v.display(r, c).text;
    const next = text.replace(re, rep);
    if (next === text) return false;
    const p = parseInput(next, model.formulaLocale);
    model.setCells(sheet, [{ r, c, raw: p.raw }]);
    return true;
  };

  const replaceOne = () => {
    const h = ctl.findHit;
    if (h && !ctl.readOnly) replaceIn(h.sheet, h.r, h.c);
    find(1);
  };

  const replaceAll = () => {
    const m = matcher(o);
    if (!m || ctl.readOnly) return;
    let n = 0;
    model.tx(() => {
      for (const sheet of sheetsToSearch())
        for (const p of orderedCells(ctl, sheet)) if (m(cellText(ctl, sheet, p.r, p.c, o.formulas)) && replaceIn(sheet, p.r, p.c)) n++;
    });
    setStatus(n ? `${n} ${n === 1 ? "sustitución" : "sustituciones"}` : "Sin resultados");
  };

  const close = () => {
    ctl.findHit = null;
    ctl.changed();
    onClose();
  };

  return (
    <div className="sh-findbox" role="dialog" aria-label="Buscar y reemplazar">
      <div className="sh-find-row">
        <Search size={16} aria-hidden="true" />
        <input
          autoFocus
          aria-label="Buscar"
          placeholder="Buscar en la hoja"
          value={o.q}
          onChange={(e) => setO({ ...o, q: e.target.value })}
          onKeyDown={(e) => {
            if (e.key === "Enter") find(e.shiftKey ? -1 : 1);
            if (e.key === "Escape") close();
          }}
        />
        <button type="button" className="ofc-tb" aria-label="Anterior" title="Anterior" onClick={() => find(-1)}>
          <ArrowUp size={16} />
        </button>
        <button type="button" className="ofc-tb" aria-label="Siguiente" title="Siguiente" onClick={() => find(1)}>
          <ArrowDown size={16} />
        </button>
        <button type="button" className="ofc-tb" aria-label="Cerrar" title="Cerrar" onClick={close}>
          <X size={16} />
        </button>
      </div>
      {showReplace ? (
        <div className="sh-find-row">
          <input aria-label="Reemplazar por" placeholder="Reemplazar por" value={rep} onChange={(e) => setRep(e.target.value)} onKeyDown={(e) => e.key === "Escape" && close()} />
          <button type="button" className="btn small outline" disabled={ctl.readOnly} onClick={replaceOne}>
            Reemplazar
          </button>
          <button type="button" className="btn small outline" disabled={ctl.readOnly} onClick={replaceAll}>
            Todo
          </button>
        </div>
      ) : (
        !ctl.readOnly && (
          <button type="button" className="btn text small" onClick={() => setShowReplace(true)}>
            Reemplazar…
          </button>
        )
      )}
      <div className="sh-find-opts">
        <label>
          <input type="checkbox" checked={o.caseSensitive} onChange={(e) => setO({ ...o, caseSensitive: e.target.checked })} /> Mayúsculas
        </label>
        <label>
          <input type="checkbox" checked={o.whole} onChange={(e) => setO({ ...o, whole: e.target.checked })} /> Celda entera
        </label>
        <label>
          <input type="checkbox" checked={o.formulas} onChange={(e) => setO({ ...o, formulas: e.target.checked })} /> En fórmulas
        </label>
        <label>
          <input type="checkbox" checked={o.regex} onChange={(e) => setO({ ...o, regex: e.target.checked })} /> Expresión regular
        </label>
        <label>
          <input type="checkbox" checked={o.allSheets} onChange={(e) => setO({ ...o, allSheets: e.target.checked })} /> Todas las hojas
        </label>
      </div>
      {status && (
        <div className="sh-find-status" role="status">
          {status}
        </div>
      )}
    </div>
  );
}

// ---------- Formato de número personalizado ----------

export function NumberFormatDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const st = ctl.styleOfActive();
  const [nf, setNf] = useState(st.nf ?? "");
  const v = ctl.view;
  const sample = v.value(ctl.sel.active.r, ctl.sel.active.c);
  const preview = formatValue(typeof sample === "number" ? sample : 1234.5678, nf || undefined, ctl.model.fmtLocale);
  const examples = ["#,##0.00", '#,##0.00 "€"', "0.0%", "dd/mm/yyyy", "dddd, d mmmm yyyy", "hh:mm", "[h]:mm:ss", '#,##0;[Red]-#,##0', "0.00E+00", '"Total: "@', "000000"];
  return (
    <Dialog
      title="Formato de número personalizado"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            Cancelar
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => {
              ctl.patchStyle({ nf: nf || undefined });
              onClose();
            }}
          >
            Aplicar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Código de formato</span>
        <input value={nf} onChange={(e) => setNf(e.target.value)} placeholder="#,##0.00" spellCheck={false} />
      </label>
      <p className="sh-fmt-preview" style={{ color: preview.color }}>
        Vista previa: <b>{preview.text}</b>
      </p>
      <p className="ofc-hint">Usa «.» como separador decimal y «,» para los miles en el código; se mostrarán según la configuración regional de la hoja.</p>
      <div className="sh-fmt-examples">
        {examples.map((x) => (
          <button type="button" key={x} className="chip" onClick={() => setNf(x)}>
            {x}
          </button>
        ))}
      </div>
    </Dialog>
  );
}

// ---------- Formato condicional ----------

const COND_LABELS: Record<string, string> = {
  gt: "Mayor que",
  gte: "Mayor o igual que",
  lt: "Menor que",
  lte: "Menor o igual que",
  eq: "Igual a",
  neq: "Distinto de",
  between: "Entre",
  contains: "El texto contiene",
  notContains: "El texto no contiene",
  starts: "El texto empieza por",
  ends: "El texto termina en",
  textEq: "El texto es exactamente",
  blank: "Está vacía",
  notBlank: "No está vacía",
  duplicate: "Valores duplicados",
  formula: "La fórmula personalizada es",
  scale: "Escala de colores",
};

function ruleSummary(rule: CondRule): string {
  switch (rule.type) {
    case "cell":
      return `${COND_LABELS[rule.op]} ${rule.a}${rule.op === "between" ? ` y ${rule.b ?? ""}` : ""}`;
    case "text":
      return `${COND_LABELS[rule.op === "eq" ? "textEq" : rule.op]} «${rule.a}»`;
    case "formula":
      return `${COND_LABELS.formula} ${rule.f}`;
    default:
      return COND_LABELS[rule.type];
  }
}

export function CondFormatPanel({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const model = ctl.model;
  const v = ctl.view;
  const [editing, setEditing] = useState<string | null>(null);
  const list = [...v.condFormats.entries()].sort((a, b) => a[1].order - b[1].order);
  const startNew = () => {
    const rect = ctl.range;
    const used = v.usedBounds();
    const r = { ...rect, r2: Math.min(rect.r2, Math.max(rect.r1, used.rows - 1)), c2: Math.min(rect.c2, Math.max(rect.c1, used.cols - 1)) };
    const cf: CondFormat = { range: v.idRange(r), rule: { type: "cell", op: "gt", a: "0" }, style: { bg: "#b7e1cd" }, order: list.length ? list[list.length - 1][1].order + 1 : 0 };
    const id = model.putObject(ctl.sheetId, "condFormats", null, cf);
    setEditing(id);
  };
  return (
    <aside className="sh-panel" aria-label="Formato condicional">
      <header>
        <h2>Formato condicional</h2>
        <button type="button" className="btn text small" onClick={onClose}>
          Cerrar
        </button>
      </header>
      <div className="sh-panel-body">
        {editing && v.condFormats.get(editing) ? (
          <CondEditor ctl={ctl} id={editing} onDone={() => setEditing(null)} />
        ) : (
          <>
            {list.length === 0 && <p className="ofc-hint">Esta hoja no tiene reglas. Selecciona un intervalo y añade una.</p>}
            {list.map(([id, cf]) => {
              const rect = v.rectOf(cf.range);
              return (
                <div key={id} className="sh-rule" role="button" tabIndex={0} onClick={() => setEditing(id)} onKeyDown={(e) => e.key === "Enter" && setEditing(id)}>
                  <span className="sh-rule-swatch" style={{ background: cf.rule.type === "scale" ? `linear-gradient(90deg, ${cf.rule.min}, ${cf.rule.max})` : cf.style.bg ?? "#fff", color: cf.style.fc, fontWeight: cf.style.b ? 700 : 400 }}>
                    123
                  </span>
                  <span className="sh-rule-text">
                    <b>{ruleSummary(cf.rule)}</b>
                    <small>{rect ? rangeName(rect) : "(intervalo eliminado)"}</small>
                  </span>
                  <button
                    type="button"
                    className="ofc-tb"
                    aria-label="Eliminar regla"
                    onClick={(e) => {
                      e.stopPropagation();
                      model.putObject(ctl.sheetId, "condFormats", id, null);
                    }}
                  >
                    <Trash2 size={15} />
                  </button>
                </div>
              );
            })}
            {!ctl.readOnly && (
              <button type="button" className="btn outline" onClick={startNew}>
                <Plus size={16} /> Añadir regla
              </button>
            )}
          </>
        )}
      </div>
    </aside>
  );
}

function CondEditor({ ctl, id, onDone }: { ctl: SheetController; id: string; onDone: () => void }) {
  const model = ctl.model;
  const v = ctl.view;
  const cf = v.condFormats.get(id)!;
  const rect = v.rectOf(cf.range);
  const [rangeText, setRangeText] = useState(rect ? rangeName(rect) : "");
  const save = (patch: Partial<CondFormat>) => model.putObject(ctl.sheetId, "condFormats", id, { ...cf, ...patch });
  const kind = cf.rule.type === "cell" ? cf.rule.op : cf.rule.type === "text" ? (cf.rule.op === "eq" ? "textEq" : cf.rule.op) : cf.rule.type;
  const setKind = (k: string) => {
    let rule: CondRule;
    if (["gt", "gte", "lt", "lte", "eq", "neq", "between"].includes(k)) rule = { type: "cell", op: k as "gt", a: "a" in cf.rule && typeof cf.rule.a === "string" ? cf.rule.a : "0", b: k === "between" ? "100" : undefined };
    else if (["contains", "notContains", "starts", "ends", "textEq"].includes(k)) rule = { type: "text", op: (k === "textEq" ? "eq" : k) as "contains", a: "a" in cf.rule && typeof cf.rule.a === "string" ? cf.rule.a : "" };
    else if (k === "formula") rule = { type: "formula", f: "=" };
    else if (k === "scale") rule = { type: "scale", min: "#ffffff", max: "#57bb8a" };
    else rule = { type: k as "blank" };
    save({ rule });
  };
  const applyRange = () => {
    const pr = parseRange(rangeText);
    if (!pr) return ctl.notify("Intervalo no válido");
    const r2 = Math.min(pr.r2, v.rowCount - 1);
    const c2 = Math.min(pr.c2, v.colCount - 1);
    save({ range: v.idRange({ r1: pr.r1, c1: pr.c1, r2, c2 }) });
  };
  const style = cf.style;
  const setStyle = (p: Partial<Style>) => {
    const next = { ...style, ...p } as Record<string, unknown>;
    for (const k of Object.keys(next)) if (next[k] === undefined || next[k] === false) delete next[k];
    save({ style: next as CondFormat["style"] });
  };
  return (
    <div className="sh-cond-editor">
      <label className="field">
        <span>Aplicar al intervalo</span>
        <input value={rangeText} onChange={(e) => setRangeText(e.target.value)} onBlur={applyRange} onKeyDown={(e) => e.key === "Enter" && applyRange()} />
      </label>
      <label className="field">
        <span>Dar formato si…</span>
        <select value={kind} onChange={(e) => setKind(e.target.value)}>
          {Object.entries(COND_LABELS).map(([k, l]) => (
            <option key={k} value={k}>
              {l}
            </option>
          ))}
        </select>
      </label>
      {cf.rule.type === "cell" && (
        <div className="sh-inline">
          <input aria-label="Valor" defaultValue={cf.rule.a} onBlur={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "cell" }>), a: e.target.value } })} />
          {cf.rule.op === "between" && <input aria-label="Segundo valor" defaultValue={cf.rule.b} onBlur={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "cell" }>), b: e.target.value } })} />}
        </div>
      )}
      {cf.rule.type === "text" && <input aria-label="Texto" defaultValue={cf.rule.a} onBlur={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "text" }>), a: e.target.value } })} />}
      {cf.rule.type === "formula" && (
        <>
          <input
            aria-label="Fórmula"
            defaultValue={model.displayFormula(cf.rule.f.startsWith("=") ? cf.rule.f : "=" + cf.rule.f)}
            onBlur={(e) => {
              const t = e.target.value.startsWith("=") ? e.target.value : "=" + e.target.value;
              save({ rule: { type: "formula", f: toCanonical(t, model.formulaLocale) } });
            }}
          />
          <p className="ofc-hint">Escríbela para la primera celda del intervalo, p. ej. {model.lang === "es" ? "=$C2>100" : "=$C2>100"}; se ajusta en cada celda.</p>
        </>
      )}
      {cf.rule.type === "scale" ? (
        <div className="sh-inline">
          <label>
            Mínimo <input type="color" value={cf.rule.min} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), min: e.target.value } })} />
          </label>
          <label>
            Medio <input type="checkbox" checked={!!cf.rule.mid} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), mid: e.target.checked ? "#ffd666" : undefined } })} />
            {cf.rule.mid && <input type="color" value={cf.rule.mid} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), mid: e.target.value } })} />}
          </label>
          <label>
            Máximo <input type="color" value={cf.rule.max} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), max: e.target.value } })} />
          </label>
        </div>
      ) : (
        <div className="field">
          <span>Estilo</span>
          <div className="sh-inline">
            <button type="button" className={"ofc-tb" + (style.b ? " on" : "")} aria-label="Negrita" onClick={() => setStyle({ b: !style.b })}>
              <b>N</b>
            </button>
            <button type="button" className={"ofc-tb" + (style.i ? " on" : "")} aria-label="Cursiva" onClick={() => setStyle({ i: !style.i })}>
              <i>K</i>
            </button>
            <button type="button" className={"ofc-tb" + (style.st ? " on" : "")} aria-label="Tachado" onClick={() => setStyle({ st: !style.st })}>
              <s>S</s>
            </button>
            <label>
              Texto <input type="color" value={style.fc ?? "#000000"} onChange={(e) => setStyle({ fc: e.target.value })} />
            </label>
            <label>
              Relleno <input type="color" value={style.bg ?? "#ffffff"} onChange={(e) => setStyle({ bg: e.target.value })} />
            </label>
          </div>
          <div className="sh-cond-presets">
            {[
              { bg: "#b7e1cd", fc: "#0d652d" },
              { bg: "#f4c7c3", fc: "#a50e0e" },
              { bg: "#fce8b2", fc: "#7f6000" },
              { bg: "#c6dafc", fc: "#174ea6" },
              { bg: undefined, fc: "#d93025", b: true },
            ].map((p, i) => (
              <button type="button" key={i} className="sh-cond-preset" style={{ background: p.bg ?? "#fff", color: p.fc, fontWeight: p.b ? 700 : 400 }} onClick={() => save({ style: p })}>
                123
              </button>
            ))}
          </div>
        </div>
      )}
      <div className="sh-inline">
        <button type="button" className="btn primary small" onClick={onDone}>
          Hecho
        </button>
        <button
          type="button"
          className="btn text small danger"
          onClick={() => {
            model.putObject(ctl.sheetId, "condFormats", id, null);
            onDone();
          }}
        >
          Eliminar regla
        </button>
      </div>
    </div>
  );
}

// ---------- Validación de datos ----------

export function ValidationDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const model = ctl.model;
  const v = ctl.view;
  const existing = ctl.validationAt(ctl.sel.active.r, ctl.sel.active.c);
  const init = existing?.val;
  const rect0 = init ? v.rectOf(init.range) : ctl.range;
  const [rangeText, setRangeText] = useState(rect0 ? rangeName(rect0) : rangeName(ctl.range));
  const [type, setType] = useState<ValidationRule["type"] | "listRange">(init?.rule.type === "list" && init.rule.source ? "listRange" : init?.rule.type ?? "list");
  const [items, setItems] = useState(init?.rule.type === "list" && init.rule.values ? init.rule.values.join("\n") : "");
  const srcRect = init?.rule.type === "list" && init.rule.source ? model.view(init.rule.source.s ?? v.id)?.rectOf(init.rule.source) : null;
  const [source, setSource] = useState(srcRect ? rangeName(srcRect) : "");
  const [numOp, setNumOp] = useState(init?.rule.type === "number" ? init.rule.op : "between");
  const [a, setA] = useState(init?.rule.type === "number" ? String(init.rule.a) : "0");
  const [b, setB] = useState(init?.rule.type === "number" && init.rule.b !== undefined ? String(init.rule.b) : "100");
  const [max, setMax] = useState(init?.rule.type === "textLength" ? String(init.rule.max) : "50");
  const [strict, setStrict] = useState(init ? ("strict" in init.rule ? !!init.rule.strict : false) : true);
  const [help, setHelp] = useState(init?.help ?? "");

  const save = () => {
    const pr = parseRange(rangeText);
    if (!pr) return ctl.notify("Intervalo no válido");
    const rect: Rect = { r1: pr.r1, c1: pr.c1, r2: Math.min(pr.r2, v.rowCount - 1), c2: Math.min(pr.c2, v.colCount - 1) };
    let rule: ValidationRule;
    if (type === "list") rule = { type: "list", values: items.split(/\n|;/).map((x) => x.trim()).filter(Boolean), strict };
    else if (type === "listRange") {
      const sr = parseRange(source);
      const sv = sr?.sheet ? model.sheetByName(sr.sheet) : v;
      if (!sr || !sv) return ctl.notify("Intervalo de la lista no válido");
      rule = { type: "list", source: { ...sv.idRange({ r1: sr.r1, c1: sr.c1, r2: Math.min(sr.r2, sv.rowCount - 1), c2: Math.min(sr.c2, sv.colCount - 1) }), s: sv.id }, strict };
    } else if (type === "checkbox") rule = { type: "checkbox" };
    else if (type === "number") rule = { type: "number", op: numOp as "between", a: Number(a.replace(",", ".")) || 0, b: numOp === "between" ? Number(b.replace(",", ".")) || 0 : undefined, strict };
    else rule = { type: "textLength", max: Math.max(1, Number(max) || 1), strict };
    model.tx(() => {
      if (existing) v.validations.delete(existing.id);
      model.putObject(ctl.sheetId, "validations", null, { range: v.idRange(rect), rule, help: help || undefined });
      if (rule.type === "checkbox") {
        const entries = [];
        for (let r = rect.r1; r <= Math.min(rect.r2, rect.r1 + 5000); r++) for (let c = rect.c1; c <= rect.c2; c++) if (typeof v.raw(r, c) !== "boolean") entries.push({ r, c, raw: false });
        model.setCells(ctl.sheetId, entries, { noTx: true });
      }
    });
    onClose();
  };

  return (
    <Dialog
      title="Validación de datos"
      onClose={onClose}
      footer={
        <>
          {existing && (
            <button
              type="button"
              className="btn text danger"
              onClick={() => {
                model.tx(() => v.validations.delete(existing.id));
                onClose();
              }}
            >
              Quitar regla
            </button>
          )}
          <button type="button" className="btn outline" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" onClick={save}>
            Guardar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Intervalo</span>
        <input value={rangeText} onChange={(e) => setRangeText(e.target.value)} />
      </label>
      <label className="field">
        <span>Criterio</span>
        <select value={type} onChange={(e) => setType(e.target.value as typeof type)}>
          <option value="list">Desplegable (lista de elementos)</option>
          <option value="listRange">Desplegable (de un intervalo)</option>
          <option value="checkbox">Casilla de verificación</option>
          <option value="number">Número</option>
          <option value="textLength">Longitud del texto</option>
        </select>
      </label>
      {type === "list" && (
        <label className="field">
          <span>Elementos (uno por línea)</span>
          <textarea rows={5} value={items} onChange={(e) => setItems(e.target.value)} placeholder={"Pendiente\nEn curso\nHecho"} />
        </label>
      )}
      {type === "listRange" && (
        <label className="field">
          <span>Intervalo con los valores</span>
          <input value={source} onChange={(e) => setSource(e.target.value)} placeholder="Hoja 2!A1:A10" />
        </label>
      )}
      {type === "number" && (
        <div className="sh-inline">
          <select aria-label="Condición" value={numOp} onChange={(e) => setNumOp(e.target.value as typeof numOp)}>
            <option value="between">entre</option>
            <option value="gt">mayor que</option>
            <option value="gte">mayor o igual que</option>
            <option value="lt">menor que</option>
            <option value="lte">menor o igual que</option>
            <option value="eq">igual a</option>
          </select>
          <input aria-label="Valor" value={a} onChange={(e) => setA(e.target.value)} />
          {numOp === "between" && <input aria-label="Valor máximo" value={b} onChange={(e) => setB(e.target.value)} />}
        </div>
      )}
      {type === "textLength" && (
        <label className="field">
          <span>Máximo de caracteres</span>
          <input type="number" min={1} value={max} onChange={(e) => setMax(e.target.value)} />
        </label>
      )}
      {type !== "checkbox" && (
        <>
          <label className="sh-check">
            <input type="checkbox" checked={strict} onChange={(e) => setStrict(e.target.checked)} /> Rechazar los datos no válidos
          </label>
          <label className="field">
            <span>Texto de ayuda (opcional)</span>
            <input value={help} onChange={(e) => setHelp(e.target.value)} />
          </label>
        </>
      )}
    </Dialog>
  );
}

// ---------- Ordenar intervalo ----------

export function SortDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const v = ctl.view;
  const initial = ctl.range.r1 === ctl.range.r2 ? currentRegion(ctl) : ctl.range;
  const [header, setHeader] = useState(typeof v.value(initial.r1, initial.c1) === "string" && typeof v.value(initial.r1 + 1, initial.c1) !== "string");
  const [keys, setKeys] = useState<{ c: number; dir: 1 | -1 }[]>([{ c: ctl.sel.active.c >= initial.c1 && ctl.sel.active.c <= initial.c2 ? ctl.sel.active.c : initial.c1, dir: 1 }]);
  const cols: number[] = [];
  for (let c = initial.c1; c <= initial.c2; c++) cols.push(c);
  const label = (c: number) => (header ? `${v.display(initial.r1, c).text || "Columna " + colName(c)}` : `Columna ${colName(c)}`);
  return (
    <Dialog
      title={`Ordenar el intervalo ${rangeName(initial)}`}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            Cancelar
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => {
              ctl.model.sortRange(ctl.sheetId, initial, keys, header);
              onClose();
            }}
          >
            Ordenar
          </button>
        </>
      }
    >
      <label className="sh-check">
        <input type="checkbox" checked={header} onChange={(e) => setHeader(e.target.checked)} /> Los datos tienen fila de encabezado
      </label>
      {keys.map((k, i) => (
        <div key={i} className="sh-inline sh-sort-row">
          <span>{i === 0 ? "Ordenar por" : "y después por"}</span>
          <select aria-label="Columna" value={k.c} onChange={(e) => setKeys(keys.map((x, j) => (j === i ? { ...x, c: Number(e.target.value) } : x)))}>
            {cols.map((c) => (
              <option key={c} value={c}>
                {label(c)}
              </option>
            ))}
          </select>
          <select aria-label="Orden" value={k.dir} onChange={(e) => setKeys(keys.map((x, j) => (j === i ? { ...x, dir: Number(e.target.value) as 1 | -1 } : x)))}>
            <option value={1}>A → Z</option>
            <option value={-1}>Z → A</option>
          </select>
          {i > 0 && (
            <button type="button" className="ofc-tb" aria-label="Quitar" onClick={() => setKeys(keys.filter((_, j) => j !== i))}>
              <X size={15} />
            </button>
          )}
        </div>
      ))}
      {keys.length < 4 && (
        <button type="button" className="btn text small" onClick={() => setKeys([...keys, { c: cols[0], dir: 1 }])}>
          <Plus size={15} /> Añadir otra columna
        </button>
      )}
    </Dialog>
  );
}

// ---------- Intervalos con nombre ----------

export function NamesDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const model = ctl.model;
  const [name, setName] = useState("");
  const [ref, setRef] = useState(`${quoteSheet(ctl.view.name)}!${rangeName(ctl.range)}`);
  const [, force] = useState(0);
  const names = [...model.names.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  const add = () => {
    const n = name.trim();
    if (!/^[A-Za-z_ÁÉÍÓÚÜÑáéíóúüñ][\w.ÁÉÍÓÚÜÑáéíóúüñ]*$/.test(n) || /^[A-Za-z]{1,3}\d+$/.test(n)) return ctl.notify("Nombre no válido: usa letras, números y «_», sin espacios ni forma de celda");
    const pr = parseRange(ref);
    if (!pr) return ctl.notify("Intervalo no válido");
    const sheet = pr.sheet ?? ctl.view.name;
    const abs = `${quoteSheet(sheet)}!${rangeName(pr).replace(/([A-Z]+)(\d+)/g, "$$$1$$$2")}`;
    model.defineName(n, abs);
    setName("");
    force((x) => x + 1);
  };
  return (
    <Dialog title="Intervalos con nombre" onClose={onClose} width={520}>
      {names.length === 0 && <p className="ofc-hint">Aún no hay nombres. Un nombre se puede usar en las fórmulas en lugar del intervalo, p. ej. =SUMA(Ventas).</p>}
      <ul className="sh-names">
        {names.map(([n, r]) => (
          <li key={n}>
            <button
              type="button"
              className="btn text small"
              onClick={() => {
                ctl.goTo(n);
                onClose();
              }}
            >
              <b>{n}</b>
            </button>
            <code>{r}</code>
            {!ctl.readOnly && (
              <button
                type="button"
                className="ofc-tb"
                aria-label={`Eliminar ${n}`}
                onClick={() => {
                  model.defineName(n, null);
                  force((x) => x + 1);
                }}
              >
                <Trash2 size={15} />
              </button>
            )}
          </li>
        ))}
      </ul>
      {!ctl.readOnly && (
        <div className="sh-inline">
          <input aria-label="Nombre" placeholder="Nombre" value={name} onChange={(e) => setName(e.target.value)} />
          <input aria-label="Intervalo" value={ref} onChange={(e) => setRef(e.target.value)} />
          <button type="button" className="btn primary small" onClick={add}>
            Añadir
          </button>
        </div>
      )}
    </Dialog>
  );
}

// ---------- Configuración regional ----------

export function LocaleDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const model = ctl.model;
  const [lang, setLang] = useState(model.lang);
  const [decimal, setDecimal] = useState(model.decimal);
  return (
    <Dialog
      title="Configuración de la hoja de cálculo"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            Cancelar
          </button>
          <button
            type="button"
            className="btn primary"
            disabled={ctl.readOnly}
            onClick={() => {
              model.setLocale(lang, decimal);
              onClose();
            }}
          >
            Guardar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Idioma de las funciones</span>
        <select value={lang} onChange={(e) => setLang(e.target.value as "es" | "en")}>
          <option value="es">Español (SUMA, SI, BUSCARV…; argumentos separados por «;»)</option>
          <option value="en">Inglés (SUM, IF, VLOOKUP…; argumentos separados por «,»)</option>
        </select>
      </label>
      <label className="field">
        <span>Separador decimal</span>
        <select value={decimal} onChange={(e) => setDecimal(e.target.value as "." | ",")}>
          <option value=",">Coma (1.234,56)</option>
          <option value=".">Punto (1,234.56)</option>
        </select>
      </label>
      <p className="ofc-hint">Afecta a cómo se muestran y escriben las fórmulas y los números para todas las personas que editan este archivo. Las fórmulas se guardan siempre en un formato neutro, así que cambiarlo no las rompe.</p>
    </Dialog>
  );
}

// ---------- Lista de funciones ----------

export function FunctionsDialog({ ctl, onClose, onInsert }: { ctl: SheetController; onClose: () => void; onInsert: (fn: string) => void }) {
  const [q, setQ] = useState("");
  const [cat, setCat] = useState("");
  const lang = ctl.model.lang;
  const fns = useMemo(() => allFunctions(), []);
  const fold = (s: string) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
  const shown = fns
    .filter((f) => (!cat || f.cat === cat) && (!q || fold(f.name + " " + f.es + " " + f.desc).includes(fold(q))))
    .sort((a, b) => displayName(a.name, lang).localeCompare(displayName(b.name, lang)));
  return (
    <Dialog title={`Funciones (${fns.length})`} onClose={onClose} width={640}>
      <div className="sh-inline">
        <input aria-label="Buscar función" placeholder="Buscar (p. ej. «buscar», «fecha», SUMAR.SI)" value={q} onChange={(e) => setQ(e.target.value)} autoFocus />
        <select aria-label="Categoría" value={cat} onChange={(e) => setCat(e.target.value)}>
          <option value="">Todas</option>
          {Object.entries(CATEGORY_LABELS).map(([k, l]) => (
            <option key={k} value={k}>
              {l}
            </option>
          ))}
        </select>
      </div>
      <ul className="sh-fn-list">
        {shown.map((f) => (
          <li key={f.name}>
            <button
              type="button"
              disabled={ctl.readOnly}
              onClick={() => {
                onInsert(f.name);
                onClose();
              }}
            >
              <b>
                {displayName(f.name, lang)}({f.args.join(ctl.model.formulaLocale.argSep + " ")})
              </b>
              <span>{f.desc}</span>
              {lang === "es" && f.es !== f.name && <small>En inglés: {f.name}</small>}
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

// ---------- Atajos ----------

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const rows: [string, string][] = [
    ["Ctrl+C / Ctrl+X / Ctrl+V", "Copiar / cortar / pegar"],
    ["Ctrl+Mayús+V", "Pegar solo los valores"],
    ["Ctrl+Z / Ctrl+Y", "Deshacer / rehacer"],
    ["Ctrl+B / Ctrl+I / Ctrl+U", "Negrita / cursiva / subrayado"],
    ["Ctrl+F / Ctrl+H", "Buscar / buscar y reemplazar"],
    ["Ctrl+D / Ctrl+R", "Rellenar hacia abajo / a la derecha"],
    ["Ctrl+Intro", "Escribir lo mismo en toda la selección"],
    ["Alt+Intro", "Salto de línea dentro de la celda"],
    ["F2 / Intro", "Editar la celda"],
    ["Ctrl+flecha", "Ir al borde de los datos"],
    ["Mayús+flecha", "Ampliar la selección"],
    ["Ctrl+Espacio / Mayús+Espacio", "Seleccionar columna / fila"],
    ["Ctrl+A", "Seleccionar todo"],
    ["Ctrl+; / Ctrl+Mayús+;", "Insertar fecha / hora actual"],
    ["Alt+=", "Autosuma"],
    ["Ctrl+Mayús+4 / Ctrl+Mayús+5", "Formato moneda / porcentaje"],
    ["Ctrl+\\", "Borrar formato"],
    ["Ctrl+Alt+M", "Insertar comentario"],
    ["Ctrl+P", "Imprimir o guardar como PDF"],
  ];
  return (
    <Dialog title="Combinaciones de teclas" onClose={onClose} width={560}>
      <table className="sh-keys">
        <tbody>
          {rows.map(([k, d]) => (
            <tr key={k}>
              <td>
                <kbd>{k}</kbd>
              </td>
              <td>{d}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Dialog>
  );
}

// ---------- Tamaño de filas/columnas ----------

export function SizeDialog({ ctl, axis, onClose }: { ctl: SheetController; axis: "row" | "col"; onClose: () => void }) {
  const v = ctl.view;
  const idx = axis === "row" ? ctl.selectedRows() : ctl.selectedCols();
  const cur = axis === "row" ? v.rowHeight(idx[0]) : v.colWidth(idx[0]);
  const [val, setVal] = useState(String(Math.round(cur)));
  return (
    <Dialog
      title={axis === "row" ? "Alto de fila" : "Ancho de columna"}
      onClose={onClose}
      width={360}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            Cancelar
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => {
              const n = Math.max(4, Math.min(2000, Number(val) || cur));
              if (axis === "row") ctl.model.setRowHeights(ctl.sheetId, idx, n);
              else ctl.model.setColWidths(ctl.sheetId, idx, n);
              onClose();
            }}
          >
            Aceptar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Píxeles</span>
        <input type="number" min={4} max={2000} value={val} onChange={(e) => setVal(e.target.value)} />
      </label>
    </Dialog>
  );
}

// ---------- Desplegable de lista ----------

export function ListPopup({ ctl, r, c, at, onClose }: { ctl: SheetController; r: number; c: number; at: { x: number; y: number }; onClose: () => void }) {
  const val = ctl.validationAt(r, c);
  const [q, setQ] = useState("");
  if (!val || val.val.rule.type !== "list") return null;
  const opts = ctl.listOptions(ctl.sheetId, val.val.rule);
  const cur = ctl.view.display(r, c).text;
  const shown = opts.filter((o) => o.toLowerCase().includes(q.toLowerCase()));
  const pick = (text: string) => {
    ctl.model.setInput(ctl.sheetId, r, c, text);
    onClose();
  };
  return (
    <Floating at={at} onClose={onClose} label="Elegir un valor">
      <div className="sh-listpop">
        {opts.length > 8 && <input autoFocus aria-label="Filtrar" placeholder="Buscar" value={q} onChange={(e) => setQ(e.target.value)} />}
        <ul role="listbox" aria-label="Valores permitidos">
          {shown.map((o) => (
            <li key={o} role="option" aria-selected={o === cur}>
              <button type="button" className={o === cur ? "on" : ""} onClick={() => pick(o)}>
                {o}
              </button>
            </li>
          ))}
          {cur && (
            <li>
              <button type="button" className="sh-listpop-clear" onClick={() => pick("")}>
                Borrar
              </button>
            </li>
          )}
        </ul>
      </div>
    </Floating>
  );
}

// ---------- Filtro de columna ----------

export function FilterPopup({ ctl, c, at, onClose }: { ctl: SheetController; c: number; at: { x: number; y: number }; onClose: () => void }) {
  const v = ctl.view;
  const model = ctl.model;
  const f = v.filter!;
  const rect = v.rectOf(f.range)!;
  const cid = v.colIds[c];
  const crit = f.crit[cid] ?? {};
  const values = useMemo(() => {
    const set = new Map<string, number>();
    const used = v.usedBounds();
    for (let r = rect.r1 + 1; r <= Math.min(rect.r2, used.rows - 1); r++) {
      const t = v.display(r, c).text;
      set.set(t, (set.get(t) ?? 0) + 1);
    }
    return [...set.keys()].sort((a, b) => a.localeCompare(b, "es", { numeric: true }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [c]);
  const [hidden, setHidden] = useState(new Set(crit.hidden ?? []));
  const [q, setQ] = useState("");
  const [cond, setCond] = useState(crit.cond?.op ?? "");
  const [condV, setCondV] = useState(crit.cond?.v ?? "");
  const shown = values.filter((x) => x.toLowerCase().includes(q.toLowerCase()));
  const apply = () => {
    model.setFilterCriterion(ctl.sheetId, c, { hidden: [...hidden], cond: cond ? { op: cond as "gt", v: condV } : undefined });
    onClose();
  };
  const sort = (dir: 1 | -1) => {
    model.sortRange(ctl.sheetId, rect, [{ c, dir }], true);
    onClose();
  };
  return (
    <Floating at={at} onClose={onClose} label="Filtro">
      <div className="sh-filterpop">
        <button type="button" className="btn text small" disabled={ctl.readOnly} onClick={() => sort(1)}>
          Ordenar A → Z
        </button>
        <button type="button" className="btn text small" disabled={ctl.readOnly} onClick={() => sort(-1)}>
          Ordenar Z → A
        </button>
        <label className="field">
          <span>Filtrar por condición</span>
          <select value={cond} onChange={(e) => setCond(e.target.value)}>
            <option value="">Ninguna</option>
            <option value="gt">Mayor que</option>
            <option value="lt">Menor que</option>
            <option value="eq">Igual a</option>
            <option value="neq">Distinto de</option>
            <option value="contains">El texto contiene</option>
            <option value="notContains">El texto no contiene</option>
            <option value="blank">Está vacía</option>
            <option value="notBlank">No está vacía</option>
          </select>
          {cond && cond !== "blank" && cond !== "notBlank" && <input aria-label="Valor de la condición" value={condV} onChange={(e) => setCondV(e.target.value)} />}
        </label>
        <span className="sh-filter-head">Filtrar por valores</span>
        <div className="sh-inline">
          <button type="button" className="btn text small" onClick={() => setHidden(new Set())}>
            Seleccionar todo
          </button>
          <button type="button" className="btn text small" onClick={() => setHidden(new Set(values))}>
            Borrar
          </button>
        </div>
        <input aria-label="Buscar valores" placeholder="Buscar" value={q} onChange={(e) => setQ(e.target.value)} />
        <ul className="sh-filter-values">
          {shown.slice(0, 500).map((x) => (
            <li key={x}>
              <label>
                <input
                  type="checkbox"
                  checked={!hidden.has(x)}
                  onChange={(e) => {
                    const n = new Set(hidden);
                    if (e.target.checked) n.delete(x);
                    else n.add(x);
                    setHidden(n);
                  }}
                />
                {x === "" ? "(Vacías)" : x}
              </label>
            </li>
          ))}
        </ul>
        <div className="sh-inline sh-filter-actions">
          <button type="button" className="btn outline small" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary small" onClick={apply}>
            Aceptar
          </button>
        </div>
      </div>
    </Floating>
  );
}

