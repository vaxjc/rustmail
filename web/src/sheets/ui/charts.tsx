// Charts (custom SVG): column, bar, line, area, pie and scatter, floating over the grid.

import { useEffect, useRef, useState } from "react";
import { BarChart3, Pencil, Trash2 } from "lucide-react";
import { formatValue, isError, parseRange, quoteSheet, rangeName } from "../engine";
import type { ChartSpec, ChartType } from "../model/types";
import type { WorkbookModel } from "../model/workbook";
import type { SheetController } from "./controller";
import { HEADER_H, type Layout } from "./layout";
import { t as tr, useT, type SheetsKey } from "../i18n";

export const CHART_TYPES: { id: ChartType; labelKey: SheetsKey }[] = [
  { id: "column", labelKey: "chart.column" },
  { id: "bar", labelKey: "chart.bar" },
  { id: "line", labelKey: "chart.line" },
  { id: "area", labelKey: "chart.area" },
  { id: "pie", labelKey: "chart.pie" },
  { id: "scatter", labelKey: "chart.scatter" },
];

export const CHART_COLORS = ["#4285f4", "#ea4335", "#fbbc04", "#34a853", "#ff6d01", "#46bdc6", "#7baaf7", "#f07b72", "#fcd04f", "#71c287"];

export interface ChartData {
  categories: string[];
  /** For scatter: x values. */
  xs: (number | null)[];
  series: { name: string; values: (number | null)[] }[];
  nf?: string;
}

export function chartData(model: WorkbookModel, spec: ChartSpec): ChartData | null {
  const v = model.view(spec.range.s);
  const rect = v?.rectOf(spec.range);
  if (!v || !rect) return null;
  const used = v.usedBounds();
  const r2 = Math.min(rect.r2, Math.max(rect.r1, used.rows - 1));
  const c2 = Math.min(rect.c2, Math.max(rect.c1, used.cols - 1));
  // Matrix [row][column], transposed if the series are in rows.
  let grid: { v: unknown; t: string }[][] = [];
  for (let r = rect.r1; r <= Math.min(r2, rect.r1 + 2000); r++) {
    const row: { v: unknown; t: string }[] = [];
    for (let c = rect.c1; c <= Math.min(c2, rect.c1 + 60); c++) {
      const s = v.style(r, c);
      const d = v.display(r, c, s);
      row.push({ v: d.v, t: d.text });
    }
    grid.push(row);
  }
  if (spec.byRows) grid = grid[0]?.map((_, j) => grid.map((row) => row[j])) ?? [];
  if (!grid.length) return null;
  const nCols = grid[0].length;
  const head = spec.headers ? grid[0] : null;
  const body = spec.headers ? grid.slice(1) : grid;
  const firstIsCat = nCols >= 2 && (spec.type === "scatter" || body.some((row) => typeof row[0].v === "string") || (head !== null && head[0].t !== "" && body.every((row) => typeof row[0].v !== "number")));
  const catCol = firstIsCat || (nCols >= 2 && spec.type === "scatter") ? 0 : -1;
  const num = (x: unknown) => (typeof x === "number" && !isError(x) ? x : null);
  const categories = body.map((row, i) => (catCol >= 0 ? row[0].t : String(i + 1)));
  const xs = body.map((row) => (catCol >= 0 ? num(row[0].v) : null));
  const series: ChartData["series"] = [];
  for (let j = catCol + 1; j < nCols; j++) series.push({ name: (head ? head[j].t : "") || tr("chart.series", { n: series.length + 1 }), values: body.map((row) => num(row[j].v)) });
  const nfR = spec.byRows ? rect.r1 + (catCol + 1) : rect.r1 + (spec.headers ? 1 : 0);
  const nfC = spec.byRows ? rect.c1 + (spec.headers ? 1 : 0) : rect.c1 + catCol + 1;
  return { categories, xs, series, nf: v.style(nfR, nfC).nf };
}

