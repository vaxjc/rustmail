// Format side panel: slide (layout, background, transition) or elements (position, fill,
// border, text, image, table, chart, video, animation).
import { useState } from "react";
import {
  AlignCenterHorizontal,
  AlignCenterVertical,
  AlignEndHorizontal,
  AlignEndVertical,
  AlignHorizontalSpaceAround,
  AlignStartHorizontal,
  AlignStartVertical,
  AlignVerticalSpaceAround,
  ArrowDown,
  ArrowUp,
  BringToFront,
  Group,
  ImageUp,
  Lock,
  SendToBack,
  Trash2,
  Ungroup,
  Unlock,
  X,
} from "lucide-react";
import { LAYOUTS } from "../model/layouts";
import { FONT_CHOICES } from "../model/themes";
import type { AnimType, ChartElement, Deck, ImageElement, LayoutId, ShapeElement, Slide, SlideElement, TableElement, TextElement, TransitionType, VideoElement } from "../model/types";
import type { DeckStore } from "../model/ydoc";
import { SHAPES, shapeName } from "../render/shapes";
import { ColorPicker, NumField } from "./ui";
import { t, useT, type EditorKey } from "../editor.i18n";
import { t as ts } from "../i18n";
import type { AlignHow } from "./geometry";

type Props = {
  store: DeckStore;
  deck: Deck;
  slide: Slide;
  selected: SlideElement[];
  onClose: () => void;
  onAlign: (how: AlignHow) => void;
  onDistribute: (axis: "h" | "v") => void;
  onReorder: (how: "front" | "back" | "forward" | "backward") => void;
  onGroup: () => void;
  onUngroup: () => void;
  onDelete: () => void;
  onPickImage: (forBackground: boolean) => void;
  onApplyTransitionAll: () => void;
};

const ANIMS: { id: AnimType | "none"; nameKey: EditorKey }[] = [
  { id: "none", nameKey: "fmt.none" },
  { id: "appear", nameKey: "fmt.animAppear" },
  { id: "fade", nameKey: "fmt.animFade" },
  { id: "fly", nameKey: "fmt.animFly" },
];

