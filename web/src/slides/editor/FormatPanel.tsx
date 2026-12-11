// Panel lateral de formato: diapositiva (diseño, fondo, transición) o elementos (posición, relleno,
// borde, texto, imagen, tabla, gráfico, vídeo, animación).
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
import { SHAPES } from "../render/shapes";
import { ColorPicker, NumField } from "./ui";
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

const ANIMS: { id: AnimType | "none"; name: string }[] = [
  { id: "none", name: "Ninguna" },
  { id: "appear", name: "Aparecer" },
  { id: "fade", name: "Desvanecer" },
  { id: "fly", name: "Desplazar" },
];

export function FormatPanel(p: Props) {
  const { store, deck, slide, selected } = p;
  const upd = (patch: Partial<SlideElement>) => {
    const patches: Record<string, Partial<SlideElement>> = {};
    for (const e of selected) patches[e.id] = patch;
    store.updateElements(slide.id, patches);
  };
  const one = selected.length === 1 ? selected[0] : null;
  const theme = deck.theme;

  return (
    <aside className="sl-panel" aria-label="Formato">
      <header className="sl-panel-head">
        <h2>{selected.length ? (selected.length > 1 ? `${selected.length} elementos` : elementName(selected[0])) : "Diapositiva"}</h2>
        <button type="button" className="icon-btn" aria-label="Cerrar panel" onClick={p.onClose}>
          <X size={18} />
        </button>
      </header>
      <div className="sl-panel-body">
        {!selected.length && <SlidePanel {...p} />}
        {selected.length > 0 && (
          <>
            {one && (
              <Section title="Posición y tamaño">
                <div className="sl-row">
                  <NumField label="X" value={one.x} onChange={(v) => upd({ x: v })} />
                  <NumField label="Y" value={one.y} onChange={(v) => upd({ y: v })} />
                </div>
                <div className="sl-row">
                  <NumField label="Ancho" value={one.w} min={0} onChange={(v) => upd({ w: v })} />
                  <NumField label="Alto" value={one.h} min={0} onChange={(v) => upd({ h: v })} />
                </div>
                <div className="sl-row">
                  <NumField label="Giro" value={one.rot} suffix="°" onChange={(v) => upd({ rot: ((v % 360) + 360) % 360 })} />
                  <label className="sl-num">
                    <span>Opacidad</span>
                    <input type="range" min={0.1} max={1} step={0.05} value={one.opacity ?? 1} onChange={(e) => upd({ opacity: Number(e.target.value) >= 1 ? undefined : Number(e.target.value) })} />
                  </label>
                </div>
              </Section>
            )}
            <Section title="Organizar">
              <div className="sl-iconrow" role="group" aria-label="Alinear">
                <IconBtn label="Alinear a la izquierda" onClick={() => p.onAlign("left")} icon={<AlignStartVertical size={18} />} />
                <IconBtn label="Centrar horizontalmente" onClick={() => p.onAlign("hcenter")} icon={<AlignCenterVertical size={18} />} />
                <IconBtn label="Alinear a la derecha" onClick={() => p.onAlign("right")} icon={<AlignEndVertical size={18} />} />
                <IconBtn label="Alinear arriba" onClick={() => p.onAlign("top")} icon={<AlignStartHorizontal size={18} />} />
                <IconBtn label="Centrar verticalmente" onClick={() => p.onAlign("vcenter")} icon={<AlignCenterHorizontal size={18} />} />
                <IconBtn label="Alinear abajo" onClick={() => p.onAlign("bottom")} icon={<AlignEndHorizontal size={18} />} />
              </div>
              <div className="sl-iconrow">
                <IconBtn label="Distribuir horizontalmente" disabled={selected.length < 3} onClick={() => p.onDistribute("h")} icon={<AlignHorizontalSpaceAround size={18} />} />
                <IconBtn label="Distribuir verticalmente" disabled={selected.length < 3} onClick={() => p.onDistribute("v")} icon={<AlignVerticalSpaceAround size={18} />} />
                <IconBtn label="Traer al frente" onClick={() => p.onReorder("front")} icon={<BringToFront size={18} />} />
                <IconBtn label="Traer adelante" onClick={() => p.onReorder("forward")} icon={<ArrowUp size={18} />} />
                <IconBtn label="Enviar atrás" onClick={() => p.onReorder("backward")} icon={<ArrowDown size={18} />} />
                <IconBtn label="Enviar al fondo" onClick={() => p.onReorder("back")} icon={<SendToBack size={18} />} />
              </div>
              <div className="sl-iconrow">
                <IconBtn label="Agrupar" disabled={selected.length < 2} onClick={p.onGroup} icon={<Group size={18} />} />
                <IconBtn label="Desagrupar" disabled={!selected.some((e) => e.group)} onClick={p.onUngroup} icon={<Ungroup size={18} />} />
                <IconBtn
                  label={selected.every((e) => e.locked) ? "Desbloquear" : "Bloquear"}
                  onClick={() => upd({ locked: selected.every((e) => e.locked) ? undefined : true })}
                  icon={selected.every((e) => e.locked) ? <Unlock size={18} /> : <Lock size={18} />}
                />
                <IconBtn label="Eliminar" onClick={p.onDelete} icon={<Trash2 size={18} />} />
              </div>
            </Section>
            {one?.type === "shape" && <ShapeSection el={one} upd={upd} theme={theme} />}
            {one?.type === "text" && (
              <Section title="Cuadro de texto">
                <div className="sl-row">
                  <ColorPicker label="Relleno" value={one.fill} allowNone theme={theme} onChange={(c) => upd({ fill: c } as Partial<TextElement>)} />
                  <ColorPicker label="Borde" value={one.stroke} allowNone theme={theme} onChange={(c) => upd({ stroke: c, strokeWidth: one.strokeWidth || 1 } as Partial<TextElement>)} />
                  <span className="sl-hint">Relleno y borde</span>
                </div>
              </Section>
            )}
            {one && (one.type === "text" || (one.type === "shape" && one.shape !== "line")) && <TextBoxSection el={one} upd={upd} />}
            {one?.type === "image" && <ImageSection el={one} upd={upd} onReplace={() => p.onPickImage(false)} theme={theme} />}
            {one?.type === "table" && <TableSection el={one} upd={upd} theme={theme} />}
            {one?.type === "chart" && <ChartSection el={one} upd={upd} />}
            {one?.type === "video" && (
              <Section title="Vídeo">
                <label className="sl-field">
                  <span>Enlace del vídeo</span>
                  <input type="url" value={(one as VideoElement).url} placeholder="https://…" onChange={(e) => upd({ url: e.target.value } as Partial<VideoElement>)} onKeyDown={(e) => e.stopPropagation()} />
                </label>
                <p className="sl-hint">Al presentar, el vídeo se abre en una pestaña nueva (o se reproduce aquí si es un archivo de vídeo de Drive).</p>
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
      return "Cuadro de texto";
    case "shape":
      return SHAPES.find((s) => s.id === e.shape)?.name ?? "Forma";
    case "image":
      return "Imagen";
    case "table":
      return "Tabla";
    case "chart":
      return "Gráfico";
    case "video":
      return "Vídeo";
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
  const bg = slide.background;
  const kind = bg?.kind ?? "theme";
  const tr = slide.transition ?? { type: "none" as TransitionType, duration: 0.5 };
  return (
    <>
      <Section title="Diseño">
        <select className="sl-select" value={slide.layout} onChange={(e) => store.applyLayout(slide.id, e.target.value as LayoutId)} aria-label="Diseño de la diapositiva">
          {LAYOUTS.map((l) => (
            <option key={l.id} value={l.id}>
              {l.name}
            </option>
          ))}
        </select>
      </Section>
      <Section title="Fondo">
        <div className="sl-seg" role="radiogroup" aria-label="Tipo de fondo">
          {(
            [
              ["theme", "Del tema"],
              ["color", "Color"],
              ["gradient", "Degradado"],
              ["image", "Imagen"],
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
              {l}
            </button>
          ))}
        </div>
        {bg?.kind === "color" && (
          <div className="sl-row">
            <ColorPicker label="Color de fondo" value={bg.color} theme={deck.theme} onChange={(c) => c && store.setSlide(slide.id, { background: { kind: "color", color: c } })} />
          </div>
        )}
        {bg?.kind === "gradient" && (
          <div className="sl-row">
            <ColorPicker label="Desde" value={bg.from} theme={deck.theme} onChange={(c) => c && store.setSlide(slide.id, { background: { ...bg, from: c } })} />
            <ColorPicker label="Hasta" value={bg.to} theme={deck.theme} onChange={(c) => c && store.setSlide(slide.id, { background: { ...bg, to: c } })} />
            <NumField label="Ángulo" value={bg.angle} suffix="°" onChange={(v) => store.setSlide(slide.id, { background: { ...bg, angle: v } })} />
          </div>
        )}
        {bg?.kind === "image" && (
          <div className="sl-row">
            <button type="button" className="btn outline small" onClick={() => onPickImage(true)}>
              <ImageUp size={16} /> Cambiar imagen
            </button>
          </div>
        )}
      </Section>
      <Section title="Transición">
        <select
          className="sl-select"
          aria-label="Transición"
          value={tr.type}
          onChange={(e) => store.setSlide(slide.id, { transition: e.target.value === "none" ? null : { type: e.target.value as TransitionType, duration: tr.duration || 0.5 } })}
        >
          <option value="none">Ninguna</option>
          <option value="fade">Fundido</option>
          <option value="slide">Deslizar</option>
        </select>
        {tr.type !== "none" && (
          <div className="sl-row">
            <NumField label="Duración" value={tr.duration} step={0.1} min={0.1} max={5} suffix="s" onChange={(v) => store.setSlide(slide.id, { transition: { ...tr, duration: v } })} />
          </div>
        )}
        <button type="button" className="btn text small" onClick={onApplyTransitionAll}>
          Aplicar a todas las diapositivas
        </button>
      </Section>
      <Section title="Presentación">
        <label className="sl-check">
          <input type="checkbox" checked={!!slide.skipped} onChange={(e) => store.setSlide(slide.id, { skipped: e.target.checked || undefined })} /> Saltar esta diapositiva al presentar
        </label>
        <label className="sl-field">
          <span>Tamaño de página</span>
          <select className="sl-select" value={deck.size} onChange={(e) => store.setSize(e.target.value as Deck["size"])}>
            <option value="16:9">Panorámica 16:9</option>
            <option value="4:3">Estándar 4:3</option>
          </select>
        </label>
      </Section>
    </>
  );
}

function ShapeSection({ el, upd, theme }: { el: ShapeElement; upd: (p: Partial<SlideElement>) => void; theme: Deck["theme"] }) {
  const line = el.shape === "line";
  return (
    <Section title={line ? "Línea" : "Forma"}>
      {!line && (
        <label className="sl-field">
          <span>Forma</span>
          <select className="sl-select" value={el.shape} onChange={(e) => upd({ shape: e.target.value } as Partial<ShapeElement>)}>
            {SHAPES.filter((s) => s.id !== "line").map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="sl-row">
        {!line && <ColorPicker label="Relleno" value={el.fill} allowNone theme={theme} onChange={(c) => upd({ fill: c } as Partial<ShapeElement>)} />}
        <ColorPicker label={line ? "Color" : "Borde"} value={el.stroke} allowNone={!line} theme={theme} onChange={(c) => upd({ stroke: c, strokeWidth: el.strokeWidth || 2 } as Partial<ShapeElement>)} />
        <NumField label="Grosor" value={el.strokeWidth} min={0} max={40} onChange={(v) => upd({ strokeWidth: v } as Partial<ShapeElement>)} width={48} />
      </div>
      <label className="sl-field">
        <span>Trazo</span>
        <select className="sl-select" value={el.dash ?? "solid"} onChange={(e) => upd({ dash: e.target.value === "solid" ? undefined : e.target.value } as Partial<ShapeElement>)}>
          <option value="solid">Continuo</option>
          <option value="dash">Discontinuo</option>
          <option value="dot">Punteado</option>
        </select>
      </label>
      {line && (
        <div className="sl-row">
          <label className="sl-check">
            <input type="checkbox" checked={!!el.startArrow} onChange={(e) => upd({ startArrow: e.target.checked || undefined } as Partial<ShapeElement>)} /> Flecha al inicio
          </label>
          <label className="sl-check">
            <input type="checkbox" checked={!!el.endArrow} onChange={(e) => upd({ endArrow: e.target.checked || undefined } as Partial<ShapeElement>)} /> Flecha al final
          </label>
        </div>
      )}
    </Section>
  );
}

function TextBoxSection({ el, upd }: { el: TextElement | ShapeElement; upd: (p: Partial<SlideElement>) => void }) {
  return (
    <Section title="Texto">
      <label className="sl-field">
        <span>Alineación vertical</span>
        <select className="sl-select" value={el.valign ?? "top"} onChange={(e) => upd({ valign: e.target.value } as Partial<TextElement>)}>
          <option value="top">Arriba</option>
          <option value="middle">En medio</option>
          <option value="bottom">Abajo</option>
        </select>
      </label>
      <label className="sl-field">
        <span>Fuente base</span>
        <select className="sl-select" value={el.font ?? (el.placeholder === "title" ? "heading" : "body")} onChange={(e) => upd({ font: e.target.value } as Partial<TextElement>)}>
          <option value="heading">Del tema (títulos)</option>
          <option value="body">Del tema (texto)</option>
          {FONT_CHOICES.map((f) => (
            <option key={f.value} value={f.value}>
              {f.label}
            </option>
          ))}
        </select>
      </label>
    </Section>
  );
}

function ImageSection({ el, upd, onReplace, theme }: { el: ImageElement; upd: (p: Partial<SlideElement>) => void; onReplace: () => void; theme: Deck["theme"] }) {
  return (
    <Section title="Imagen">
      <button type="button" className="btn outline small" onClick={onReplace}>
        <ImageUp size={16} /> {el.src ? "Sustituir imagen" : "Elegir imagen"}
      </button>
      <label className="sl-field">
        <span>Ajuste</span>
        <select className="sl-select" value={el.fit ?? "cover"} onChange={(e) => upd({ fit: e.target.value } as Partial<ImageElement>)}>
          <option value="cover">Rellenar (recortar)</option>
          <option value="contain">Encajar</option>
          <option value="fill">Estirar</option>
        </select>
      </label>
      <div className="sl-row">
        <NumField label="Esquinas" value={el.radius ?? 0} min={0} onChange={(v) => upd({ radius: v || undefined } as Partial<ImageElement>)} width={48} />
        <ColorPicker label="Borde" value={el.stroke} allowNone theme={theme} onChange={(c) => upd({ stroke: c, strokeWidth: el.strokeWidth || 2 } as Partial<ImageElement>)} />
      </div>
      <label className="sl-field">
        <span>Texto alternativo</span>
        <input type="text" value={el.alt ?? ""} onChange={(e) => upd({ alt: e.target.value } as Partial<ImageElement>)} onKeyDown={(e) => e.stopPropagation()} placeholder="Describe la imagen" />
      </label>
    </Section>
  );
}

function TableSection({ el, upd, theme }: { el: TableElement; upd: (p: Partial<SlideElement>) => void; theme: Deck["theme"] }) {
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
    <Section title="Tabla">
      <div className="sl-row">
        <NumField label="Filas" value={el.rows} min={1} max={30} onChange={(v) => resize(v, el.cols)} width={48} />
        <NumField label="Columnas" value={el.cols} min={1} max={12} onChange={(v) => resize(el.rows, v)} width={48} />
        <NumField label="Letra" value={el.fontSize} min={6} max={60} suffix="pt" onChange={(v) => upd({ fontSize: v } as Partial<TableElement>)} width={48} />
      </div>
      <div className="sl-row">
        <label className="sl-check">
          <input type="checkbox" checked={el.header} onChange={(e) => upd({ header: e.target.checked } as Partial<TableElement>)} /> Fila de encabezado
        </label>
        <label className="sl-check">
          <input type="checkbox" checked={!!el.banded} onChange={(e) => upd({ banded: e.target.checked || undefined } as Partial<TableElement>)} /> Filas alternas
        </label>
      </div>
      <div className="sl-row">
        <ColorPicker label="Encabezado" value={el.headerFill} theme={theme} onChange={(c) => c && upd({ headerFill: c } as Partial<TableElement>)} />
        <ColorPicker label="Bordes" value={el.borderColor} theme={theme} onChange={(c) => c && upd({ borderColor: c } as Partial<TableElement>)} />
      </div>
      <p className="sl-hint">Doble clic en una celda para escribir; Tab pasa a la siguiente.</p>
    </Section>
  );
}

function ChartSection({ el, upd }: { el: ChartElement; upd: (p: Partial<SlideElement>) => void }) {
  const [data, setData] = useState(el.data);
  const save = (d: ChartElement["data"]) => {
    setData(d);
    upd({ data: d } as Partial<ChartElement>);
  };
  const series = el.chart === "pie" ? data.series.slice(0, 1) : data.series;
  return (
    <Section title="Gráfico">
      <label className="sl-field">
        <span>Tipo</span>
        <select className="sl-select" value={el.chart} onChange={(e) => upd({ chart: e.target.value } as Partial<ChartElement>)}>
          <option value="bar">Barras</option>
          <option value="line">Líneas</option>
          <option value="pie">Circular</option>
        </select>
      </label>
      <label className="sl-field">
        <span>Título</span>
        <input type="text" value={el.title ?? ""} onChange={(e) => upd({ title: e.target.value || undefined } as Partial<ChartElement>)} onKeyDown={(e) => e.stopPropagation()} />
      </label>
      <label className="sl-check">
        <input type="checkbox" checked={el.legend !== false} onChange={(e) => upd({ legend: e.target.checked } as Partial<ChartElement>)} /> Leyenda
      </label>
      <div className="sl-chart-grid" onKeyDown={(e) => e.stopPropagation()}>
        <table>
          <thead>
            <tr>
              <th />
              {series.map((s, si) => (
                <th key={si}>
                  <input
                    aria-label={`Nombre de la serie ${si + 1}`}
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
                  <input aria-label={`Categoría ${li + 1}`} value={l} onChange={(e) => setData({ ...data, labels: data.labels.map((x, i) => (i === li ? e.target.value : x)) })} onBlur={() => save(data)} />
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
        <button type="button" className="btn text small" onClick={() => save({ labels: [...data.labels, `Categoría ${data.labels.length + 1}`], series: data.series.map((s) => ({ ...s, values: [...s.values, 0] })) })}>
          + Categoría
        </button>
        {data.labels.length > 1 && (
          <button type="button" className="btn text small" onClick={() => save({ labels: data.labels.slice(0, -1), series: data.series.map((s) => ({ ...s, values: s.values.slice(0, data.labels.length - 1) })) })}>
            − Categoría
          </button>
        )}
        {el.chart !== "pie" && (
          <button type="button" className="btn text small" onClick={() => save({ ...data, series: [...data.series, { name: `Serie ${data.series.length + 1}`, values: data.labels.map(() => 0) }] })}>
            + Serie
          </button>
        )}
        {el.chart !== "pie" && data.series.length > 1 && (
          <button type="button" className="btn text small" onClick={() => save({ ...data, series: data.series.slice(0, -1) })}>
            − Serie
          </button>
        )}
      </div>
    </Section>
  );
}

function AnimSection({ el, slide, store }: { el: SlideElement; slide: Slide; store: DeckStore }) {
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
    <Section title="Animación">
      <select
        className="sl-select"
        aria-label="Animación"
        value={el.anim?.type ?? "none"}
        onChange={(e) => {
          const t = e.target.value as AnimType | "none";
          if (t === "none") set(null);
          else set({ type: t, trigger: el.anim?.trigger ?? "click", order: el.anim?.order ?? animated.length + 1, duration: el.anim?.duration ?? 0.5 });
        }}
      >
        {ANIMS.map((a) => (
          <option key={a.id} value={a.id}>
            {a.name}
          </option>
        ))}
      </select>
      {el.anim && (
        <>
          <select className="sl-select" aria-label="Cuándo" value={el.anim.trigger} onChange={(e) => set({ ...el.anim!, trigger: e.target.value as "click" | "after" })}>
            <option value="click">Al hacer clic</option>
            <option value="after">Después de la anterior</option>
          </select>
          <div className="sl-row">
            <span className="sl-hint">
              Orden {idx + 1} de {animated.length}
            </span>
            <button type="button" className="sl-icon-btn" aria-label="Antes" disabled={idx <= 0} onClick={() => move(-1)}>
              <ArrowUp size={16} />
            </button>
            <button type="button" className="sl-icon-btn" aria-label="Después" disabled={idx >= animated.length - 1} onClick={() => move(1)}>
              <ArrowDown size={16} />
            </button>
          </div>
        </>
      )}
    </Section>
  );
}
