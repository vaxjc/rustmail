// Dialogs and panels: find and replace, custom format, conditional formatting, data validation,
// sort range, named ranges, locale settings, functions, shortcuts, row/column size,
// list dropdown and column filter.

import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Plus, Search, Trash2, X } from "lucide-react";
import { Dialog } from "../../lib/ui";
import { allFunctions, CATEGORY_LABELS, colName, displayName, formatValue, parseRange, quoteSheet, rangeName, toCanonical } from "../engine";
import { parseInput } from "../model/input";
import type { CondFormat, CondRule, Rect, Style, ValidationRule } from "../model/types";
import { currentRegion } from "./commands";
import type { SheetController } from "./controller";
import { Floating } from "./widgets";
import { getLocale } from "../../lib/i18n";
import { kbd } from "../i18n";
import { t as tr, useT, type SheetsDialogsKey } from "../dialogs.i18n";

// ---------- Find and replace ----------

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

/** Cells with content in a sheet, in reading order. */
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
  const t = useT();
  const [o, setO] = useState<FindOpts>({ q: "", caseSensitive: false, whole: false, formulas: false, allSheets: false, regex: false });
  const [rep, setRep] = useState("");
  const [showReplace, setShowReplace] = useState(!!initialReplace);
  const [status, setStatus] = useState("");
  const model = ctl.model;

  const sheetsToSearch = () => (o.allSheets ? model.sheetList().filter((s) => !s.hidden).map((s) => s.id) : [ctl.sheetId]);

  const find = (dir: 1 | -1) => {
    const m = matcher(o);
    if (!m) return setStatus(o.q ? t("find.invalidRegex") : "");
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
        // Wrap around on the same sheet.
        for (const p of cells)
          if (m(cellText(ctl, sheet, p.r, p.c, o.formulas))) {
            ctl.findHit = { sheet, ...p };
            ctl.select(p);
            setStatus(t("find.wrapped"));
            return true;
          }
        break;
      }
    }
    setStatus(t("find.noResults"));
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
    setStatus(n ? t("find.replaced", { count: n }) : t("find.noResults"));
  };

  const close = () => {
    ctl.findHit = null;
    ctl.changed();
    onClose();
  };

  return (
    <div className="sh-findbox" role="dialog" aria-label={t("find.title")}>
      <div className="sh-find-row">
        <Search size={16} aria-hidden="true" />
        <input
          autoFocus
          aria-label={t("action.search")}
          placeholder={t("find.placeholder")}
          value={o.q}
          onChange={(e) => setO({ ...o, q: e.target.value })}
          onKeyDown={(e) => {
            if (e.key === "Enter") find(e.shiftKey ? -1 : 1);
            if (e.key === "Escape") close();
          }}
        />
        <button type="button" className="ofc-tb" aria-label={t("find.previous")} title={t("find.previous")} onClick={() => find(-1)}>
          <ArrowUp size={16} />
        </button>
        <button type="button" className="ofc-tb" aria-label={t("action.next")} title={t("action.next")} onClick={() => find(1)}>
          <ArrowDown size={16} />
        </button>
        <button type="button" className="ofc-tb" aria-label={t("action.close")} title={t("action.close")} onClick={close}>
          <X size={16} />
        </button>
      </div>
      {showReplace ? (
        <div className="sh-find-row">
          <input aria-label={t("find.replaceWith")} placeholder={t("find.replaceWith")} value={rep} onChange={(e) => setRep(e.target.value)} onKeyDown={(e) => e.key === "Escape" && close()} />
          <button type="button" className="btn small outline" disabled={ctl.readOnly} onClick={replaceOne}>
            {t("find.replace")}
          </button>
          <button type="button" className="btn small outline" disabled={ctl.readOnly} onClick={replaceAll}>
            {t("find.replaceAll")}
          </button>
        </div>
      ) : (
        !ctl.readOnly && (
          <button type="button" className="btn text small" onClick={() => setShowReplace(true)}>
            {t("find.showReplace")}
          </button>
        )
      )}
      <div className="sh-find-opts">
        <label>
          <input type="checkbox" checked={o.caseSensitive} onChange={(e) => setO({ ...o, caseSensitive: e.target.checked })} /> {t("find.matchCase")}
        </label>
        <label>
          <input type="checkbox" checked={o.whole} onChange={(e) => setO({ ...o, whole: e.target.checked })} /> {t("find.wholeCell")}
        </label>
        <label>
          <input type="checkbox" checked={o.formulas} onChange={(e) => setO({ ...o, formulas: e.target.checked })} /> {t("find.inFormulas")}
        </label>
        <label>
          <input type="checkbox" checked={o.regex} onChange={(e) => setO({ ...o, regex: e.target.checked })} /> {t("find.regex")}
        </label>
        <label>
          <input type="checkbox" checked={o.allSheets} onChange={(e) => setO({ ...o, allSheets: e.target.checked })} /> {t("find.allSheets")}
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

// ---------- Custom number format ----------

export function NumberFormatDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const t = useT();
  const st = ctl.styleOfActive();
  const [nf, setNf] = useState(st.nf ?? "");
  const v = ctl.view;
  const sample = v.value(ctl.sel.active.r, ctl.sel.active.c);
  const preview = formatValue(typeof sample === "number" ? sample : 1234.5678, nf || undefined, ctl.model.fmtLocale);
  const examples = ["#,##0.00", '#,##0.00 "€"', "0.0%", "dd/mm/yyyy", "dddd, d mmmm yyyy", "hh:mm", "[h]:mm:ss", '#,##0;[Red]-#,##0', "0.00E+00", '"Total: "@', "000000"];
  return (
    <Dialog
      title={t("numfmt.title")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => {
              ctl.patchStyle({ nf: nf || undefined });
              onClose();
            }}
          >
            {t("action.apply")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("numfmt.code")}</span>
        <input value={nf} onChange={(e) => setNf(e.target.value)} placeholder="#,##0.00" spellCheck={false} />
      </label>
      <p className="sh-fmt-preview" style={{ color: preview.color }}>
        {t.rich("numfmt.preview", { value: <b>{preview.text}</b> })}
      </p>
      <p className="ofc-hint">{t("numfmt.hint")}</p>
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

// ---------- Conditional formatting ----------

const COND_KINDS = ["gt", "gte", "lt", "lte", "eq", "neq", "between", "contains", "notContains", "starts", "ends", "textEq", "blank", "notBlank", "duplicate", "formula", "scale"] as const;

/** Label of a rule kind, translated when called (not frozen at load). */
const condLabel = (k: string) => tr(`cond.${k}` as SheetsDialogsKey);

function ruleSummary(rule: CondRule): string {
  switch (rule.type) {
    case "cell":
      return rule.op === "between" ? tr("cond.summaryBetween", { rule: condLabel(rule.op), a: rule.a, b: rule.b ?? "" }) : tr("cond.summary", { rule: condLabel(rule.op), value: rule.a });
    case "text":
      return tr("cond.summaryText", { rule: condLabel(rule.op === "eq" ? "textEq" : rule.op), value: rule.a });
    case "formula":
      return tr("cond.summary", { rule: condLabel("formula"), value: rule.f });
    default:
      return condLabel(rule.type);
  }
}

export function CondFormatPanel({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const t = useT();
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
    <aside className="sh-panel" aria-label={t("cond.title")}>
      <header>
        <h2>{t("cond.title")}</h2>
        <button type="button" className="btn text small" onClick={onClose}>
          {t("action.close")}
        </button>
      </header>
      <div className="sh-panel-body">
        {editing && v.condFormats.get(editing) ? (
          <CondEditor ctl={ctl} id={editing} onDone={() => setEditing(null)} />
        ) : (
          <>
            {list.length === 0 && <p className="ofc-hint">{t("cond.empty")}</p>}
            {list.map(([id, cf]) => {
              const rect = v.rectOf(cf.range);
              return (
                <div key={id} className="sh-rule" role="button" tabIndex={0} onClick={() => setEditing(id)} onKeyDown={(e) => e.key === "Enter" && setEditing(id)}>
                  <span className="sh-rule-swatch" style={{ background: cf.rule.type === "scale" ? `linear-gradient(90deg, ${cf.rule.min}, ${cf.rule.max})` : cf.style.bg ?? "#fff", color: cf.style.fc, fontWeight: cf.style.b ? 700 : 400 }}>
                    123
                  </span>
                  <span className="sh-rule-text">
                    <b>{ruleSummary(cf.rule)}</b>
                    <small>{rect ? rangeName(rect) : t("cond.rangeDeleted")}</small>
                  </span>
                  <button
                    type="button"
                    className="ofc-tb"
                    aria-label={t("cond.deleteRule")}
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
                <Plus size={16} /> {t("cond.addRule")}
              </button>
            )}
          </>
        )}
      </div>
    </aside>
  );
}

function CondEditor({ ctl, id, onDone }: { ctl: SheetController; id: string; onDone: () => void }) {
  const t = useT();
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
    if (!pr) return ctl.notify(t("range.invalid"));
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
        <span>{t("cond.applyTo")}</span>
        <input value={rangeText} onChange={(e) => setRangeText(e.target.value)} onBlur={applyRange} onKeyDown={(e) => e.key === "Enter" && applyRange()} />
      </label>
      <label className="field">
        <span>{t("cond.formatIf")}</span>
        <select value={kind} onChange={(e) => setKind(e.target.value)}>
          {COND_KINDS.map((k) => (
            <option key={k} value={k}>
              {t(`cond.${k}`)}
            </option>
          ))}
        </select>
      </label>
      {cf.rule.type === "cell" && (
        <div className="sh-inline">
          <input aria-label={t("field.value")} defaultValue={cf.rule.a} onBlur={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "cell" }>), a: e.target.value } })} />
          {cf.rule.op === "between" && <input aria-label={t("cond.secondValue")} defaultValue={cf.rule.b} onBlur={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "cell" }>), b: e.target.value } })} />}
        </div>
      )}
      {cf.rule.type === "text" && <input aria-label={t("cond.text")} defaultValue={cf.rule.a} onBlur={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "text" }>), a: e.target.value } })} />}
      {cf.rule.type === "formula" && (
        <>
          <input
            aria-label={t("cond.formulaLabel")}
            defaultValue={model.displayFormula(cf.rule.f.startsWith("=") ? cf.rule.f : "=" + cf.rule.f)}
            onBlur={(e) => {
              const f = e.target.value.startsWith("=") ? e.target.value : "=" + e.target.value;
              save({ rule: { type: "formula", f: toCanonical(f, model.formulaLocale) } });
            }}
          />
          <p className="ofc-hint">{t("cond.formulaHint", { example: "=$C2>100" })}</p>
        </>
      )}
      {cf.rule.type === "scale" ? (
        <div className="sh-inline">
          <label>
            {t("cond.min")} <input type="color" value={cf.rule.min} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), min: e.target.value } })} />
          </label>
          <label>
            {t("cond.mid")} <input type="checkbox" checked={!!cf.rule.mid} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), mid: e.target.checked ? "#ffd666" : undefined } })} />
            {cf.rule.mid && <input type="color" value={cf.rule.mid} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), mid: e.target.value } })} />}
          </label>
          <label>
            {t("cond.max")} <input type="color" value={cf.rule.max} onChange={(e) => save({ rule: { ...(cf.rule as Extract<CondRule, { type: "scale" }>), max: e.target.value } })} />
          </label>
        </div>
      ) : (
        <div className="field">
          <span>{t("cond.style")}</span>
          <div className="sh-inline">
            <button type="button" className={"ofc-tb" + (style.b ? " on" : "")} aria-label={t("cond.bold")} onClick={() => setStyle({ b: !style.b })}>
              <b>{t("cond.boldGlyph")}</b>
            </button>
            <button type="button" className={"ofc-tb" + (style.i ? " on" : "")} aria-label={t("cond.italic")} onClick={() => setStyle({ i: !style.i })}>
              <i>{t("cond.italicGlyph")}</i>
            </button>
            <button type="button" className={"ofc-tb" + (style.st ? " on" : "")} aria-label={t("cond.strike")} onClick={() => setStyle({ st: !style.st })}>
              <s>{t("cond.strikeGlyph")}</s>
            </button>
            <label>
              {t("cond.textColor")} <input type="color" value={style.fc ?? "#000000"} onChange={(e) => setStyle({ fc: e.target.value })} />
            </label>
            <label>
              {t("cond.fill")} <input type="color" value={style.bg ?? "#ffffff"} onChange={(e) => setStyle({ bg: e.target.value })} />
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
          {t("action.done")}
        </button>
        <button
          type="button"
          className="btn text small danger"
          onClick={() => {
            model.putObject(ctl.sheetId, "condFormats", id, null);
            onDone();
          }}
        >
          {t("cond.deleteRule")}
        </button>
      </div>
    </div>
  );
}

