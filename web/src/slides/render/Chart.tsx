// Simple charts (bar, line, pie) in SVG from a small data table.
import { resolveColor, resolveFont } from "../model/themes";
import type { ChartElement, Theme } from "../model/types";
import { intlLocale } from "../../lib/i18n";
import type { JSX } from "react";

export function seriesColors(theme: Theme): string[] {
  const c = theme.colors;
  return [c.accent1, c.accent2, c.accent3, c.accent4, "#7f8c8d", "#2c3e50", "#d35400", "#8e44ad"];
}

const fmt = (n: number) => (Math.abs(n) >= 1000 ? n.toLocaleString(intlLocale(), { maximumFractionDigits: 0 }) : n.toLocaleString(intlLocale(), { maximumFractionDigits: 2 }));

function niceMax(v: number): number {
  if (v <= 0) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(v)));
  const n = v / p;
  return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 5 ? 5 : 10) * p;
}

export function ChartSvg({ el, theme }: { el: ChartElement; theme: Theme }) {
  const { w, h, data } = el;
  const colors = seriesColors(theme);
  const text = resolveColor("$text", theme);
  const muted = resolveColor("$muted", theme);
  const font = resolveFont("body", theme);
  const fs = Math.max(10, Math.min(16, h / 22));
  const legend = el.legend !== false && (el.chart === "pie" ? data.labels.length > 0 : data.series.length > 0);
  const titleH = el.title ? fs * 2 : 0;
  const legendH = legend ? fs * 2 : 0;
  const top = titleH + 6;
  const bottom = h - legendH - 4;
  const items = el.chart === "pie" ? data.labels.map((l, i) => ({ name: l, color: colors[i % colors.length] })) : data.series.map((s, i) => ({ name: s.name, color: colors[i % colors.length] }));

  let body: JSX.Element;
  if (el.chart === "pie") {
    const vals = (data.series[0]?.values ?? []).map((v) => Math.max(0, Number(v) || 0));
    const total = vals.reduce((a, b) => a + b, 0) || 1;
    const r = Math.max(4, Math.min(w, bottom - top) / 2 - 6);
    const cx = w / 2;
    const cy = top + (bottom - top) / 2;
    let a0 = -Math.PI / 2;
    body = (
      <g>
        {vals.map((v, i) => {
          const a1 = a0 + (v / total) * Math.PI * 2;
          const large = a1 - a0 > Math.PI ? 1 : 0;
          const p = vals.length === 1 || v === total
            ? `M${cx - r},${cy} A${r},${r} 0 1 0 ${cx + r},${cy} A${r},${r} 0 1 0 ${cx - r},${cy} Z`
            : `M${cx},${cy} L${cx + r * Math.cos(a0)},${cy + r * Math.sin(a0)} A${r},${r} 0 ${large} 1 ${cx + r * Math.cos(a1)},${cy + r * Math.sin(a1)} Z`;
          const mid = (a0 + a1) / 2;
          const pct = Math.round((v / total) * 100);
          const out = (
            <g key={i}>
              <path d={p} fill={colors[i % colors.length]} stroke={resolveColor("$bg", theme)} strokeWidth={2} />
              {pct >= 6 && (
                <text x={cx + r * 0.62 * Math.cos(mid)} y={cy + r * 0.62 * Math.sin(mid)} fill="#fff" fontSize={fs} textAnchor="middle" dominantBaseline="middle" fontWeight={700}>
                  {pct} %
                </text>
              )}
            </g>
          );
          a0 = a1;
          return out;
        })}
      </g>
    );
  } else {
    const all = data.series.flatMap((s) => s.values.map((v) => Number(v) || 0));
    const max = niceMax(Math.max(0, ...all));
    const min = Math.min(0, ...all);
    const left = fs * 3.2;
    const right = w - 8;
    const plotB = bottom - fs * 1.8;
    const span = max - min || 1;
    const y = (v: number) => plotB - ((v - min) / span) * (plotB - top);
    const n = data.labels.length || 1;
    const bandW = (right - left) / n;
    const ticks = [0, 0.25, 0.5, 0.75, 1].map((t) => min + span * t);
    body = (
      <g>
        {ticks.map((t, i) => (
          <g key={i}>
            <line x1={left} x2={right} y1={y(t)} y2={y(t)} stroke={muted} strokeOpacity={0.25} />
            <text x={left - 6} y={y(t)} fill={muted} fontSize={fs * 0.85} textAnchor="end" dominantBaseline="middle">
              {fmt(t)}
            </text>
          </g>
        ))}
        {data.labels.map((l, i) => (
          <text key={i} x={left + bandW * (i + 0.5)} y={plotB + fs * 1.1} fill={text} fontSize={fs * 0.9} textAnchor="middle">
            {l}
          </text>
        ))}
        {el.chart === "bar"
          ? data.series.map((s, si) => {
              const bw = (bandW * 0.7) / Math.max(1, data.series.length);
              return s.values.slice(0, n).map((v, i) => {
                const x = left + bandW * i + bandW * 0.15 + bw * si;
                const val = Number(v) || 0;
                return <rect key={`${si}-${i}`} x={x} y={Math.min(y(val), y(0))} width={Math.max(1, bw - 2)} height={Math.abs(y(val) - y(0))} fill={colors[si % colors.length]} rx={2} />;
              });
            })
          : data.series.map((s, si) => {
              const pts = s.values.slice(0, n).map((v, i) => `${left + bandW * (i + 0.5)},${y(Number(v) || 0)}`);
              return (
                <g key={si}>
                  <polyline points={pts.join(" ")} fill="none" stroke={colors[si % colors.length]} strokeWidth={3} strokeLinejoin="round" />
                  {pts.map((p, i) => {
                    const [px, py] = p.split(",").map(Number);
                    return <circle key={i} cx={px} cy={py} r={4} fill={colors[si % colors.length]} />;
                  })}
                </g>
              );
            })}
        <line x1={left} x2={right} y1={y(0)} y2={y(0)} stroke={muted} />
      </g>
    );
  }

  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} style={{ display: "block", overflow: "visible", fontFamily: font }}>
      {el.title && (
        <text x={w / 2} y={fs * 1.3} fill={text} fontSize={fs * 1.2} fontWeight={700} textAnchor="middle">
          {el.title}
        </text>
      )}
      {body}
      {legend && (
        <g transform={`translate(0 ${h - legendH / 2})`}>
          {(() => {
            const widths = items.map((it) => fs * 1.6 + it.name.length * fs * 0.55 + fs);
            const total = widths.reduce((a, b) => a + b, 0);
            let x = Math.max(0, (w - total) / 2);
            return items.map((it, i) => {
              const g = (
                <g key={i} transform={`translate(${x} 0)`}>
                  <rect x={0} y={-fs * 0.45} width={fs * 0.9} height={fs * 0.9} rx={2} fill={it.color} />
                  <text x={fs * 1.3} y={0} fill={text} fontSize={fs * 0.9} dominantBaseline="middle">
                    {it.name}
                  </text>
                </g>
              );
              x += widths[i];
              return g;
            });
          })()}
        </g>
      )}
    </svg>
  );
}
