// Órdenes del editor (las usan la barra de herramientas, los menús, el menú contextual y los atajos).

import { getFunction, displayName, rangeName, todaySerial, nowSerial, PRESET_FORMATS, adjustDecimals } from "../engine";
import type { ChartSpec, ChartType, Rect, Style } from "../model/types";
import { newId, type CellEntry } from "../model/workbook";
import { parseInput } from "../model/input";
import type { SheetController } from "./controller";

export type DialogKind =
  | { t: "find"; replace?: boolean }
  | { t: "numfmt" }
  | { t: "cond" }
  | { t: "validation"; preset?: "list" }
  | { t: "sort" }
  | { t: "names" }
  | { t: "chart"; id: string }
  | { t: "ai"; mode: "formula" | "analyze" | "fill" }
  | { t: "locale" }
  | { t: "functions" }
  | { t: "shortcuts" }
  | { t: "rowSize"; axis: "row" | "col" };

export interface UiHooks {
  openDialog: (d: DialogKind) => void;
  toast: (msg: string) => void;
  startComment: () => void;
}

export type Commands = ReturnType<typeof makeCommands>;

/** Región contigua con datos alrededor de una celda (como Ctrl+A en una tabla). */
export function currentRegion(ctl: SheetController, at = ctl.sel.active): Rect {
  const v = ctl.view;
  const filled = (r: number, c: number) => r >= 0 && c >= 0 && r < v.rowCount && c < v.colCount && v.value(r, c) !== null && v.value(r, c) !== "";
  let rect = { r1: at.r, c1: at.c, r2: at.r, c2: at.c };
  for (let changed = true, guard = 0; changed && guard < 200; guard++) {
    changed = false;
    const tryExpand = (n: Rect) => {
      rect = n;
      changed = true;
    };
    // Fila de encima / debajo, columna izquierda / derecha con algún dato junto al rango.
    const rowHas = (r: number) => {
      for (let c = Math.max(0, rect.c1 - 1); c <= Math.min(v.colCount - 1, rect.c2 + 1); c++) if (filled(r, c)) return true;
      return false;
    };
    const colHas = (c: number) => {
      for (let r = Math.max(0, rect.r1 - 1); r <= Math.min(v.rowCount - 1, rect.r2 + 1); r++) if (filled(r, c)) return true;
      return false;
    };
    if (rect.r1 > 0 && rowHas(rect.r1 - 1)) tryExpand({ ...rect, r1: rect.r1 - 1 });
    if (rect.r2 < v.rowCount - 1 && rowHas(rect.r2 + 1)) tryExpand({ ...rect, r2: rect.r2 + 1 });
    if (rect.c1 > 0 && colHas(rect.c1 - 1)) tryExpand({ ...rect, c1: rect.c1 - 1 });
    if (rect.c2 < v.colCount - 1 && colHas(rect.c2 + 1)) tryExpand({ ...rect, c2: rect.c2 + 1 });
    if (rect.r2 - rect.r1 > 200000) break;
  }
  return rect;
}

