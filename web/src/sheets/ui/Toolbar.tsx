// Barra de herramientas de Hojas de cálculo.

import {
  AlignCenter,
  AlignLeft,
  AlignRight,
  AlignVerticalJustifyCenter,
  AlignVerticalJustifyEnd,
  AlignVerticalJustifyStart,
  BarChart3,
  Bold,
  Euro,
  Filter,
  Grid3x3,
  Italic,
  MessageSquarePlus,
  PaintBucket,
  Percent,
  Printer,
  Redo2,
  Sigma,
  Strikethrough,
  TableCellsMerge,
  Type,
  Underline,
  Undo2,
  WrapText,
} from "lucide-react";
import { useState } from "react";
import { PRESET_FORMATS, formatValue } from "../engine";
import type { Commands, UiHooks } from "./commands";
import type { SheetController } from "./controller";
import { ColorPalette, DropButton, MenuList, type CtxItem } from "./widgets";

export const FONTS = ["Arial", "Calibri", "Cambria", "Courier New", "Georgia", "Helvetica", "Times New Roman", "Trebuchet MS", "Verdana", "system-ui"];
const SIZES = [6, 7, 8, 9, 10, 11, 12, 14, 18, 24, 36];

export const FORMAT_CHOICES: { label: string; nf?: string; sample: number }[] = [
  { label: "Automático", nf: undefined, sample: 1234.5 },
  { label: "Texto sin formato", nf: PRESET_FORMATS.text, sample: 1234.5 },
  { label: "Número", nf: PRESET_FORMATS.number, sample: 1234.5 },
  { label: "Número entero", nf: PRESET_FORMATS.integer, sample: 1234.5 },
  { label: "Porcentaje", nf: PRESET_FORMATS.percent, sample: 0.1234 },
  { label: "Científico", nf: PRESET_FORMATS.scientific, sample: 1234.5 },
  { label: "Moneda (€)", nf: PRESET_FORMATS.currency, sample: 1234.5 },
  { label: "Moneda ($)", nf: PRESET_FORMATS.currencyUsd, sample: 1234.5 },
  { label: "Contabilidad", nf: PRESET_FORMATS.accounting, sample: -1234.5 },
  { label: "Fecha", nf: PRESET_FORMATS.date, sample: 46367 },
  { label: "Fecha larga", nf: PRESET_FORMATS.longDate, sample: 46367 },
  { label: "Hora", nf: PRESET_FORMATS.time, sample: 0.6115 },
  { label: "Fecha y hora", nf: PRESET_FORMATS.dateTime, sample: 46367.6115 },
  { label: "Duración", nf: PRESET_FORMATS.duration, sample: 1.25 },
];

const BORDER_MODES: { id: string; label: string }[] = [
  { id: "all", label: "Todos los bordes" },
  { id: "outer", label: "Bordes exteriores" },
  { id: "inner", label: "Bordes interiores" },
  { id: "horizontal", label: "Interiores horizontales" },
  { id: "vertical", label: "Interiores verticales" },
  { id: "top", label: "Borde superior" },
  { id: "bottom", label: "Borde inferior" },
  { id: "left", label: "Borde izquierdo" },
  { id: "right", label: "Borde derecho" },
  { id: "none", label: "Sin bordes" },
];