export function FormatPanel(p: Props) {
  const t = useT();
  const { store, deck, slide, selected } = p;
  const upd = (patch: Partial<SlideElement>) => {
    const patches: Record<string, Partial<SlideElement>> = {};
    for (const e of selected) patches[e.id] = patch;
    store.updateElements(slide.id, patches);
  };
  const one = selected.length === 1 ? selected[0] : null;
  const theme = deck.theme;

  return (
    <aside className="sl-panel" aria-label={t("fmt.label")}>
      <header className="sl-panel-head">
        <h2>{selected.length ? (selected.length > 1 ? t("fmt.count", { count: selected.length }) : elementName(selected[0])) : t("fmt.slide")}</h2>
        <button type="button" className="icon-btn" aria-label={t("fmt.closePanel")} onClick={p.onClose}>
          <X size={18} />
        </button>
      </header>
      <div className="sl-panel-body">
        {!selected.length && <SlidePanel {...p} />}
        {selected.length > 0 && (
          <>
            {one && (
              <Section title={t("fmt.position")}>
                <div className="sl-row">
                  <NumField label="X" value={one.x} onChange={(v) => upd({ x: v })} />
                  <NumField label="Y" value={one.y} onChange={(v) => upd({ y: v })} />
                </div>
                <div className="sl-row">
                  <NumField label={t("fmt.width")} value={one.w} min={0} onChange={(v) => upd({ w: v })} />
                  <NumField label={t("fmt.height")} value={one.h} min={0} onChange={(v) => upd({ h: v })} />
                </div>
                <div className="sl-row">
                  <NumField label={t("fmt.rotation")} value={one.rot} suffix="°" onChange={(v) => upd({ rot: ((v % 360) + 360) % 360 })} />
                  <label className="sl-num">
                    <span>{t("fmt.opacity")}</span>
                    <input type="range" min={0.1} max={1} step={0.05} value={one.opacity ?? 1} onChange={(e) => upd({ opacity: Number(e.target.value) >= 1 ? undefined : Number(e.target.value) })} />
                  </label>
                </div>
              </Section>
            )}
            <Section title={t("fmt.arrange")}>
              <div className="sl-iconrow" role="group" aria-label={t("fmt.align")}>
                <IconBtn label={t("fmt.alignLeft")} onClick={() => p.onAlign("left")} icon={<AlignStartVertical size={18} />} />
                <IconBtn label={t("fmt.centerH")} onClick={() => p.onAlign("hcenter")} icon={<AlignCenterVertical size={18} />} />
                <IconBtn label={t("fmt.alignRight")} onClick={() => p.onAlign("right")} icon={<AlignEndVertical size={18} />} />
                <IconBtn label={t("fmt.alignTop")} onClick={() => p.onAlign("top")} icon={<AlignStartHorizontal size={18} />} />
                <IconBtn label={t("fmt.centerV")} onClick={() => p.onAlign("vcenter")} icon={<AlignCenterHorizontal size={18} />} />
                <IconBtn label={t("fmt.alignBottom")} onClick={() => p.onAlign("bottom")} icon={<AlignEndHorizontal size={18} />} />
              </div>
              <div className="sl-iconrow">
                <IconBtn label={t("fmt.distributeH")} disabled={selected.length < 3} onClick={() => p.onDistribute("h")} icon={<AlignHorizontalSpaceAround size={18} />} />
                <IconBtn label={t("fmt.distributeV")} disabled={selected.length < 3} onClick={() => p.onDistribute("v")} icon={<AlignVerticalSpaceAround size={18} />} />
                <IconBtn label={t("cmd.bringToFront")} onClick={() => p.onReorder("front")} icon={<BringToFront size={18} />} />
                <IconBtn label={t("fmt.bringForward")} onClick={() => p.onReorder("forward")} icon={<ArrowUp size={18} />} />
                <IconBtn label={t("fmt.sendBackward")} onClick={() => p.onReorder("backward")} icon={<ArrowDown size={18} />} />
                <IconBtn label={t("cmd.sendToBack")} onClick={() => p.onReorder("back")} icon={<SendToBack size={18} />} />
              </div>
              <div className="sl-iconrow">
                <IconBtn label={t("cmd.group")} disabled={selected.length < 2} onClick={p.onGroup} icon={<Group size={18} />} />
                <IconBtn label={t("cmd.ungroup")} disabled={!selected.some((e) => e.group)} onClick={p.onUngroup} icon={<Ungroup size={18} />} />
                <IconBtn
                  label={selected.every((e) => e.locked) ? t("cmd.unlock") : t("cmd.lock")}
                  onClick={() => upd({ locked: selected.every((e) => e.locked) ? undefined : true })}
                  icon={selected.every((e) => e.locked) ? <Unlock size={18} /> : <Lock size={18} />}
                />
                <IconBtn label={t("action.delete")} onClick={p.onDelete} icon={<Trash2 size={18} />} />
              </div>
            </Section>
            {one?.type === "shape" && <ShapeSection el={one} upd={upd} theme={theme} />}
            {one?.type === "text" && (
              <Section title={t("el.textBox")}>
                <div className="sl-row">
                  <ColorPicker label={t("fmt.fill")} value={one.fill} allowNone theme={theme} onChange={(c) => upd({ fill: c } as Partial<TextElement>)} />
                  <ColorPicker label={t("fmt.border")} value={one.stroke} allowNone theme={theme} onChange={(c) => upd({ stroke: c, strokeWidth: one.strokeWidth || 1 } as Partial<TextElement>)} />
                  <span className="sl-hint">{t("fmt.fillAndBorder")}</span>
                </div>
              </Section>
            )}
            {one && (one.type === "text" || (one.type === "shape" && one.shape !== "line")) && <TextBoxSection el={one} upd={upd} />}
            {one?.type === "image" && <ImageSection el={one} upd={upd} onReplace={() => p.onPickImage(false)} theme={theme} />}
            {one?.type === "table" && <TableSection el={one} upd={upd} theme={theme} />}
            {one?.type === "chart" && <ChartSection el={one} upd={upd} />}
            {one?.type === "video" && (
              <Section title={t("el.video")}>
                <label className="sl-field">
                  <span>{t("fmt.videoLink")}</span>
                  <input type="url" value={(one as VideoElement).url} placeholder="https://…" onChange={(e) => upd({ url: e.target.value } as Partial<VideoElement>)} onKeyDown={(e) => e.stopPropagation()} />
                </label>
                <p className="sl-hint">{t("fmt.videoHint")}</p>
              </Section>
            )}
            {one && <AnimSection el={one} slide={slide} store={store} />}
          </>
        )}
      </div>
    </aside>
  );
}