export function makeCommands(ctl: SheetController, ui: UiHooks) {
  const model = ctl.model;
  const sid = () => ctl.sheetId;
  const guard = (fn: () => void) => () => {
    if (ctl.readOnly) return;
    ctl.commitEdit();
    fn();
  };

  const rowsSel = () => {
    const rows = ctl.selectedRows();
    return { at: rows[0], count: rows[rows.length - 1] - rows[0] + 1 };
  };
  const colsSel = () => {
    const cols = ctl.selectedCols();
    return { at: cols[0], count: cols[cols.length - 1] - cols[0] + 1 };
  };

  const setFormat = (nf: string | undefined) => ctl.patchStyle({ nf });

  const sortSelection = (dir: 1 | -1, wholeSheet: boolean) => {
    const v = ctl.view;
    const c = ctl.sel.active.c;
    let rect: Rect;
    let header = false;
    if (wholeSheet) {
      const used = v.usedBounds();
      rect = { r1: v.frozenRows, c1: 0, r2: Math.max(0, used.rows - 1), c2: Math.max(0, used.cols - 1) };
    } else {
      rect = ctl.range;
      if (rect.r1 === rect.r2) {
        rect = currentRegion(ctl);
        header = typeof v.value(rect.r1, c) === "string" && typeof v.value(rect.r1 + 1, c) !== "string";
      }
    }
    model.sortRange(sid(), rect, [{ c, dir }], header);
  };

  const autoSum = (fn = "SUM") => {
    const v = ctl.view;
    const { r, c } = ctl.sel.active;
    const rect = ctl.range;
    const name = displayName(fn, model.lang);
    if (rect.r2 > rect.r1 || rect.c2 > rect.c1) {
      // Rango seleccionado: total debajo de cada columna.
      const entries: CellEntry[] = [];
      const below = rect.r2 + 1;
      for (let cc = rect.c1; cc <= rect.c2; cc++) entries.push({ r: below, c: cc, raw: `=${fn}(${rangeName({ r1: rect.r1, c1: cc, r2: rect.r2, c2: cc })})` });
      model.setCells(sid(), entries);
      return;
    }
    // Números justo encima (o a la izquierda).
    let top = r - 1;
    while (top >= 0 && typeof v.value(top, c) === "number") top--;
    if (top < r - 1) {
      ctl.startEdit({ text: `=${name}(${rangeName({ r1: top + 1, c1: c, r2: r - 1, c2: c })})`, mode: "edit" });
      return;
    }
    let left = c - 1;
    while (left >= 0 && typeof v.value(r, left) === "number") left--;
    if (left < c - 1) {
      ctl.startEdit({ text: `=${name}(${rangeName({ r1: r, c1: left + 1, r2: r, c2: c - 1 })})`, mode: "edit" });
      return;
    }
    ctl.startEdit({ text: `=${name}(`, mode: "enter" });
  };

  const insertChart = (type: ChartType = "column") => {
    const v = ctl.view;
    let rect = ctl.range;
    if (rect.r1 === rect.r2 && rect.c1 === rect.c2) rect = currentRegion(ctl);
    const used = v.usedBounds();
    rect = { ...rect, r2: Math.min(rect.r2, Math.max(rect.r1, used.rows - 1)), c2: Math.min(rect.c2, Math.max(rect.c1, used.cols - 1)) };
    const ac = Math.min(v.colCount - 1, rect.c2 + 2);
    const spec: ChartSpec = {
      type,
      range: { ...v.idRange(rect), s: v.id },
      headers: typeof v.value(rect.r1, rect.c2) === "string" || typeof v.value(rect.r1, rect.c1) === "string",
      legend: true,
      anchor: { r: v.rowIds[rect.r1], c: v.colIds[ac], dx: 0, dy: 0 },
      w: 480,
      h: 300,
      title: "",
    };
    const id = newId();
    model.putObject(sid(), "charts", id, spec);
    ui.openDialog({ t: "chart", id });
  };

  const toggleFilter = () => {
    const v = ctl.view;
    if (v.filter) {
      model.setFilter(sid(), null);
      return;
    }
    let rect = ctl.range;
    if (rect.r1 === rect.r2) rect = currentRegion(ctl);
    if (rect.r2 >= v.rowCount - 1) rect = { ...rect, r2: Math.max(rect.r1 + 1, v.usedBounds().rows - 1) };
    model.setFilter(sid(), rect);
  };

  const insertCheckbox = () => {
    const v = ctl.view;
    model.tx(() => {
      for (const rect of ctl.sel.ranges) {
        model.putObject(sid(), "validations", null, { range: v.idRange(rect), rule: { type: "checkbox" } });
        const entries: CellEntry[] = [];
        for (let r = rect.r1; r <= Math.min(rect.r2, rect.r1 + 5000); r++)
          for (let c = rect.c1; c <= rect.c2; c++) {
            const raw = v.raw(r, c);
            if (raw === undefined || typeof raw !== "boolean") entries.push({ r, c, raw: false });
          }
        model.setCells(sid(), entries, { noTx: true });
      }
    });
  };

  const removeValidation = () => {
    const v = ctl.view;
    model.tx(() => {
      for (const [id, val] of [...v.validations.entries()]) {
        const r = v.rectOf(val.range);
        if (r && ctl.sel.ranges.some((s) => s.r1 <= r.r2 && s.r2 >= r.r1 && s.c1 <= r.c2 && s.c2 >= r.c1)) v.validations.delete(id);
      }
    });
  };

  const copyToSystem = async (cut: boolean) => {
    const data = ctl.copy(cut);
    if (!data) return;
    try {
      if ("ClipboardItem" in window) {
        await navigator.clipboard.write([new ClipboardItem({ "text/plain": new Blob([data.text], { type: "text/plain" }), "text/html": new Blob([data.html], { type: "text/html" }) })]);
      } else await navigator.clipboard.writeText(data.text);
    } catch {
      ui.toast("Usa Ctrl+C / Ctrl+X para copiar con el teclado");
    }
  };

  const pasteFromSystem = async (valuesOnly: boolean) => {
    try {
      let html: string | undefined;
      let text = "";
      if (navigator.clipboard.read) {
        const items = await navigator.clipboard.read();
        for (const it of items) {
          if (it.types.includes("text/html")) html = await (await it.getType("text/html")).text();
          if (it.types.includes("text/plain")) text = await (await it.getType("text/plain")).text();
        }
      } else text = await navigator.clipboard.readText();
      ctl.paste({ html, text }, valuesOnly);
    } catch {
      ui.toast("El navegador no deja leer el portapapeles desde el menú: usa Ctrl+V");
    }
  };

  const style = (patch: Partial<Style>) => guard(() => ctl.patchStyle(patch))();

  return {
    undo: guard(() => model.undoLast()),
    redo: guard(() => model.redoLast()),
    cut: () => void copyToSystem(!ctl.readOnly),
    copy: () => void copyToSystem(false),
    paste: guard(() => void pasteFromSystem(false)),
    pasteValues: guard(() => void pasteFromSystem(true)),
    clearValues: guard(() => ctl.clearSelection("values")),
    clearFormats: guard(() => ctl.clearSelection("formats")),
    clearAll: guard(() => ctl.clearSelection("all")),
    selectAll: () => ctl.selectAll(),

    insertRowsAbove: guard(() => {
      const { at, count } = rowsSel();
      model.insertRows(sid(), at, count);
    }),
    insertRowsBelow: guard(() => {
      const { at, count } = rowsSel();
      model.insertRows(sid(), at + count, count);
    }),
    deleteRows: guard(() => {
      const { at, count } = rowsSel();
      model.deleteRows(sid(), at, count);
      ctl.select({ r: Math.min(at, ctl.view.rowCount - 1), c: ctl.sel.active.c });
    }),
    insertColsLeft: guard(() => {
      const { at, count } = colsSel();
      model.insertCols(sid(), at, count);
    }),
    insertColsRight: guard(() => {
      const { at, count } = colsSel();
      model.insertCols(sid(), at + count, count);
    }),
    deleteCols: guard(() => {
      const { at, count } = colsSel();
      model.deleteCols(sid(), at, count);
      ctl.select({ r: ctl.sel.active.r, c: Math.min(at, ctl.view.colCount - 1) });
    }),
    hideRows: guard(() => model.setHidden(sid(), "row", ctl.selectedRows(), true)),
    hideCols: guard(() => model.setHidden(sid(), "col", ctl.selectedCols(), true)),
    unhideRows: guard(() => {
      const rows = ctl.selectedRows();
      const all: number[] = [];
      for (let r = Math.max(0, rows[0] - 1); r <= rows[rows.length - 1] + 1; r++) all.push(r);
      model.setHidden(sid(), "row", all, false);
    }),
    unhideCols: guard(() => {
      const cols = ctl.selectedCols();
      const all: number[] = [];
      for (let c = Math.max(0, cols[0] - 1); c <= cols[cols.length - 1] + 1; c++) all.push(c);
      model.setHidden(sid(), "col", all, false);
    }),
    freezeRows: (n: number) => guard(() => model.setFrozen(sid(), n, undefined))(),
    freezeCols: (n: number) => guard(() => model.setFrozen(sid(), undefined, n))(),
    freezeToSelection: guard(() => model.setFrozen(sid(), ctl.sel.active.r, ctl.sel.active.c)),
    merge: (mode: "all" | "rows" | "cols") => guard(() => model.merge(sid(), ctl.range, mode))(),
    unmerge: guard(() => model.unmerge(sid(), ctl.range)),
    sortAsc: guard(() => sortSelection(1, false)),
    sortDesc: guard(() => sortSelection(-1, false)),
    sortSheetAsc: guard(() => sortSelection(1, true)),
    sortSheetDesc: guard(() => sortSelection(-1, true)),
    toggleFilter: guard(toggleFilter),
    insertCheckbox: guard(insertCheckbox),
    removeValidation: guard(removeValidation),
    insertChart: (t?: ChartType) => guard(() => insertChart(t))(),
    autoSum: (fn?: string) => guard(() => autoSum(fn))(),
    insertFunction: (fn: string) =>
      guard(() => {
        const name = getFunction(fn) ? displayName(fn, model.lang) : fn;
        ctl.startEdit({ text: `=${name}(`, mode: "enter" });
      })(),

    // Formato
    bold: guard(() => ctl.toggleStyle("b")),
    italic: guard(() => ctl.toggleStyle("i")),
    underline: guard(() => ctl.toggleStyle("u")),
    strike: guard(() => ctl.toggleStyle("st")),
    style,
    align: (ha: Style["ha"]) => style({ ha }),
    valign: (va: Style["va"]) => style({ va }),
    wrap: (w: Style["wrap"]) => style({ wrap: w }),
    format: (nf: string | undefined) => guard(() => setFormat(nf))(),
    currency: guard(() => setFormat(PRESET_FORMATS.currency)),
    percent: guard(() => setFormat(PRESET_FORMATS.percent)),
    decimals: (delta: number) =>
      guard(() => {
        const st = ctl.styleOfActive();
        const val = ctl.view.value(ctl.sel.active.r, ctl.sel.active.c);
        ctl.patchStyle({ nf: adjustDecimals(st.nf, delta, typeof val === "number" ? val : 0) });
      })(),
    insertToday: guard(() => {
      const { r, c } = ctl.sel.active;
      model.setCells(sid(), [{ r, c, raw: todaySerial(), style: { ...(ctl.view.ownStyle(r, c) ?? {}), nf: "dd/mm/yyyy" } }]);
    }),
    insertNow: guard(() => {
      const { r, c } = ctl.sel.active;
      model.setCells(sid(), [{ r, c, raw: Math.round((nowSerial() % 1) * 86400) / 86400, style: { ...(ctl.view.ownStyle(r, c) ?? {}), nf: "hh:mm" } }]);
    }),
    fillDown: guard(() => ctl.fillDownRight("down")),
    fillRight: guard(() => ctl.fillDownRight("right")),
    trimSpaces: guard(() => {
      const v = ctl.view;
      const entries: CellEntry[] = [];
      for (const rect of ctl.sel.ranges) {
        const used = v.usedBounds();
        for (let r = rect.r1; r <= Math.min(rect.r2, used.rows - 1); r++)
          for (let c = rect.c1; c <= Math.min(rect.c2, used.cols - 1); c++) {
            const raw = v.raw(r, c);
            if (typeof raw === "string" && !raw.startsWith("=")) {
              const t = raw.replace(/\s+/g, " ").trim();
              if (t !== raw) entries.push({ r, c, raw: t });
            }
          }
      }
      model.setCells(sid(), entries);
      ui.toast(entries.length ? `Espacios recortados en ${entries.length} celdas` : "No había espacios que recortar");
    }),
    removeDuplicates: guard(() => {
      const v = ctl.view;
      let rect = ctl.range;
      if (rect.r1 === rect.r2) rect = currentRegion(ctl);
      const used = v.usedBounds();
      rect = { ...rect, r2: Math.min(rect.r2, used.rows - 1), c2: Math.min(rect.c2, used.cols - 1) };
      const seen = new Set<string>();
      const keep: number[] = [];
      for (let r = rect.r1; r <= rect.r2; r++) {
        const k = [];
        for (let c = rect.c1; c <= rect.c2; c++) k.push(String(v.value(r, c) ?? "").toLowerCase());
        const key = k.join("\u0001");
        if (!seen.has(key)) {
          seen.add(key);
          keep.push(r);
        }
      }
      const removed = rect.r2 - rect.r1 + 1 - keep.length;
      if (!removed) return ui.toast("No hay filas duplicadas");
      const entries: CellEntry[] = [];
      keep.forEach((src, i) => {
        for (let c = rect.c1; c <= rect.c2; c++) entries.push({ r: rect.r1 + i, c, raw: v.raw(src, c) ?? null, style: v.ownStyle(src, c) ?? null });
      });
      for (let r = rect.r1 + keep.length; r <= rect.r2; r++) for (let c = rect.c1; c <= rect.c2; c++) entries.push({ r, c, raw: null, style: null });
      model.setCells(sid(), entries);
      ui.toast(`${removed} ${removed === 1 ? "fila duplicada eliminada" : "filas duplicadas eliminadas"}`);
    }),
    splitText: (sep: string) =>
      guard(() => {
        const v = ctl.view;
        const rect = ctl.range;
        const used = v.usedBounds();
        const entries: CellEntry[] = [];
        for (let r = rect.r1; r <= Math.min(rect.r2, used.rows - 1); r++) {
          const t = v.display(r, rect.c1).text;
          if (!t) continue;
          const parts = sep === "auto" ? t.split(/[;,\t|]/) : t.split(sep);
          // Cada trozo pasa por la detección de números y fechas.
          parts.forEach((p, i) => entries.push({ r, c: rect.c1 + i, raw: parseInput(p.trim(), model.formulaLocale).raw }));
        }
        model.setCells(sid(), entries);
      })(),
  };
}