export function Toolbar({ ctl, cmd, ui, compact, onPrint }: { ctl: SheetController; cmd: Commands; ui: UiHooks; compact: boolean; onPrint: () => void }) {
  const st = ctl.styleOfActive();
  const ro = ctl.readOnly;
  const loc = ctl.model.fmtLocale;
  const m = ctl.view.mergeAt(ctl.sel.active.r, ctl.sel.active.c);
  const formatItems: CtxItem[] = [
    ...FORMAT_CHOICES.map((f) => ({
      label: `${f.label}${f.nf !== PRESET_FORMATS.text ? "  ·  " + formatValue(f.sample, f.nf, loc).text : ""}`,
      checked: (st.nf ?? undefined) === f.nf,
      onClick: () => cmd.format(f.nf),
    })),
    "sep",
    { label: "Formato personalizado…", onClick: () => ui.openDialog({ t: "numfmt" }) },
  ];
  const tb = (label: string, icon: React.ReactNode, onClick: () => void, on?: boolean, hideCompact?: boolean) =>
    compact && hideCompact ? null : (
      <button type="button" className={"ofc-tb" + (on ? " on" : "")} aria-label={label} title={label} aria-pressed={on} disabled={ro && label !== "Imprimir"} onMouseDown={(e) => e.preventDefault()} onClick={onClick}>
        {icon}
      </button>
    );
  return (
    <>
      {tb("Deshacer (Ctrl+Z)", <Undo2 size={17} />, cmd.undo)}
      {tb("Rehacer (Ctrl+Y)", <Redo2 size={17} />, cmd.redo)}
      {tb("Imprimir", <Printer size={17} />, onPrint, false, true)}
      <span className="ofc-tb-sep" />
      {tb("Formato de moneda", <Euro size={17} />, cmd.currency, false, true)}
      {tb("Formato de porcentaje", <Percent size={17} />, cmd.percent, false, true)}
      {!compact && (
        <>
          <button type="button" className="ofc-tb sh-tb-text" title="Reducir decimales" aria-label="Reducir decimales" disabled={ro} onMouseDown={(e) => e.preventDefault()} onClick={() => cmd.decimals(-1)}>
            .0←
          </button>
          <button type="button" className="ofc-tb sh-tb-text" title="Aumentar decimales" aria-label="Aumentar decimales" disabled={ro} onMouseDown={(e) => e.preventDefault()} onClick={() => cmd.decimals(1)}>
            .00→
          </button>
        </>
      )}
      <DropButton label="Formato de número" icon={<span className="sh-tb-text">123</span>} disabled={ro}>
        {(close) => <MenuList items={formatItems} close={close} />}
      </DropButton>
      <span className="ofc-tb-sep" />
      {!compact && (
        <DropButton label="Fuente" icon={<span className="sh-tb-font">{st.ff ?? "Arial"}</span>} disabled={ro}>
          {(close) => <MenuList close={close} items={FONTS.map((f) => ({ label: f, checked: (st.ff ?? "Arial") === f, onClick: () => cmd.style({ ff: f === "Arial" ? undefined : f }) }))} />}
        </DropButton>
      )}
      <DropButton label="Tamaño de fuente" icon={<span className="sh-tb-text">{st.fs ?? 10}</span>} disabled={ro}>
        {(close) => <MenuList close={close} items={SIZES.map((s) => ({ label: String(s), checked: (st.fs ?? 10) === s, onClick: () => cmd.style({ fs: s === 10 ? undefined : s }) }))} />}
      </DropButton>
      <span className="ofc-tb-sep" />
      {tb("Negrita (Ctrl+B)", <Bold size={17} />, cmd.bold, !!st.b)}
      {tb("Cursiva (Ctrl+I)", <Italic size={17} />, cmd.italic, !!st.i)}
      {tb("Subrayado (Ctrl+U)", <Underline size={17} />, cmd.underline, !!st.u, true)}
      {tb("Tachado", <Strikethrough size={17} />, cmd.strike, !!st.st, true)}
      <DropButton label="Color del texto" icon={<span className="sh-colorbtn"><Type size={16} /><i style={{ background: st.fc ?? "#000" }} /></span>} disabled={ro}>
        {(close) => (
          <ColorPalette
            value={st.fc}
            onPick={(c) => {
              cmd.style({ fc: c });
              close();
            }}
          />
        )}
      </DropButton>
      <DropButton label="Color de relleno" icon={<span className="sh-colorbtn"><PaintBucket size={16} /><i style={{ background: st.bg ?? "transparent" }} /></span>} disabled={ro}>
        {(close) => (
          <ColorPalette
            value={st.bg}
            resetLabel="Sin relleno"
            onPick={(c) => {
              cmd.style({ bg: c });
              close();
            }}
          />
        )}
      </DropButton>
      <DropButton label="Bordes" icon={<Grid3x3 size={17} />} disabled={ro}>
        {(close) => <BorderPicker ctl={ctl} close={close} />}
      </DropButton>
      <DropButton label="Combinar celdas" icon={<TableCellsMerge size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: "Combinar todo", onClick: () => cmd.merge("all") },
              { label: "Combinar horizontalmente", onClick: () => cmd.merge("rows") },
              { label: "Combinar verticalmente", onClick: () => cmd.merge("cols") },
              { label: "Separar", onClick: cmd.unmerge, disabled: !m },
            ]}
          />
        )}
      </DropButton>
      <span className="ofc-tb-sep" />
      <DropButton label="Alineación horizontal" icon={st.ha === "center" ? <AlignCenter size={17} /> : st.ha === "right" ? <AlignRight size={17} /> : <AlignLeft size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: "Izquierda", icon: <AlignLeft size={15} />, checked: st.ha === "left", onClick: () => cmd.align("left") },
              { label: "Centro", icon: <AlignCenter size={15} />, checked: st.ha === "center", onClick: () => cmd.align("center") },
              { label: "Derecha", icon: <AlignRight size={15} />, checked: st.ha === "right", onClick: () => cmd.align("right") },
              { label: "Automática", checked: !st.ha, onClick: () => cmd.align(undefined) },
            ]}
          />
        )}
      </DropButton>
      {!compact && (
        <DropButton label="Alineación vertical" icon={st.va === "top" ? <AlignVerticalJustifyStart size={17} /> : st.va === "middle" ? <AlignVerticalJustifyCenter size={17} /> : <AlignVerticalJustifyEnd size={17} />} disabled={ro}>
          {(close) => (
            <MenuList
              close={close}
              items={[
                { label: "Arriba", checked: st.va === "top", onClick: () => cmd.valign("top") },
                { label: "Centro", checked: st.va === "middle", onClick: () => cmd.valign("middle") },
                { label: "Abajo", checked: !st.va || st.va === "bottom", onClick: () => cmd.valign(undefined) },
              ]}
            />
          )}
        </DropButton>
      )}
      <DropButton label="Ajuste de texto" icon={<WrapText size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: "Desbordar", checked: !st.wrap, onClick: () => cmd.wrap(undefined) },
              { label: "Ajustar", checked: st.wrap === "wrap", onClick: () => cmd.wrap("wrap") },
              { label: "Recortar", checked: st.wrap === "clip", onClick: () => cmd.wrap("clip") },
            ]}
          />
        )}
      </DropButton>
      <span className="ofc-tb-sep" />
      {tb("Insertar comentario (Ctrl+Alt+M)", <MessageSquarePlus size={17} />, ui.startComment, false, true)}
      {tb("Insertar gráfico", <BarChart3 size={17} />, () => cmd.insertChart(), false, true)}
      {tb("Crear un filtro", <Filter size={17} />, cmd.toggleFilter, !!ctl.view.filter)}
      <DropButton label="Funciones" icon={<Sigma size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: "SUMA", onClick: () => cmd.autoSum("SUM") },
              { label: "PROMEDIO", onClick: () => cmd.autoSum("AVERAGE") },
              { label: "CONTAR", onClick: () => cmd.autoSum("COUNT") },
              { label: "MAX", onClick: () => cmd.autoSum("MAX") },
              { label: "MIN", onClick: () => cmd.autoSum("MIN") },
              "sep",
              { label: "Todas las funciones…", onClick: () => ui.openDialog({ t: "functions" }) },
            ]}
          />
        )}
      </DropButton>
    </>
  );
}