function elementName(e: SlideElement): string {
  switch (e.type) {
    case "text":
      return t("el.textBox");
    case "shape":
      return SHAPES.some((s) => s.id === e.shape) ? shapeName(e.shape) : t("el.shape");
    case "image":
      return t("el.image");
    case "table":
      return t("el.table");
    case "chart":
      return t("el.chart");
    case "video":
      return t("el.video");
  }
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="sl-sec">
      <h3>{title}</h3>
      {children}
    </section>
  );
}

function IconBtn({ label, icon, onClick, disabled, on }: { label: string; icon: React.ReactNode; onClick: () => void; disabled?: boolean; on?: boolean }) {
  return (
    <button type="button" className={`sl-icon-btn${on ? " on" : ""}`} title={label} aria-label={label} aria-pressed={on} disabled={disabled} onClick={onClick}>
      {icon}
    </button>
  );
}

function SlidePanel({ store, deck, slide, onPickImage, onApplyTransitionAll }: Props) {
  const t = useT();
  const bg = slide.background;
  const kind = bg?.kind ?? "theme";
  const tr = slide.transition ?? { type: "none" as TransitionType, duration: 0.5 };
  return (
    <>
      <Section title={t("fmt.layout")}>
        <select className="sl-select" value={slide.layout} onChange={(e) => store.applyLayout(slide.id, e.target.value as LayoutId)} aria-label={t("fmt.slideLayout")}>
          {LAYOUTS.map((l) => (
            <option key={l.id} value={l.id}>
              {ts(l.nameKey)}
            </option>
          ))}
        </select>
      </Section>
      <Section title={t("fmt.background")}>
        <div className="sl-seg" role="radiogroup" aria-label={t("fmt.bgType")}>
          {(
            [
              ["theme", "fmt.bgTheme"],
              ["color", "fmt.bgColor"],
              ["gradient", "fmt.bgGradient"],
              ["image", "fmt.bgImage"],
            ] as const
          ).map(([k, l]) => (
            <button
              key={k}
              type="button"
              role="radio"
              aria-checked={kind === k}
              className={kind === k ? "on" : ""}
              onClick={() => {
                if (k === "theme") store.setSlide(slide.id, { background: null });
                else if (k === "color") store.setSlide(slide.id, { background: { kind: "color", color: "$surface" } });
                else if (k === "gradient") store.setSlide(slide.id, { background: { kind: "gradient", from: "$accent1", to: "$accent2", angle: 135 } });
                else onPickImage(true);
              }}
            >
              {t(l)}
            </button>
          ))}
        </div>
        {bg?.kind === "color" && (
          <div className="sl-row">
            <ColorPicker label={t("fmt.backgroundColor")} value={bg.color} theme={deck.theme} onChange={(c) => c && store.setSlide(slide.id, { background: { kind: "color", color: c } })} />
          </div>
        )}
        {bg?.kind === "gradient" && (
          <div className="sl-row">
            <ColorPicker label={t("fmt.from")} value={bg.from} theme={deck.theme} onChange={(c) => c && store.setSlide(slide.id, { background: { ...bg, from: c } })} />
            <ColorPicker label={t("fmt.to")} value={bg.to} theme={deck.theme} onChange={(c) => c && store.setSlide(slide.id, { background: { ...bg, to: c } })} />
            <NumField label={t("fmt.angle")} value={bg.angle} suffix="°" onChange={(v) => store.setSlide(slide.id, { background: { ...bg, angle: v } })} />
          </div>
        )}
        {bg?.kind === "image" && (
          <div className="sl-row">
            <button type="button" className="btn outline small" onClick={() => onPickImage(true)}>
              <ImageUp size={16} /> {t("fmt.changeImage")}
            </button>
          </div>
        )}
      </Section>
      <Section title={t("fmt.transition")}>
        <select
          className="sl-select"
          aria-label={t("fmt.transition")}
          value={tr.type}
          onChange={(e) => store.setSlide(slide.id, { transition: e.target.value === "none" ? null : { type: e.target.value as TransitionType, duration: tr.duration || 0.5 } })}
        >
          <option value="none">{t("fmt.none")}</option>
          <option value="fade">{t("fmt.trFade")}</option>
          <option value="slide">{t("fmt.trSlide")}</option>
        </select>
        {tr.type !== "none" && (
          <div className="sl-row">
            <NumField label={t("fmt.duration")} value={tr.duration} step={0.1} min={0.1} max={5} suffix="s" onChange={(v) => store.setSlide(slide.id, { transition: { ...tr, duration: v } })} />
          </div>
        )}
        <button type="button" className="btn text small" onClick={onApplyTransitionAll}>
          {t("fmt.applyAll")}
        </button>
      </Section>
      <Section title={t("fmt.presentation")}>
        <label className="sl-check">
          <input type="checkbox" checked={!!slide.skipped} onChange={(e) => store.setSlide(slide.id, { skipped: e.target.checked || undefined })} /> {t("fmt.skipWhenPresenting")}
        </label>
        <label className="sl-field">
          <span>{t("fmt.pageSize")}</span>
          <select className="sl-select" value={deck.size} onChange={(e) => store.setSize(e.target.value as Deck["size"])}>
            <option value="16:9">{t("fmt.wide")}</option>
            <option value="4:3">{t("fmt.standard")}</option>
          </select>
        </label>
      </Section>
    </>
  );
}

