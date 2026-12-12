// Talk-time charts for a meeting transcript, drawn as plain SVG/HTML from the server's statistics.
// Colour follows the person (fixed order, never by rank); names are always written next to the marks,
// so colour never carries identity alone, and the table below the charts has every number.
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { formatNumber } from "../lib/i18n";
import type { Analysis, Speaker, Stats } from "./transcriptsApi";
import { clock } from "./transcriptsApi";
import { useT } from "./transcripts.i18n";

/** Categorical palette (validated for colour-blind separation on the light surface). */
const SERIES = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"];
const OTHER = "#9a9db0";
const MAX_SERIES = SERIES.length;

export type Person = { key: string; name: string; color: string };

/** One colour per speaker, in the order the server lists them; past eight, grey "others". */
export function people(speakers: Speaker[], stats: Stats): Person[] {
  const names = new Map(speakers.map((s) => [s.key, s.name]));
  return stats.speakers.map((s, i) => ({ key: s.key, name: names.get(s.key) ?? s.key, color: i < MAX_SERIES ? SERIES[i] : OTHER }));
}

function useWidth<T extends HTMLElement>(): [React.RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(el.clientWidth));
    ro.observe(el);
    setW(el.clientWidth);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}

type Tip = { x: number; y: number; body: ReactNode } | null;

function Tooltip({ tip }: { tip: Tip }) {
  if (!tip) return null;
  return (
    <div className="viz-tip" style={{ left: tip.x, top: tip.y }} role="tooltip">
      {tip.body}
    </div>
  );
}

const pct = (x: number) => formatNumber(x, { style: "percent", maximumFractionDigits: 0 });

// ---------- KPI tiles ----------

export function Kpis({ stats }: { stats: Stats }) {
  const tr = useT();
  const d = Math.max(1, stats.duration_ms);
  const tiles: [string, string, string?][] = [
    [tr("viz.duration"), clock(stats.duration_ms)],
    [tr("viz.talk"), clock(stats.talk_ms), tr("viz.ofCall", { pct: pct(Math.min(1, stats.talk_ms / d)) })],
    [tr("viz.silence"), pct(stats.silence_ms / d), clock(stats.silence_ms)],
    [tr("viz.overlap"), clock(stats.overlap_ms), tr("viz.overlapHint")],
    [tr("viz.turns"), formatNumber(stats.turns)],
    [tr("viz.balance"), stats.balance == null ? "—" : pct(stats.balance), tr("viz.balanceHint")],
  ];
  return (
    <div className="viz-kpis">
      {tiles.map(([label, value, hint]) => (
        <div key={label} className="viz-kpi">
          <span className="viz-kpi-label">{label}</span>
          <strong className="viz-kpi-value">{value}</strong>
          {hint && <span className="viz-kpi-hint">{hint}</span>}
        </div>
      ))}
    </div>
  );
}

// ---------- Talk time per person (bars) ----------

export function TalkBars({ stats, ppl }: { stats: Stats; ppl: Person[] }) {
  const tr = useT();
  const [tip, setTip] = useState<Tip>(null);
  const max = Math.max(1, ...stats.speakers.map((s) => s.talk_ms));
  const rows = stats.speakers.map((s, i) => ({ s, p: ppl[i] })).sort((a, b) => b.s.talk_ms - a.s.talk_ms);
  return (
    <figure className="viz-card">
      <figcaption>{tr("viz.barsTitle")}</figcaption>
      <div className="viz-bars" onMouseLeave={() => setTip(null)}>
        {rows.map(({ s, p }) => (
          <div
            key={s.key}
            className="viz-bar-row"
            onMouseMove={(e) => {
              const box = e.currentTarget.parentElement!.getBoundingClientRect();
              setTip({
                x: e.clientX - box.left,
                y: e.clientY - box.top,
                body: (
                  <>
                    <strong>{p.name}</strong>
                    <span>{tr("viz.tipTalk", { time: clock(s.talk_ms), pct: pct(s.share) })}</span>
                    <span>{tr("viz.tipTurns", { turns: s.turns, longest: clock(s.longest_ms) })}</span>
                  </>
                ),
              });
            }}
          >
            <span className="viz-bar-name">
              <i className="viz-swatch" style={{ background: p.color }} />
              {p.name}
            </span>
            <span className="viz-bar-track">
              <span className="viz-bar" style={{ width: `${(s.talk_ms / max) * 100}%`, background: p.color }} />
            </span>
            <span className="viz-bar-value">
              {clock(s.talk_ms)} · {pct(s.share)}
            </span>
          </div>
        ))}
        <Tooltip tip={tip} />
      </div>
    </figure>
  );
}