function niceScale(min: number, max: number, ticks = 5) {
  if (min === max) {
    if (min === 0) return { min: 0, max: 1, step: 0.2 };
    min = Math.min(0, min);
    max = Math.max(0, max);
  }
  const span = max - min;
  const raw = span / ticks;
  const mag = Math.pow(10, Math.floor(Math.log10(raw)));
  const norm = raw / mag;
  const step = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10) * mag;
  return { min: Math.floor(min / step) * step, max: Math.ceil(max / step) * step, step };
}

export function ChartSvg({ spec, data, width, height, dark, decimal }: { spec: ChartSpec; data: ChartData | null; width: number; height: number; dark?: boolean; decimal: "." | "," }) {
  const tx = useT();
  const fg = dark ? "#e3e3e3" : "#3c4043";
  const grid = dark ? "#3c4043" : "#e8eaed";
  const colors = spec.colors?.length ? spec.colors : CHART_COLORS;
  const loc = { decimal, lang: "es" as const };
  const fmt = (n: number) => {
    const t = formatValue(n, data?.nf && !/[dmyhs]/i.test(data.nf.replace(/"[^"]*"/g, "")) ? data.nf : undefined, loc).text;
    return t.length > 12 ? formatValue(n, "0.0E+0", loc).text : t;
  };
  const titleH = spec.title ? 28 : 8;
  if (!data || !data.series.length) {
    return (
      <svg width={width} height={height} role="img" aria-label={tx("chart.noDataLabel")}>
        <rect width={width} height={height} fill={dark ? "#202124" : "#fff"} />
        <text x={width / 2} y={height / 2} textAnchor="middle" fill={fg} fontSize="13">
          {tx("chart.noData")}
        </text>
      </svg>
    );
  }
  const showLegend = spec.legend !== false && (data.series.length > 1 || spec.type === "pie");
  const legendH = showLegend ? 26 : 0;
  const plot = { x: 52, y: titleH + 6, w: width - 52 - 16, h: height - titleH - 6 - 34 - legendH };
  const out: React.ReactNode[] = [];
  const n = data.categories.length;

  if (spec.type === "pie") {
    const vals = data.series[0].values.map((x) => Math.max(0, x ?? 0));
    const total = vals.reduce((a, b) => a + b, 0) || 1;
    const cx = width / 2;
    const cy = titleH + (height - titleH - legendH) / 2;
    const rad = Math.max(10, Math.min(width, height - titleH - legendH) / 2 - 14);
    let a0 = -Math.PI / 2;
    vals.forEach((val, i) => {
      const a1 = a0 + (val / total) * Math.PI * 2;
      const large = a1 - a0 > Math.PI ? 1 : 0;
      const p0 = [cx + rad * Math.cos(a0), cy + rad * Math.sin(a0)];
      const p1 = [cx + rad * Math.cos(a1), cy + rad * Math.sin(a1)];
      const color = colors[i % colors.length];
      if (val > 0) {
        const d = val >= total ? `M ${cx - rad} ${cy} A ${rad} ${rad} 0 1 1 ${cx + rad} ${cy} A ${rad} ${rad} 0 1 1 ${cx - rad} ${cy}` : `M ${cx} ${cy} L ${p0[0]} ${p0[1]} A ${rad} ${rad} 0 ${large} 1 ${p1[0]} ${p1[1]} Z`;
        out.push(
          <path key={"s" + i} d={d} fill={color} stroke={dark ? "#202124" : "#fff"} strokeWidth="1.5">
            <title>{tx("chart.sliceTip", { name: data.categories[i], value: fmt(val), pct: ((val / total) * 100).toFixed(1).replace(".", decimal) })}</title>
          </path>,
        );
        const mid = (a0 + a1) / 2;
        if (val / total > 0.04)
          out.push(
            <text key={"l" + i} x={cx + rad * 0.65 * Math.cos(mid)} y={cy + rad * 0.65 * Math.sin(mid)} textAnchor="middle" dominantBaseline="middle" fontSize="11" fill="#fff" fontWeight="600">
              {tx("chart.percent", { n: Math.round((val / total) * 100) })}
            </text>,
          );
      }
      a0 = a1;
    });
  } else {
    // Axes
    const horizontal = spec.type === "bar";
    const stacked = !!spec.stacked && (spec.type === "column" || spec.type === "bar" || spec.type === "area");
    let lo = 0;
    let hi = 0;
    if (stacked) {
      for (let i = 0; i < n; i++) {
        let pos = 0;
        let neg = 0;
        for (const s of data.series) {
          const x = s.values[i] ?? 0;
          if (x >= 0) pos += x;
          else neg += x;
        }
        hi = Math.max(hi, pos);
        lo = Math.min(lo, neg);
      }
    } else {
      let first = true;
      for (const s of data.series)
        for (const x of s.values)
          if (x !== null) {
            if (first) {
              lo = hi = x;
              first = false;
            }
            lo = Math.min(lo, x);
            hi = Math.max(hi, x);
          }
      if (spec.type !== "line" && spec.type !== "scatter") {
        lo = Math.min(0, lo);
        hi = Math.max(0, hi);
      }
    }
    const sc = niceScale(lo, hi);
    let xs = { min: 0, max: Math.max(1, n), step: 1 };
    if (spec.type === "scatter") {
      const vals = data.xs.filter((x): x is number => x !== null);
      xs = vals.length ? niceScale(Math.min(...vals), Math.max(...vals)) : { min: 0, max: n, step: Math.max(1, Math.ceil(n / 5)) };
    }
    // Left margin based on the longest axis label (values, or categories in horizontal
    // bars), so "2.500,00 €" doesn't get cut off; at most 40% of the width.
    {
      const leftLabels: string[] = [];
      if (horizontal) leftLabels.push(...data.categories.map(String));
      else for (let t = sc.min; t <= sc.max + sc.step / 2; t += sc.step) leftLabels.push(fmt(parseFloat(t.toPrecision(12))));
      const longest = leftLabels.reduce((m, l) => Math.max(m, l.length), 0);
      const want = Math.min(Math.round(width * 0.4), Math.max(52, Math.ceil(longest * 6.2) + 12));
      plot.w -= want - plot.x;
      plot.x = want;
    }
    const valPos = (x: number) => (horizontal ? plot.x + ((x - sc.min) / (sc.max - sc.min)) * plot.w : plot.y + plot.h - ((x - sc.min) / (sc.max - sc.min)) * plot.h);
    // Grid and value axis labels.
    for (let t = sc.min; t <= sc.max + sc.step / 2; t += sc.step) {
      const p = valPos(t);
      const label = fmt(parseFloat(t.toPrecision(12)));
      if (horizontal) {
        out.push(<line key={"g" + t} x1={p} x2={p} y1={plot.y} y2={plot.y + plot.h} stroke={grid} />);
        out.push(<text key={"t" + t} x={p} y={plot.y + plot.h + 14} textAnchor="middle" fontSize="10" fill={fg}>{label}</text>);
      } else {
        out.push(<line key={"g" + t} x1={plot.x} x2={plot.x + plot.w} y1={p} y2={p} stroke={grid} />);
        out.push(<text key={"t" + t} x={plot.x - 6} y={p + 3} textAnchor="end" fontSize="10" fill={fg}>{label}</text>);
      }
    }
    const band = (horizontal ? plot.h : plot.w) / Math.max(1, n);
    const catPos = (i: number) => (horizontal ? plot.y + band * i : plot.x + band * i);
    // Category labels (skipping if they don't fit).
    if (spec.type !== "scatter") {
      const every = Math.max(1, Math.ceil((horizontal ? 14 : 60) / band));
      data.categories.forEach((c, i) => {
        if (i % every) return;
        const t = c.length > 14 ? c.slice(0, 13) + "…" : c;
        if (horizontal) out.push(<text key={"c" + i} x={plot.x - 6} y={catPos(i) + band / 2 + 3} textAnchor="end" fontSize="10" fill={fg}>{t}</text>);
        else out.push(<text key={"c" + i} x={catPos(i) + band / 2} y={plot.y + plot.h + 14} textAnchor="middle" fontSize="10" fill={fg}>{t}</text>);
      });
    } else {
      for (let t = xs.min; t <= xs.max + xs.step / 2; t += xs.step) {
        const p = plot.x + ((t - xs.min) / (xs.max - xs.min || 1)) * plot.w;
        out.push(<text key={"x" + t} x={p} y={plot.y + plot.h + 14} textAnchor="middle" fontSize="10" fill={fg}>{fmt(parseFloat(t.toPrecision(12)))}</text>);
      }
    }
    const zero = valPos(Math.max(sc.min, Math.min(sc.max, 0)));
    out.push(horizontal ? <line key="axis" x1={zero} x2={zero} y1={plot.y} y2={plot.y + plot.h} stroke={fg} strokeOpacity="0.5" /> : <line key="axis" x1={plot.x} x2={plot.x + plot.w} y1={zero} y2={zero} stroke={fg} strokeOpacity="0.5" />);

    const ns = data.series.length;
    if (spec.type === "column" || spec.type === "bar") {
      const inner = band * 0.75;
      const bw = stacked ? inner : inner / ns;
      const posAcc = new Array(n).fill(0);
      const negAcc = new Array(n).fill(0);
      data.series.forEach((s, si) => {
        const color = colors[si % colors.length];
        s.values.forEach((val, i) => {
          if (val === null) return;
          let a: number;
          let b: number;
          if (stacked) {
            const base = val >= 0 ? posAcc[i] : negAcc[i];
            a = valPos(base);
            b = valPos(base + val);
            if (val >= 0) posAcc[i] += val;
            else negAcc[i] += val;
          } else {
            a = zero;
            b = valPos(val);
          }
          const off = catPos(i) + (band - inner) / 2 + (stacked ? 0 : bw * si);
          const rect = horizontal ? { x: Math.min(a, b), y: off, width: Math.abs(b - a), height: Math.max(1, bw - 1) } : { x: off, y: Math.min(a, b), width: Math.max(1, bw - 1), height: Math.abs(b - a) };
          out.push(
            <rect key={`b${si}-${i}`} {...rect} fill={color}>
              <title>{`${s.name} · ${data.categories[i]}: ${fmt(val)}`}</title>
            </rect>,
          );
        });
      });
    } else if (spec.type === "line" || spec.type === "area") {
      const acc = new Array(n).fill(0);
      const layers: { pts: [number, number][]; base: [number, number][]; color: string; name: string }[] = [];
      data.series.forEach((s, si) => {
        const color = colors[si % colors.length];
        const pts: [number, number][] = [];
        const base: [number, number][] = [];
        s.values.forEach((val, i) => {
          if (val === null && !stacked) return;
          const x = catPos(i) + band / 2;
          const b0 = stacked ? acc[i] : 0;
          const top = stacked ? acc[i] + (val ?? 0) : (val as number);
          if (stacked) acc[i] = top;
          pts.push([x, valPos(top)]);
          base.push([x, valPos(Math.max(sc.min, b0))]);
        });
        layers.push({ pts, base, color, name: s.name });
      });
      layers.forEach((l, si) => {
        if (spec.type === "area" && l.pts.length) {
          const d = "M " + l.pts.map((p) => p.join(" ")).join(" L ") + " L " + [...l.base].reverse().map((p) => p.join(" ")).join(" L ") + " Z";
          out.push(<path key={"a" + si} d={d} fill={l.color} fillOpacity="0.35" />);
        }
        if (l.pts.length) out.push(<polyline key={"p" + si} points={l.pts.map((p) => p.join(",")).join(" ")} fill="none" stroke={l.color} strokeWidth="2" />);
        if (l.pts.length <= 60)
          l.pts.forEach((p, i) =>
            out.push(
              <circle key={`d${si}-${i}`} cx={p[0]} cy={p[1]} r="3" fill={l.color}>
                <title>{`${l.name}: ${data.categories[i] ?? ""}`}</title>
              </circle>,
            ),
          );
      });
    } else if (spec.type === "scatter") {
      data.series.forEach((s, si) => {
        const color = colors[si % colors.length];
        s.values.forEach((val, i) => {
          const xv = data.xs[i] ?? i + 1;
          if (val === null) return;
          const x = plot.x + ((xv - xs.min) / (xs.max - xs.min || 1)) * plot.w;
          out.push(
            <circle key={`s${si}-${i}`} cx={x} cy={valPos(val)} r="4" fill={color} fillOpacity="0.85">
              <title>{`(${fmt(xv)}; ${fmt(val)})`}</title>
            </circle>,
          );
        });
      });
    }
    if (spec.xTitle) out.push(<text key="xt" x={plot.x + plot.w / 2} y={plot.y + plot.h + 28} textAnchor="middle" fontSize="11" fill={fg} fontWeight="600">{spec.xTitle}</text>);
    if (spec.yTitle)
      out.push(
        <text key="yt" x={12} y={plot.y + plot.h / 2} textAnchor="middle" fontSize="11" fill={fg} fontWeight="600" transform={`rotate(-90 12 ${plot.y + plot.h / 2})`}>
          {spec.yTitle}
        </text>,
      );
  }

  // Legend.
  if (showLegend) {
    const names = spec.type === "pie" ? data.categories : data.series.map((s) => s.name);
    let x = 12;
    const y = height - 12;
    names.slice(0, 20).forEach((nm, i) => {
      const t = nm.length > 18 ? nm.slice(0, 17) + "…" : nm;
      const w = 18 + t.length * 6.2;
      if (x + w > width - 8) return;
      out.push(<rect key={"lg" + i} x={x} y={y - 8} width="10" height="10" rx="2" fill={colors[i % colors.length]} />);
      out.push(<text key={"lt" + i} x={x + 14} y={y + 1} fontSize="11" fill={fg}>{t}</text>);
      x += w + 10;
    });
  }

  return (
    <svg width={width} height={height} role="img" aria-label={spec.title || tx("chart.chart")} xmlns="http://www.w3.org/2000/svg" style={{ fontFamily: "system-ui, -apple-system, Segoe UI, Roboto, sans-serif" }}>
      <rect width={width} height={height} fill={dark ? "#202124" : "#fff"} />
      {spec.title && (
        <text x={width / 2} y={20} textAnchor="middle" fontSize="14" fontWeight="600" fill={fg}>
          {spec.title}
        </text>
      )}
      {out}
    </svg>
  );
}

/** Chart layer for the visible sheet, positioned with the grid's geometry. */
export function ChartsLayer({ ctl, L, dark, selected, onSelect, onEdit }: { ctl: SheetController; L: Layout; dark: boolean; selected: string | null; onSelect: (id: string | null) => void; onEdit: (id: string) => void }) {
  const t = useT();
  const v = ctl.view;
  const model = ctl.model;
  const [drag, setDrag] = useState<{ id: string; mode: "move" | "resize"; sx: number; sy: number; ox: number; oy: number; w: number; h: number; dx: number; dy: number } | null>(null);
  const dragRef = useRef(drag);
  dragRef.current = drag;

  useEffect(() => {
    if (!drag) return;
    const move = (e: MouseEvent) => {
      const d = dragRef.current;
      if (!d) return;
      setDrag({ ...d, dx: e.clientX - d.sx, dy: e.clientY - d.sy });
    };
    const up = () => {
      const d = dragRef.current;
      setDrag(null);
      if (!d) return;
      const spec = v.charts.get(d.id);
      if (!spec || ctl.readOnly) return;
      if (d.mode === "resize") {
        model.putObject(v.id, "charts", d.id, { ...spec, w: Math.max(160, d.w + d.dx), h: Math.max(120, d.h + d.dy) });
      } else {
        // Anchor to the cell under the new top-left corner.
        const x = d.ox + d.dx;
        const y = d.oy + d.dy;
        const cell = L.cellAt(Math.max(L.headerW, x), Math.max(HEADER_H, y));
        const cx = L.colX(cell.c);
        const cy = L.rowY(cell.r);
        model.putObject(v.id, "charts", d.id, { ...spec, anchor: { r: v.rowIds[cell.r], c: v.colIds[cell.c], dx: Math.max(0, x - cx), dy: Math.max(0, y - cy) } });
      }
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    return () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
  }, [drag !== null]); // eslint-disable-line react-hooks/exhaustive-deps

  const charts = [...v.charts.entries()];
  if (!charts.length) return null;
  return (
    <div className="sh-charts" style={{ left: L.headerW, top: HEADER_H, right: 0, bottom: 0 }}>
      {charts.map(([id, spec]) => {
        const r = v.rowIdx.get(spec.anchor.r);
        const c = v.colIdx.get(spec.anchor.c);
        if (r === undefined || c === undefined) return null;
        let x = L.colX(c) + spec.anchor.dx;
        let y = L.rowY(r) + spec.anchor.dy;
        let w = spec.w;
        let h = spec.h;
        const d = drag?.id === id ? drag : null;
        if (d?.mode === "move") {
          x = d.ox + d.dx;
          y = d.oy + d.dy;
        } else if (d?.mode === "resize") {
          w = Math.max(160, d.w + d.dx);
          h = Math.max(120, d.h + d.dy);
        }
        if (x > L.width || y > L.height || x + w < 0 || y + h < 0) return null;
        const on = selected === id;
        return (
          <div
            key={id}
            className={"sh-chart" + (on ? " on" : "")}
            style={{ left: x - L.headerW, top: y - HEADER_H, width: w, height: h }}
            onMouseDown={(e) => {
              if (e.button !== 0) return;
              e.stopPropagation();
              onSelect(id);
              if (ctl.readOnly) return;
              e.preventDefault();
              setDrag({ id, mode: "move", sx: e.clientX, sy: e.clientY, ox: x, oy: y, w, h, dx: 0, dy: 0 });
            }}
            onDoubleClick={() => !ctl.readOnly && onEdit(id)}
            tabIndex={0}
            role="figure"
            aria-label={spec.title || t("chart.chart")}
            onKeyDown={(e) => {
              if ((e.key === "Delete" || e.key === "Backspace") && !ctl.readOnly) {
                model.putObject(v.id, "charts", id, null);
                onSelect(null);
              }
            }}
          >
            <ChartSvg spec={spec} data={chartData(model, spec)} width={w} height={h} dark={dark} decimal={model.decimal} />
            {on && !ctl.readOnly && (
              <>
                <div className="sh-chart-tools">
                  <button type="button" aria-label={t("chart.edit")} title={t("chart.edit")} onMouseDown={(e) => e.stopPropagation()} onClick={() => onEdit(id)}>
                    <Pencil size={14} />
                  </button>
                  <button
                    type="button"
                    aria-label={t("chart.delete")}
                    title={t("chart.delete")}
                    onMouseDown={(e) => e.stopPropagation()}
                    onClick={() => {
                      model.putObject(v.id, "charts", id, null);
                      onSelect(null);
                    }}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
                <div
                  className="sh-chart-resize"
                  aria-hidden="true"
                  onMouseDown={(e) => {
                    e.stopPropagation();
                    e.preventDefault();
                    setDrag({ id, mode: "resize", sx: e.clientX, sy: e.clientY, ox: x, oy: y, w, h, dx: 0, dy: 0 });
                  }}
                />
              </>
            )}
          </div>
        );
      })}
    </div>
  );
}

/** Panel to edit a chart. */
export function ChartEditor({ ctl, id, onClose }: { ctl: SheetController; id: string; onClose: () => void }) {
  const t = useT();
  const model = ctl.model;
  // The chart can be on any sheet: look for it.
  const owner = model.sheetList().map((s) => model.view(s.id)!).find((v) => v.charts.has(id));
  const spec = owner?.charts.get(id);
  const src = spec ? model.view(spec.range.s) : undefined;
  const rect = spec && src ? src.rectOf(spec.range) : null;
  const [rangeText, setRangeText] = useState(rect && src ? `${quoteSheet(src.name)}!${rangeName(rect)}` : "");
  if (!owner || !spec) return null;
  const update = (patch: Partial<ChartSpec>) => model.putObject(owner.id, "charts", id, { ...spec, ...patch });
  const applyRange = () => {
    const pr = parseRange(rangeText.trim());
    const sv = pr?.sheet ? model.sheetByName(pr.sheet) : model.view(spec.range.s);
    if (!sv || !pr) return ctl.notify(t("msg.invalidRange"));
    const r2 = Math.min(pr.r2, Math.max(pr.r1, sv.usedBounds().rows + 100));
    const box = { r1: pr.r1, c1: pr.c1, r2, c2: Math.min(pr.c2, Math.max(pr.c1, sv.colCount - 1)) };
    model.tx(() => model.ensureSize(sv, box.r2 + 1, box.c2 + 1));
    update({ range: { ...sv.idRange(box), s: sv.id } });
  };
  return (
    <aside className="sh-panel" aria-label={t("chart.editor")}>
      <header>
        <BarChart3 size={18} />
        <h2>{t("chart.chart")}</h2>
        <button type="button" className="btn text small" onClick={onClose}>
          {t("action.close")}
        </button>
      </header>
      <div className="sh-panel-body">
        <label className="field">
          <span>{t("chart.type")}</span>
          <div className="sh-chart-types">
            {CHART_TYPES.map((ct) => (
              <button type="button" key={ct.id} className={"btn small " + (spec.type === ct.id ? "primary" : "outline")} onClick={() => update({ type: ct.id })}>
                {t(ct.labelKey)}
              </button>
            ))}
          </div>
        </label>
        <label className="field">
          <span>{t("chart.range")}</span>
          <input value={rangeText} onChange={(e) => setRangeText(e.target.value)} onBlur={applyRange} onKeyDown={(e) => e.key === "Enter" && applyRange()} placeholder={t("chart.rangePlaceholder")} />
        </label>
        <label className="sh-check">
          <input type="checkbox" checked={spec.headers} onChange={(e) => update({ headers: e.target.checked })} /> {t("chart.headers")}
        </label>
        <label className="sh-check">
          <input type="checkbox" checked={!!spec.byRows} onChange={(e) => update({ byRows: e.target.checked })} /> {t("chart.byRows")}
        </label>
        <label className="sh-check">
          <input type="checkbox" checked={spec.legend !== false} onChange={(e) => update({ legend: e.target.checked })} /> {t("chart.legend")}
        </label>
        {(spec.type === "column" || spec.type === "bar" || spec.type === "area") && (
          <label className="sh-check">
            <input type="checkbox" checked={!!spec.stacked} onChange={(e) => update({ stacked: e.target.checked })} /> {t("chart.stacked")}
          </label>
        )}
        <label className="field">
          <span>{t("chart.title")}</span>
          <input defaultValue={spec.title ?? ""} onBlur={(e) => update({ title: e.target.value })} />
        </label>
        {spec.type !== "pie" && (
          <>
            <label className="field">
              <span>{t("chart.xTitle")}</span>
              <input defaultValue={spec.xTitle ?? ""} onBlur={(e) => update({ xTitle: e.target.value || undefined })} />
            </label>
            <label className="field">
              <span>{t("chart.yTitle")}</span>
              <input defaultValue={spec.yTitle ?? ""} onBlur={(e) => update({ yTitle: e.target.value || undefined })} />
            </label>
          </>
        )}
        <div className="field">
          <span>{t("chart.colors")}</span>
          <div className="sh-chart-colors">
            {(spec.colors?.length ? spec.colors : CHART_COLORS).slice(0, 6).map((c, i) => (
              <input
                key={i}
                type="color"
                aria-label={t("chart.colorN", { n: i + 1 })}
                value={c}
                onChange={(e) => {
                  const colors = [...(spec.colors?.length ? spec.colors : CHART_COLORS)];
                  colors[i] = e.target.value;
                  update({ colors });
                }}
              />
            ))}
          </div>
        </div>
        <button
          type="button"
          className="btn text danger"
          onClick={() => {
            model.putObject(owner.id, "charts", id, null);
            onClose();
          }}
        >
          <Trash2 size={16} /> {t("chart.delete")}
        </button>
      </div>
    </aside>
  );
}