function ShapeSection({ el, upd, theme }: { el: ShapeElement; upd: (p: Partial<SlideElement>) => void; theme: Deck["theme"] }) {
  const t = useT();
  const line = el.shape === "line";
  return (
    <Section title={line ? ts("shape.line") : t("el.shape")}>
      {!line && (
        <label className="sl-field">
          <span>{t("el.shape")}</span>
          <select className="sl-select" value={el.shape} onChange={(e) => upd({ shape: e.target.value } as Partial<ShapeElement>)}>
            {SHAPES.filter((s) => s.id !== "line").map((s) => (
              <option key={s.id} value={s.id}>
                {ts(s.nameKey)}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="sl-row">
        {!line && <ColorPicker label={t("fmt.fill")} value={el.fill} allowNone theme={theme} onChange={(c) => upd({ fill: c } as Partial<ShapeElement>)} />}
        <ColorPicker label={line ? t("fmt.bgColor") : t("fmt.border")} value={el.stroke} allowNone={!line} theme={theme} onChange={(c) => upd({ stroke: c, strokeWidth: el.strokeWidth || 2 } as Partial<ShapeElement>)} />
        <NumField label={t("fmt.weight")} value={el.strokeWidth} min={0} max={40} onChange={(v) => upd({ strokeWidth: v } as Partial<ShapeElement>)} width={48} />
      </div>
      <label className="sl-field">
        <span>{t("fmt.stroke")}</span>
        <select className="sl-select" value={el.dash ?? "solid"} onChange={(e) => upd({ dash: e.target.value === "solid" ? undefined : e.target.value } as Partial<ShapeElement>)}>
          <option value="solid">{t("fmt.solid")}</option>
          <option value="dash">{t("fmt.dashed")}</option>
          <option value="dot">{t("fmt.dotted")}</option>
        </select>
      </label>
      {line && (
        <div className="sl-row">
          <label className="sl-check">
            <input type="checkbox" checked={!!el.startArrow} onChange={(e) => upd({ startArrow: e.target.checked || undefined } as Partial<ShapeElement>)} /> {t("fmt.arrowStart")}
          </label>
          <label className="sl-check">
            <input type="checkbox" checked={!!el.endArrow} onChange={(e) => upd({ endArrow: e.target.checked || undefined } as Partial<ShapeElement>)} /> {t("fmt.arrowEnd")}
          </label>
        </div>
      )}
    </Section>
  );
}

function TextBoxSection({ el, upd }: { el: TextElement | ShapeElement; upd: (p: Partial<SlideElement>) => void }) {
  const t = useT();
  return (
    <Section title={t("fmt.text")}>
      <label className="sl-field">
        <span>{t("fmt.valign")}</span>
        <select className="sl-select" value={el.valign ?? "top"} onChange={(e) => upd({ valign: e.target.value } as Partial<TextElement>)}>
          <option value="top">{t("cmd.top")}</option>
          <option value="middle">{t("cmd.middle")}</option>
          <option value="bottom">{t("cmd.bottom")}</option>
        </select>
      </label>
      <label className="sl-field">
        <span>{t("fmt.baseFont")}</span>
        <select className="sl-select" value={el.font ?? (el.placeholder === "title" ? "heading" : "body")} onChange={(e) => upd({ font: e.target.value } as Partial<TextElement>)}>
          <option value="heading">{t("fmt.themeHeadings")}</option>
          <option value="body">{t("fmt.themeBody")}</option>
          {FONT_CHOICES.map((f) => (
            <option key={f.value} value={f.value}>
              {ts(f.labelKey)}
            </option>
          ))}
        </select>
      </label>
    </Section>
  );
}

function ImageSection({ el, upd, onReplace, theme }: { el: ImageElement; upd: (p: Partial<SlideElement>) => void; onReplace: () => void; theme: Deck["theme"] }) {
  const t = useT();
  return (
    <Section title={t("el.image")}>
      <button type="button" className="btn outline small" onClick={onReplace}>
        <ImageUp size={16} /> {el.src ? t("fmt.replaceImage") : t("fmt.chooseImage")}
      </button>
      <label className="sl-field">
        <span>{t("fmt.imageFit")}</span>
        <select className="sl-select" value={el.fit ?? "cover"} onChange={(e) => upd({ fit: e.target.value } as Partial<ImageElement>)}>
          <option value="cover">{t("fmt.fitCover")}</option>
          <option value="contain">{t("fmt.fitContain")}</option>
          <option value="fill">{t("fmt.fitStretch")}</option>
        </select>
      </label>
      <div className="sl-row">
        <NumField label={t("fmt.corners")} value={el.radius ?? 0} min={0} onChange={(v) => upd({ radius: v || undefined } as Partial<ImageElement>)} width={48} />
        <ColorPicker label={t("fmt.border")} value={el.stroke} allowNone theme={theme} onChange={(c) => upd({ stroke: c, strokeWidth: el.strokeWidth || 2 } as Partial<ImageElement>)} />
      </div>
      <label className="sl-field">
        <span>{t("fmt.altText")}</span>
        <input type="text" value={el.alt ?? ""} onChange={(e) => upd({ alt: e.target.value } as Partial<ImageElement>)} onKeyDown={(e) => e.stopPropagation()} placeholder={t("fmt.altPlaceholder")} />
      </label>
    </Section>
  );
}

function TableSection({ el, upd, theme }: { el: TableElement; upd: (p: Partial<SlideElement>) => void; theme: Deck["theme"] }) {
  const t = useT();
  const resize = (rows: number, cols: number) => {
    rows = Math.max(1, Math.min(30, rows));
    cols = Math.max(1, Math.min(12, cols));
    const cells: Record<string, string> = {};
    for (const [k, v] of Object.entries(el.cells)) {
      const [r, c] = k.split(":").map(Number);
      if (r < rows && c < cols) cells[k] = v;
    }
    upd({ rows, cols, cells, h: Math.max(el.h, rows * 28) } as Partial<TableElement>);
  };
  return (
    <Section title={t("el.table")}>
      <div className="sl-row">
        <NumField label={t("fmt.rows")} value={el.rows} min={1} max={30} onChange={(v) => resize(v, el.cols)} width={48} />
        <NumField label={t("fmt.columns")} value={el.cols} min={1} max={12} onChange={(v) => resize(el.rows, v)} width={48} />
        <NumField label={t("fmt.textSize")} value={el.fontSize} min={6} max={60} suffix="pt" onChange={(v) => upd({ fontSize: v } as Partial<TableElement>)} width={48} />
      </div>
      <div className="sl-row">
        <label className="sl-check">
          <input type="checkbox" checked={el.header} onChange={(e) => upd({ header: e.target.checked } as Partial<TableElement>)} /> {t("fmt.headerRow")}
        </label>
        <label className="sl-check">
          <input type="checkbox" checked={!!el.banded} onChange={(e) => upd({ banded: e.target.checked || undefined } as Partial<TableElement>)} /> {t("fmt.banded")}
        </label>
      </div>
      <div className="sl-row">
        <ColorPicker label={t("fmt.header")} value={el.headerFill} theme={theme} onChange={(c) => c && upd({ headerFill: c } as Partial<TableElement>)} />
        <ColorPicker label={t("fmt.borders")} value={el.borderColor} theme={theme} onChange={(c) => c && upd({ borderColor: c } as Partial<TableElement>)} />
      </div>
      <p className="sl-hint">{t("fmt.tableHint")}</p>
    </Section>
  );
}

function ChartSection({ el, upd }: { el: ChartElement; upd: (p: Partial<SlideElement>) => void }) {
  const t = useT();
  const [data, setData] = useState(el.data);
  const save = (d: ChartElement["data"]) => {
    setData(d);
    upd({ data: d } as Partial<ChartElement>);
  };
  const series = el.chart === "pie" ? data.series.slice(0, 1) : data.series;
  return (
    <Section title={t("el.chart")}>
      <label className="sl-field">
        <span>{t("fmt.chartType")}</span>
        <select className="sl-select" value={el.chart} onChange={(e) => upd({ chart: e.target.value } as Partial<ChartElement>)}>
          <option value="bar">{t("chart.bar")}</option>
          <option value="line">{t("chart.line")}</option>
          <option value="pie">{t("chart.pie")}</option>
        </select>
      </label>
      <label className="sl-field">
        <span>{t("fmt.chartTitle")}</span>
        <input type="text" value={el.title ?? ""} onChange={(e) => upd({ title: e.target.value || undefined } as Partial<ChartElement>)} onKeyDown={(e) => e.stopPropagation()} />
      </label>
      <label className="sl-check">
        <input type="checkbox" checked={el.legend !== false} onChange={(e) => upd({ legend: e.target.checked } as Partial<ChartElement>)} /> {t("fmt.legend")}
      </label>
      <div className="sl-chart-grid" onKeyDown={(e) => e.stopPropagation()}>
        <table>
          <thead>
            <tr>
              <th />
              {series.map((s, si) => (
                <th key={si}>
                  <input
                    aria-label={t("fmt.seriesName", { n: si + 1 })}
                    value={s.name}
                    onChange={(e) => setData({ ...data, series: data.series.map((x, i) => (i === si ? { ...x, name: e.target.value } : x)) })}
                    onBlur={() => save(data)}
                  />
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {data.labels.map((l, li) => (
              <tr key={li}>
                <td>
                  <input aria-label={t("fmt.category", { n: li + 1 })} value={l} onChange={(e) => setData({ ...data, labels: data.labels.map((x, i) => (i === li ? e.target.value : x)) })} onBlur={() => save(data)} />
                </td>
                {series.map((s, si) => (
                  <td key={si}>
                    <input
                      aria-label={`${s.name}, ${l}`}
                      inputMode="decimal"
                      value={String(s.values[li] ?? "")}
                      onChange={(e) => {
                        const v = Number(e.target.value.replace(",", "."));
                        setData({ ...data, series: data.series.map((x, i) => (i === si ? { ...x, values: data.labels.map((_, k) => (k === li ? (Number.isFinite(v) ? v : 0) : x.values[k] ?? 0)) } : x)) });
                      }}
                      onBlur={() => save(data)}
                    />
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="sl-row wrap">
        <button type="button" className="btn text small" onClick={() => save({ labels: [...data.labels, t("fmt.category", { n: data.labels.length + 1 })], series: data.series.map((s) => ({ ...s, values: [...s.values, 0] })) })}>
          {t("fmt.addCategory")}
        </button>
        {data.labels.length > 1 && (
          <button type="button" className="btn text small" onClick={() => save({ labels: data.labels.slice(0, -1), series: data.series.map((s) => ({ ...s, values: s.values.slice(0, data.labels.length - 1) })) })}>
            {t("fmt.removeCategory")}
          </button>
        )}
        {el.chart !== "pie" && (
          <button type="button" className="btn text small" onClick={() => save({ ...data, series: [...data.series, { name: t("fmt.series", { n: data.series.length + 1 }), values: data.labels.map(() => 0) }] })}>
            {t("fmt.addSeries")}
          </button>
        )}
        {el.chart !== "pie" && data.series.length > 1 && (
          <button type="button" className="btn text small" onClick={() => save({ ...data, series: data.series.slice(0, -1) })}>
            {t("fmt.removeSeries")}
          </button>
        )}
      </div>
    </Section>
  );
}

function AnimSection({ el, slide, store }: { el: SlideElement; slide: Slide; store: DeckStore }) {
  const t = useT();
  const animated = slide.elements.filter((e) => e.anim).sort((a, b) => a.anim!.order - b.anim!.order);
  const idx = animated.findIndex((e) => e.id === el.id);
  const set = (anim: SlideElement["anim"]) => store.updateElement(slide.id, el.id, { anim: anim ?? undefined });
  const move = (d: -1 | 1) => {
    const j = idx + d;
    if (j < 0 || j >= animated.length) return;
    const list = [...animated];
    [list[idx], list[j]] = [list[j], list[idx]];
    const patches: Record<string, Partial<SlideElement>> = {};
    list.forEach((e, i) => (patches[e.id] = { anim: { ...e.anim!, order: i + 1 } }));
    store.updateElements(slide.id, patches);
  };
  return (
    <Section title={t("fmt.animation")}>
      <select
        className="sl-select"
        aria-label={t("fmt.animation")}
        value={el.anim?.type ?? "none"}
        onChange={(e) => {
          const t = e.target.value as AnimType | "none";
          if (t === "none") set(null);
          else set({ type: t, trigger: el.anim?.trigger ?? "click", order: el.anim?.order ?? animated.length + 1, duration: el.anim?.duration ?? 0.5 });
        }}
      >
        {ANIMS.map((a) => (
          <option key={a.id} value={a.id}>
            {t(a.nameKey)}
          </option>
        ))}
      </select>
      {el.anim && (
        <>
          <select className="sl-select" aria-label={t("fmt.when")} value={el.anim.trigger} onChange={(e) => set({ ...el.anim!, trigger: e.target.value as "click" | "after" })}>
            <option value="click">{t("fmt.onClick")}</option>
            <option value="after">{t("fmt.afterPrevious")}</option>
          </select>
          <div className="sl-row">
            <span className="sl-hint">
              {t("fmt.order", { n: idx + 1, total: animated.length })}
            </span>
            <button type="button" className="sl-icon-btn" aria-label={t("fmt.earlier")} disabled={idx <= 0} onClick={() => move(-1)}>
              <ArrowUp size={16} />
            </button>
            <button type="button" className="sl-icon-btn" aria-label={t("fmt.later")} disabled={idx >= animated.length - 1} onClick={() => move(1)}>
              <ArrowDown size={16} />
            </button>
          </div>
        </>
      )}
    </Section>
  );
}