// ---------- Data validation ----------

export function ValidationDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const t = useT();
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
    if (!pr) return ctl.notify(t("range.invalid"));
    const rect: Rect = { r1: pr.r1, c1: pr.c1, r2: Math.min(pr.r2, v.rowCount - 1), c2: Math.min(pr.c2, v.colCount - 1) };
    let rule: ValidationRule;
    if (type === "list") rule = { type: "list", values: items.split(/\n|;/).map((x) => x.trim()).filter(Boolean), strict };
    else if (type === "listRange") {
      const sr = parseRange(source);
      const sv = sr?.sheet ? model.sheetByName(sr.sheet) : v;
      if (!sr || !sv) return ctl.notify(t("val.badListRange"));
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
      title={t("val.title")}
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
              {t("val.removeRule")}
            </button>
          )}
          <button type="button" className="btn outline" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" onClick={save}>
            {t("action.save")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("range.label")}</span>
        <input value={rangeText} onChange={(e) => setRangeText(e.target.value)} />
      </label>
      <label className="field">
        <span>{t("val.criteria")}</span>
        <select value={type} onChange={(e) => setType(e.target.value as typeof type)}>
          <option value="list">{t("val.list")}</option>
          <option value="listRange">{t("val.listRange")}</option>
          <option value="checkbox">{t("val.checkbox")}</option>
          <option value="number">{t("val.number")}</option>
          <option value="textLength">{t("val.textLength")}</option>
        </select>
      </label>
      {type === "list" && (
        <label className="field">
          <span>{t("val.items")}</span>
          <textarea rows={5} value={items} onChange={(e) => setItems(e.target.value)} placeholder={t("val.itemsPlaceholder")} />
        </label>
      )}
      {type === "listRange" && (
        <label className="field">
          <span>{t("val.source")}</span>
          <input value={source} onChange={(e) => setSource(e.target.value)} placeholder={t("val.sourcePlaceholder")} />
        </label>
      )}
      {type === "number" && (
        <div className="sh-inline">
          <select aria-label={t("val.condition")} value={numOp} onChange={(e) => setNumOp(e.target.value as typeof numOp)}>
            <option value="between">{t("val.op.between")}</option>
            <option value="gt">{t("val.op.gt")}</option>
            <option value="gte">{t("val.op.gte")}</option>
            <option value="lt">{t("val.op.lt")}</option>
            <option value="lte">{t("val.op.lte")}</option>
            <option value="eq">{t("val.op.eq")}</option>
          </select>
          <input aria-label={t("field.value")} value={a} onChange={(e) => setA(e.target.value)} />
          {numOp === "between" && <input aria-label={t("val.maxValue")} value={b} onChange={(e) => setB(e.target.value)} />}
        </div>
      )}
      {type === "textLength" && (
        <label className="field">
          <span>{t("val.maxChars")}</span>
          <input type="number" min={1} value={max} onChange={(e) => setMax(e.target.value)} />
        </label>
      )}
      {type !== "checkbox" && (
        <>
          <label className="sh-check">
            <input type="checkbox" checked={strict} onChange={(e) => setStrict(e.target.checked)} /> {t("val.strict")}
          </label>
          <label className="field">
            <span>{t("val.help")}</span>
            <input value={help} onChange={(e) => setHelp(e.target.value)} />
          </label>
        </>
      )}
    </Dialog>
  );
}