// ---------- Share of talking (donut) ----------

/** At most eight slices: past that, the smallest ones fold into "Others". */
function slices(stats: Stats, ppl: Person[], others: string) {
  const all = stats.speakers.map((s, i) => ({ key: s.key, name: ppl[i].name, color: ppl[i].color, share: s.share, ms: s.talk_ms }));
  if (all.length <= MAX_SERIES) return all;
  const keep = [...all].sort((a, b) => b.ms - a.ms).slice(0, MAX_SERIES - 1);
  const rest = all.filter((x) => !keep.includes(x));
  const kept = all.filter((x) => keep.includes(x));
  return [...kept, { key: "_others", name: others, color: OTHER, share: rest.reduce((a, x) => a + x.share, 0), ms: rest.reduce((a, x) => a + x.ms, 0) }];
}

export function ShareDonut({ stats, ppl }: { stats: Stats; ppl: Person[] }) {
  const tr = useT();
  const [hover, setHover] = useState<string | null>(null);
  const data = slices(stats, ppl, tr("viz.others")).filter((d) => d.share > 0);
  const R = 70;
  const r = 46;
  const C = 80;
  let a0 = -Math.PI / 2;
  const arcs = data.map((d) => {
    const a1 = a0 + d.share * Math.PI * 2;
    const large = a1 - a0 > Math.PI ? 1 : 0;
    const p = (rad: number, ang: number) => `${C + rad * Math.cos(ang)} ${C + rad * Math.sin(ang)}`;
    const path =
      data.length === 1
        ? `M ${C - R} ${C} A ${R} ${R} 0 1 1 ${C + R} ${C} A ${R} ${R} 0 1 1 ${C - R} ${C} M ${C - r} ${C} A ${r} ${r} 0 1 0 ${C + r} ${C} A ${r} ${r} 0 1 0 ${C - r} ${C} Z`
        : `M ${p(R, a0)} A ${R} ${R} 0 ${large} 1 ${p(R, a1)} L ${p(r, a1)} A ${r} ${r} 0 ${large} 0 ${p(r, a0)} Z`;
    a0 = a1;
    return { ...d, path };
  });
  const focus = data.find((d) => d.key === hover);
  return (
    <figure className="viz-card">
      <figcaption>{tr("viz.donutTitle")}</figcaption>
      <div className="viz-donut">
        <svg viewBox="0 0 160 160" width="160" height="160" role="img" aria-label={tr("viz.donutTitle")}>
          {arcs.map((d) => (
            <path
              key={d.key}
              d={d.path}
              fill={d.color}
              fillRule="evenodd"
              stroke="var(--surface)"
              strokeWidth={2}
              opacity={hover && hover !== d.key ? 0.35 : 1}
              onMouseEnter={() => setHover(d.key)}
              onMouseLeave={() => setHover(null)}
            >
              <title>{`${d.name}: ${pct(d.share)}`}</title>
            </path>
          ))}
          <text x={C} y={C - 4} textAnchor="middle" className="viz-donut-big">
            {focus ? pct(focus.share) : clock(stats.talk_ms)}
          </text>
          <text x={C} y={C + 14} textAnchor="middle" className="viz-donut-small">
            {focus ? focus.name.slice(0, 16) : tr("viz.talk")}
          </text>
        </svg>
        <ul className="viz-legend">
          {data.map((d) => (
            <li key={d.key} onMouseEnter={() => setHover(d.key)} onMouseLeave={() => setHover(null)}>
              <i className="viz-swatch" style={{ background: d.color }} />
              <span>{d.name}</span>
              <span className="muted">{pct(d.share)}</span>
            </li>
          ))}
        </ul>
      </div>
    </figure>
  );
}

// ---------- Who spoke when (timeline with topics) ----------

function ticks(duration: number, width: number): number[] {
  const steps = [30e3, 60e3, 120e3, 300e3, 600e3, 900e3, 1800e3, 3600e3];
  const want = Math.max(2, Math.floor(width / 90));
  const step = steps.find((s) => duration / s <= want) ?? 3600e3;
  const out: number[] = [];
  for (let t = 0; t <= duration; t += step) out.push(t);
  return out;
}