function BorderPicker({ ctl, close }: { ctl: SheetController; close: () => void }) {
  const model = ctl.model;
  const key = "rustmail.sheets.border";
  const [saved, setSaved] = useState<{ s: string; c: string }>(() => {
    try {
      return JSON.parse(localStorage.getItem(key) ?? "") as { s: string; c: string };
    } catch {
      return { s: "thin", c: "#000000" };
    }
  });
  const apply = (mode: string) => {
    if (ctl.readOnly) return;
    for (const r of ctl.sel.ranges) model.setBorders(ctl.sheetId, r, mode, saved);
    close();
  };
  const save = (b: { s: string; c: string }) => {
    setSaved(b);
    localStorage.setItem(key, JSON.stringify(b));
  };
  return (
    <div className="sh-borders">
      <div className="sh-borders-grid">
        {BORDER_MODES.map((b) => (
          <button type="button" key={b.id} className="sh-border-btn" title={b.label} aria-label={b.label} onClick={() => apply(b.id)}>
            <BorderGlyph mode={b.id} />
          </button>
        ))}
      </div>
      <div className="sh-borders-opts">
        <label>
          Estilo
          <select defaultValue={saved.s} onChange={(e) => save({ ...saved, s: e.target.value })}>
            <option value="thin">Fino</option>
            <option value="medium">Medio</option>
            <option value="thick">Grueso</option>
            <option value="dashed">Discontinuo</option>
            <option value="dotted">Punteado</option>
            <option value="double">Doble</option>
          </select>
        </label>
        <label>
          Color
          <input type="color" defaultValue={saved.c} onChange={(e) => save({ ...saved, c: e.target.value })} />
        </label>
      </div>
    </div>
  );
}

function BorderGlyph({ mode }: { mode: string }) {
  const on = "currentColor";
  const off = "#c4c7c5";
  const has = (side: string) => {
    switch (mode) {
      case "all":
        return true;
      case "outer":
        return ["t", "b", "l", "r"].includes(side);
      case "inner":
        return side === "h" || side === "v";
      case "horizontal":
        return side === "h";
      case "vertical":
        return side === "v";
      case "top":
        return side === "t";
      case "bottom":
        return side === "b";
      case "left":
        return side === "l";
      case "right":
        return side === "r";
    }
    return false;
  };
  return (
    <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true">
      <line x1="1" y1="1.5" x2="17" y2="1.5" stroke={has("t") ? on : off} strokeWidth={has("t") ? 2 : 1} strokeDasharray={has("t") ? undefined : "1 2"} />
      <line x1="1" y1="16.5" x2="17" y2="16.5" stroke={has("b") ? on : off} strokeWidth={has("b") ? 2 : 1} strokeDasharray={has("b") ? undefined : "1 2"} />
      <line x1="1.5" y1="1" x2="1.5" y2="17" stroke={has("l") ? on : off} strokeWidth={has("l") ? 2 : 1} strokeDasharray={has("l") ? undefined : "1 2"} />
      <line x1="16.5" y1="1" x2="16.5" y2="17" stroke={has("r") ? on : off} strokeWidth={has("r") ? 2 : 1} strokeDasharray={has("r") ? undefined : "1 2"} />
      <line x1="1" y1="9" x2="17" y2="9" stroke={has("h") ? on : off} strokeWidth={has("h") ? 2 : 1} strokeDasharray={has("h") ? undefined : "1 2"} />
      <line x1="9" y1="1" x2="9" y2="17" stroke={has("v") ? on : off} strokeWidth={has("v") ? 2 : 1} strokeDasharray={has("v") ? undefined : "1 2"} />
    </svg>
  );
}