// ---------- Sort range ----------

export function SortDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const t = useT();
  const v = ctl.view;
  const initial = ctl.range.r1 === ctl.range.r2 ? currentRegion(ctl) : ctl.range;
  const [header, setHeader] = useState(typeof v.value(initial.r1, initial.c1) === "string" && typeof v.value(initial.r1 + 1, initial.c1) !== "string");
  const [keys, setKeys] = useState<{ c: number; dir: 1 | -1 }[]>([{ c: ctl.sel.active.c >= initial.c1 && ctl.sel.active.c <= initial.c2 ? ctl.sel.active.c : initial.c1, dir: 1 }]);
  const cols: number[] = [];
  for (let c = initial.c1; c <= initial.c2; c++) cols.push(c);
  const label = (c: number) => (header && v.display(initial.r1, c).text) || t("sort.columnName", { col: colName(c) });
  return (
    <Dialog
      title={t("sort.title", { range: rangeName(initial) })}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => {
              ctl.model.sortRange(ctl.sheetId, initial, keys, header);
              onClose();
            }}
          >
            {t("sort.sort")}
          </button>
        </>
      }
    >
      <label className="sh-check">
        <input type="checkbox" checked={header} onChange={(e) => setHeader(e.target.checked)} /> {t("sort.header")}
      </label>
      {keys.map((k, i) => (
        <div key={i} className="sh-inline sh-sort-row">
          <span>{i === 0 ? t("sort.by") : t("sort.thenBy")}</span>
          <select aria-label={t("sort.column")} value={k.c} onChange={(e) => setKeys(keys.map((x, j) => (j === i ? { ...x, c: Number(e.target.value) } : x)))}>
            {cols.map((c) => (
              <option key={c} value={c}>
                {label(c)}
              </option>
            ))}
          </select>
          <select aria-label={t("sort.order")} value={k.dir} onChange={(e) => setKeys(keys.map((x, j) => (j === i ? { ...x, dir: Number(e.target.value) as 1 | -1 } : x)))}>
            <option value={1}>A → Z</option>
            <option value={-1}>Z → A</option>
          </select>
          {i > 0 && (
            <button type="button" className="ofc-tb" aria-label={t("action.remove")} onClick={() => setKeys(keys.filter((_, j) => j !== i))}>
              <X size={15} />
            </button>
          )}
        </div>
      ))}
      {keys.length < 4 && (
        <button type="button" className="btn text small" onClick={() => setKeys([...keys, { c: cols[0], dir: 1 }])}>
          <Plus size={15} /> {t("sort.addColumn")}
        </button>
      )}
    </Dialog>
  );
}