export function Timeline({
  stats,
  ppl,
  talk,
  topics,
}: {
  stats: Stats;
  ppl: Person[];
  talk: [string, number, number][];
  topics: Analysis["topics"];
}) {
  const tr = useT();
  const [ref, width] = useWidth<HTMLDivElement>();
  const [tip, setTip] = useState<Tip>(null);
  const [cursor, setCursor] = useState<number | null>(null);
  const duration = Math.max(1000, stats.duration_ms);
  const LABEL = Math.min(140, Math.max(80, width * 0.22));
  const plotW = Math.max(10, width - LABEL - 8);
  const LANE = 26;
  const topicRows = topics.some((t) => t.start_ms != null) ? 1 : 0;
  const TOP = topicRows ? 30 : 6;
  const H = TOP + ppl.length * LANE + 24;
  const x = (ms: number) => LABEL + (Math.min(duration, Math.max(0, ms)) / duration) * plotW;
  const lane = new Map(ppl.map((p, i) => [p.key, i]));
  const placed = topics.filter((t) => t.start_ms != null);

  const onMove = (e: React.MouseEvent<SVGSVGElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const px = e.clientX - box.left;
    if (px < LABEL || px > LABEL + plotW) return (setTip(null), setCursor(null));
    const ms = ((px - LABEL) / plotW) * duration;
    const who = ppl.filter((p) => talk.some(([k, a, b]) => k === p.key && a <= ms && ms <= b)).map((p) => p.name);
    const topic = placed.find((t) => (t.start_ms ?? 0) <= ms && ms <= (t.end_ms ?? duration));
    setCursor(ms);
    setTip({
      x: px,
      y: e.clientY - box.top,
      body: (
        <>
          <strong>{clock(ms)}</strong>
          {topic && <span>{tr("viz.tipTopic", { name: topic.name })}</span>}
          <span>{who.length ? who.join(", ") : tr("viz.nobody")}</span>
        </>
      ),
    });
  };

  return (
    <figure className="viz-card viz-wide">
      <figcaption>{tr("viz.timelineTitle")}</figcaption>
      <div className="viz-timeline" ref={ref}>
        {width > 0 && (
          <svg width={width} height={H} onMouseMove={onMove} onMouseLeave={() => (setTip(null), setCursor(null))} role="img" aria-label={tr("viz.timelineTitle")}>
            {placed.map((t, i) => {
              const a = x(t.start_ms ?? 0);
              const b = x(t.end_ms ?? duration);
              return (
                <g key={`${t.name}-${i}`}>
                  <rect x={a} y={2} width={Math.max(1, b - a - 2)} height={TOP + ppl.length * LANE - 2} fill={i % 2 ? "var(--surface-2)" : "var(--hover)"} opacity={0.7} rx={4} />
                  {b - a > 44 && (
                    <text x={a + 6} y={18} className="viz-topic">
                      {t.name.length * 6.5 > b - a - 10 ? `${t.name.slice(0, Math.max(3, Math.floor((b - a - 16) / 6.5)))}…` : t.name}
                    </text>
                  )}
                </g>
              );
            })}
            {ppl.map((p, i) => (
              <g key={p.key}>
                <text x={0} y={TOP + i * LANE + LANE / 2 + 4} className="viz-axis-label">
                  {p.name.length > LABEL / 7 ? `${p.name.slice(0, Math.floor(LABEL / 7) - 1)}…` : p.name}
                </text>
                <line x1={LABEL} x2={LABEL + plotW} y1={TOP + i * LANE + LANE / 2} y2={TOP + i * LANE + LANE / 2} stroke="var(--border)" />
              </g>
            ))}
            {talk.map(([k, a, b], i) => {
              const l = lane.get(k);
              if (l == null) return null;
              const x0 = x(a);
              return <rect key={i} x={x0} y={TOP + l * LANE + 5} width={Math.max(2, x(b) - x0)} height={LANE - 10} rx={3} fill={ppl[l].color} />;
            })}
            {ticks(duration, plotW).map((t) => (
              <text key={t} x={x(t)} y={H - 6} textAnchor="middle" className="viz-axis-label">
                {clock(t)}
              </text>
            ))}
            {cursor != null && <line x1={x(cursor)} x2={x(cursor)} y1={2} y2={TOP + ppl.length * LANE} stroke="var(--text-2)" strokeWidth={1} />}
          </svg>
        )}
        <Tooltip tip={tip} />
      </div>
    </figure>
  );
}

// ---------- Talking over time (stacked columns) ----------