// ---------- Named ranges ----------

export function NamesDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const t = useT();
  const model = ctl.model;
  const [name, setName] = useState("");
  const [ref, setRef] = useState(`${quoteSheet(ctl.view.name)}!${rangeName(ctl.range)}`);
  const [, force] = useState(0);
  const names = [...model.names.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  const add = () => {
    const n = name.trim();
    if (!/^[A-Za-z_ÁÉÍÓÚÜÑáéíóúüñ][\w.ÁÉÍÓÚÜÑáéíóúüñ]*$/.test(n) || /^[A-Za-z]{1,3}\d+$/.test(n)) return ctl.notify(t("names.badName"));
    const pr = parseRange(ref);
    if (!pr) return ctl.notify(t("range.invalid"));
    const sheet = pr.sheet ?? ctl.view.name;
    const abs = `${quoteSheet(sheet)}!${rangeName(pr).replace(/([A-Z]+)(\d+)/g, "$$$1$$$2")}`;
    model.defineName(n, abs);
    setName("");
    force((x) => x + 1);
  };
  return (
    <Dialog title={t("names.title")} onClose={onClose} width={520}>
      {names.length === 0 && <p className="ofc-hint">{t("names.empty", { example: `=${displayName("SUM", model.lang)}(${t("names.exampleName")})` })}</p>}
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
                aria-label={t("names.delete", { name: n })}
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
          <input aria-label={t("word.name")} placeholder={t("word.name")} value={name} onChange={(e) => setName(e.target.value)} />
          <input aria-label={t("range.label")} value={ref} onChange={(e) => setRef(e.target.value)} />
          <button type="button" className="btn primary small" onClick={add}>
            {t("action.add")}
          </button>
        </div>
      )}
    </Dialog>
  );
}