export function TalkOverTime({ stats, ppl }: { stats: Stats; ppl: Person[] }) {
  const tr = useT();
  const [ref, width] = useWidth<HTMLDivElement>();
  const [tip, setTip] = useState<Tip>(null);
  const [hover, setHover] = useState<number | null>(null);
  const cols = stats.buckets;
  if (!cols.length) return null;
  // Past eight people, the rest are added up in grey.
  const order = stats.speakers.map((_, j) => j);
  const H = 160;
  const AX = 36;
  const plotW = Math.max(10, width - AX);
  const step = plotW / cols.length;
  const bw = Math.max(2, step - 2);
  const y = (ms: number) => H - (ms / stats.bucket_ms) * (H - 8);
  const minutes = stats.bucket_ms / 60000;
  return (
    <figure className="viz-card viz-wide">
      <figcaption>{tr("viz.overTimeTitle", { size: clock(stats.bucket_ms) })}</figcaption>
      <div className="viz-timeline" ref={ref} onMouseLeave={() => (setTip(null), setHover(null))}>
        {width > 0 && (
          <svg width={width} height={H + 22} role="img" aria-label={tr("viz.overTimeTitle", { size: clock(stats.bucket_ms) })}>
            {[0, 0.5, 1].map((f) => (
              <g key={f}>
                <line x1={AX} x2={width} y1={y(stats.bucket_ms * f)} y2={y(stats.bucket_ms * f)} stroke="var(--border)" />
                <text x={AX - 6} y={y(stats.bucket_ms * f) + 4} textAnchor="end" className="viz-axis-label">
                  {f === 0 ? "0" : clock(stats.bucket_ms * f)}
                </text>
              </g>
            ))}
            {cols.map((col, i) => {
              let acc = 0;
              const x0 = AX + i * step + 1;
              const segs = order.map((j) => {
                const v = col[j] ?? 0;
                const top = y(acc + v);
                const seg = v > 0 ? <rect key={j} x={x0} y={top + 1} width={bw} height={Math.max(0, y(acc) - top - 2)} fill={ppl[j].color} rx={acc + v >= col.reduce((a, b) => a + b, 0) ? 3 : 0} /> : null;
                acc += v;
                return seg;
              });
              return (
                <g
                  key={i}
                  opacity={hover != null && hover !== i ? 0.5 : 1}
                  onMouseMove={(e) => {
                    const box = (e.currentTarget.ownerSVGElement as SVGSVGElement).getBoundingClientRect();
                    setHover(i);
                    setTip({
                      x: e.clientX - box.left,
                      y: e.clientY - box.top,
                      body: (
                        <>
                          <strong>{tr("viz.tipRange", { from: clock(i * stats.bucket_ms), to: clock((i + 1) * stats.bucket_ms) })}</strong>
                          {order
                            .filter((j) => (col[j] ?? 0) > 0)
                            .map((j) => (
                              <span key={j}>
                                <i className="viz-swatch" style={{ background: ppl[j].color }} /> {ppl[j].name}: {clock(col[j])}
                              </span>
                            ))}
                        </>
                      ),
                    });
                  }}
                >
                  <rect x={x0} y={0} width={step} height={H} fill="transparent" />
                  {segs}
                </g>
              );
            })}
            {ticks(cols.length * stats.bucket_ms, plotW).map((t) => (
              <text key={t} x={AX + (t / (cols.length * stats.bucket_ms)) * plotW} y={H + 16} textAnchor="middle" className="viz-axis-label">
                {clock(t)}
              </text>
            ))}
          </svg>
        )}
        <Tooltip tip={tip} />
      </div>
      <p className="viz-note">{tr("viz.overTimeNote", { minutes })}</p>
    </figure>
  );
}

// ---------- Every number (table) ----------

export function SpeakerTable({ stats, ppl }: { stats: Stats; ppl: Person[] }) {
  const tr = useT();
  return (
    <figure className="viz-card viz-wide">
      <figcaption>{tr("viz.tableTitle")}</figcaption>
      <div className="viz-table-wrap">
        <table className="viz-table">
          <thead>
            <tr>
              <th>{tr("viz.person")}</th>
              <th>{tr("viz.talk")}</th>
              <th>{tr("viz.share")}</th>
              <th>{tr("viz.turns")}</th>
              <th>{tr("viz.longest")}</th>
              <th>{tr("viz.words")}</th>
              <th>{tr("viz.wpm")}</th>
              <th>{tr("viz.questions")}</th>
              <th>{tr("viz.interruptions")}</th>
            </tr>
          </thead>
          <tbody>
            {stats.speakers.map((s, i) => (
              <tr key={s.key}>
                <th scope="row">
                  <i className="viz-swatch" style={{ background: ppl[i].color }} />
                  {ppl[i].name}
                </th>
                <td>{clock(s.talk_ms)}</td>
                <td>{pct(s.share)}</td>
                <td>{formatNumber(s.turns)}</td>
                <td>{clock(s.longest_ms)}</td>
                <td>{formatNumber(s.words)}</td>
                <td>{s.wpm == null ? "—" : formatNumber(Math.round(s.wpm))}</td>
                <td>{formatNumber(s.questions)}</td>
                <td>{formatNumber(s.interruptions)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </figure>
  );
}