// ---------- Locale settings ----------

export function LocaleDialog({ ctl, onClose }: { ctl: SheetController; onClose: () => void }) {
  const t = useT();
  const model = ctl.model;
  const [lang, setLang] = useState(model.lang);
  const [decimal, setDecimal] = useState(model.decimal);
  return (
    <Dialog
      title={t("locale.title")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            {t("action.cancel")}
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
            {t("action.save")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("locale.lang")}</span>
        <select value={lang} onChange={(e) => setLang(e.target.value as "es" | "en")}>
          <option value="es">{t("locale.es")}</option>
          <option value="en">{t("locale.en")}</option>
        </select>
      </label>
      <label className="field">
        <span>{t("locale.decimal")}</span>
        <select value={decimal} onChange={(e) => setDecimal(e.target.value as "." | ",")}>
          <option value=",">{t("locale.comma")}</option>
          <option value=".">{t("locale.point")}</option>
        </select>
      </label>
      <p className="ofc-hint">{t("locale.hint")}</p>
    </Dialog>
  );
}

// ---------- Functions list ----------

export function FunctionsDialog({ ctl, onClose, onInsert }: { ctl: SheetController; onClose: () => void; onInsert: (fn: string) => void }) {
  const t = useT();
  const [q, setQ] = useState("");
  const [cat, setCat] = useState("");
  const lang = ctl.model.lang;
  const fns = useMemo(() => allFunctions(), []);
  const fold = (s: string) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
  const shown = fns
    .filter((f) => (!cat || f.cat === cat) && (!q || fold(f.name + " " + f.es + " " + f.desc).includes(fold(q))))
    .sort((a, b) => displayName(a.name, lang).localeCompare(displayName(b.name, lang)));
  return (
    <Dialog title={t("fn.title", { count: fns.length })} onClose={onClose} width={640}>
      <div className="sh-inline">
        <input aria-label={t("fn.search")} placeholder={t("fn.placeholder")} value={q} onChange={(e) => setQ(e.target.value)} autoFocus />
        <select aria-label={t("fn.category")} value={cat} onChange={(e) => setCat(e.target.value)}>
          <option value="">{t("fn.all")}</option>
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
              {lang === "es" && f.es !== f.name && <small>{t("fn.inEnglish", { name: f.name })}</small>}
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

// ---------- Shortcuts ----------

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  const rows: [string, string][] = [
    ["Ctrl+C / Ctrl+X / Ctrl+V", t("keys.copyCutPaste")],
    ["Ctrl+Shift+V", t("keys.pasteValues")],
    ["Ctrl+Z / Ctrl+Y", t("keys.undoRedo")],
    ["Ctrl+B / Ctrl+I / Ctrl+U", t("keys.formatting")],
    ["Ctrl+F / Ctrl+H", t("keys.find")],
    ["Ctrl+D / Ctrl+R", t("keys.fill")],
    ["Ctrl+Enter", t("keys.fillSelection")],
    ["Alt+Enter", t("keys.newline")],
    ["F2 / Enter", t("keys.edit")],
    ["Ctrl+Arrow", t("keys.edge")],
    ["Shift+Arrow", t("keys.extend")],
    ["Ctrl+Space / Shift+Space", t("keys.selectColRow")],
    ["Ctrl+A", t("keys.selectAll")],
    ["Ctrl+; / Ctrl+Shift+;", t("keys.dateTime")],
    ["Alt+=", t("keys.autoSum")],
    ["Ctrl+Shift+4 / Ctrl+Shift+5", t("keys.currencyPercent")],
    ["Ctrl+\\", t("keys.clearFormat")],
    ["Ctrl+Alt+M", t("keys.comment")],
    ["Ctrl+P", t("keys.print")],
  ];
  return (
    <Dialog title={t("keys.title")} onClose={onClose} width={560}>
      <table className="sh-keys">
        <tbody>
          {rows.map(([k, d]) => (
            <tr key={k}>
              <td>
                <kbd>{kbd(k)}</kbd>
              </td>
              <td>{d}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Dialog>
  );
}

// ---------- Row/column size ----------

export function SizeDialog({ ctl, axis, onClose }: { ctl: SheetController; axis: "row" | "col"; onClose: () => void }) {
  const t = useT();
  const v = ctl.view;
  const idx = axis === "row" ? ctl.selectedRows() : ctl.selectedCols();
  const cur = axis === "row" ? v.rowHeight(idx[0]) : v.colWidth(idx[0]);
  const [val, setVal] = useState(String(Math.round(cur)));
  return (
    <Dialog
      title={axis === "row" ? t("size.rowHeight") : t("size.colWidth")}
      onClose={onClose}
      width={360}
      footer={
        <>
          <button type="button" className="btn outline" onClick={onClose}>
            {t("action.cancel")}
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
            {t("dialog.ok")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("size.pixels")}</span>
        <input type="number" min={4} max={2000} value={val} onChange={(e) => setVal(e.target.value)} />
      </label>
    </Dialog>
  );
}

// ---------- List dropdown ----------

export function ListPopup({ ctl, r, c, at, onClose }: { ctl: SheetController; r: number; c: number; at: { x: number; y: number }; onClose: () => void }) {
  const t = useT();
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
    <Floating at={at} onClose={onClose} label={t("list.pick")}>
      <div className="sh-listpop">
        {opts.length > 8 && <input autoFocus aria-label={t("list.filter")} placeholder={t("action.search")} value={q} onChange={(e) => setQ(e.target.value)} />}
        <ul role="listbox" aria-label={t("list.allowed")}>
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
                {t("list.clear")}
              </button>
            </li>
          )}
        </ul>
      </div>
    </Floating>
  );
}

// ---------- Column filter ----------

export function FilterPopup({ ctl, c, at, onClose }: { ctl: SheetController; c: number; at: { x: number; y: number }; onClose: () => void }) {
  const t = useT();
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
      const text = v.display(r, c).text;
      set.set(text, (set.get(text) ?? 0) + 1);
    }
    return [...set.keys()].sort((a, b) => a.localeCompare(b, getLocale(), { numeric: true }));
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
    <Floating at={at} onClose={onClose} label={t("filter.label")}>
      <div className="sh-filterpop">
        <button type="button" className="btn text small" disabled={ctl.readOnly} onClick={() => sort(1)}>
          {t("filter.sortAsc")}
        </button>
        <button type="button" className="btn text small" disabled={ctl.readOnly} onClick={() => sort(-1)}>
          {t("filter.sortDesc")}
        </button>
        <label className="field">
          <span>{t("filter.byCondition")}</span>
          <select value={cond} onChange={(e) => setCond(e.target.value)}>
            <option value="">{t("filter.none")}</option>
            <option value="gt">{t("cond.gt")}</option>
            <option value="lt">{t("cond.lt")}</option>
            <option value="eq">{t("cond.eq")}</option>
            <option value="neq">{t("cond.neq")}</option>
            <option value="contains">{t("cond.contains")}</option>
            <option value="notContains">{t("cond.notContains")}</option>
            <option value="blank">{t("cond.blank")}</option>
            <option value="notBlank">{t("cond.notBlank")}</option>
          </select>
          {cond && cond !== "blank" && cond !== "notBlank" && <input aria-label={t("filter.condValue")} value={condV} onChange={(e) => setCondV(e.target.value)} />}
        </label>
        <span className="sh-filter-head">{t("filter.byValues")}</span>
        <div className="sh-inline">
          <button type="button" className="btn text small" onClick={() => setHidden(new Set())}>
            {t("keys.selectAll")}
          </button>
          <button type="button" className="btn text small" onClick={() => setHidden(new Set(values))}>
            {t("list.clear")}
          </button>
        </div>
        <input aria-label={t("filter.searchValues")} placeholder={t("action.search")} value={q} onChange={(e) => setQ(e.target.value)} />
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
                {x === "" ? t("filter.blanks") : x}
              </label>
            </li>
          ))}
        </ul>
        <div className="sh-inline sh-filter-actions">
          <button type="button" className="btn outline small" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary small" onClick={apply}>
            {t("dialog.ok")}
          </button>
        </div>
      </div>
    </Floating>
  );
}

