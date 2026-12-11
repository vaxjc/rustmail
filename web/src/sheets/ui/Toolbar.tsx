// Spreadsheets toolbar.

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
import { PRESET_FORMATS, displayName, formatValue } from "../engine";
import { useT, type SheetsKey as TKey } from "../i18n";
import type { Commands, UiHooks } from "./commands";
import type { SheetController } from "./controller";
import { ColorPalette, DropButton, MenuList, type CtxItem } from "./widgets";

export const FONTS = ["Arial", "Calibri", "Cambria", "Courier New", "Georgia", "Helvetica", "Times New Roman", "Trebuchet MS", "Verdana", "system-ui"];
const SIZES = [6, 7, 8, 9, 10, 11, 12, 14, 18, 24, 36];

export const FORMAT_CHOICES: { labelKey: TKey; nf?: string; sample: number }[] = [
  { labelKey: "nf.auto", nf: undefined, sample: 1234.5 },
  { labelKey: "nf.plainText", nf: PRESET_FORMATS.text, sample: 1234.5 },
  { labelKey: "nf.number", nf: PRESET_FORMATS.number, sample: 1234.5 },
  { labelKey: "nf.integer", nf: PRESET_FORMATS.integer, sample: 1234.5 },
  { labelKey: "nf.percent", nf: PRESET_FORMATS.percent, sample: 0.1234 },
  { labelKey: "nf.scientific", nf: PRESET_FORMATS.scientific, sample: 1234.5 },
  { labelKey: "nf.currencyEur", nf: PRESET_FORMATS.currency, sample: 1234.5 },
  { labelKey: "nf.currencyUsd", nf: PRESET_FORMATS.currencyUsd, sample: 1234.5 },
  { labelKey: "nf.accounting", nf: PRESET_FORMATS.accounting, sample: -1234.5 },
  { labelKey: "nf.date", nf: PRESET_FORMATS.date, sample: 46367 },
  { labelKey: "nf.longDate", nf: PRESET_FORMATS.longDate, sample: 46367 },
  { labelKey: "nf.time", nf: PRESET_FORMATS.time, sample: 0.6115 },
  { labelKey: "nf.dateTime", nf: PRESET_FORMATS.dateTime, sample: 46367.6115 },
  { labelKey: "nf.duration", nf: PRESET_FORMATS.duration, sample: 1.25 },
];

const BORDER_MODES: { id: string; labelKey: TKey }[] = [
  { id: "all", labelKey: "border.all" },
  { id: "outer", labelKey: "border.outer" },
  { id: "inner", labelKey: "border.inner" },
  { id: "horizontal", labelKey: "border.horizontal" },
  { id: "vertical", labelKey: "border.vertical" },
  { id: "top", labelKey: "border.top" },
  { id: "bottom", labelKey: "border.bottom" },
  { id: "left", labelKey: "border.left" },
  { id: "right", labelKey: "border.right" },
  { id: "none", labelKey: "border.none" },
];

export function Toolbar({ ctl, cmd, ui, compact, onPrint }: { ctl: SheetController; cmd: Commands; ui: UiHooks; compact: boolean; onPrint: () => void }) {
  const t = useT();
  const st = ctl.styleOfActive();
  const ro = ctl.readOnly;
  const loc = ctl.model.fmtLocale;
  const m = ctl.view.mergeAt(ctl.sel.active.r, ctl.sel.active.c);
  const formatItems: CtxItem[] = [
    ...FORMAT_CHOICES.map((f) => ({
      label: `${t(f.labelKey)}${f.nf !== PRESET_FORMATS.text ? "  ·  " + formatValue(f.sample, f.nf, loc).text : ""}`,
      checked: (st.nf ?? undefined) === f.nf,
      onClick: () => cmd.format(f.nf),
    })),
    "sep",
    { label: t("fmt.custom"), onClick: () => ui.openDialog({ t: "numfmt" }) },
  ];
  const tb = (label: string, icon: React.ReactNode, onClick: () => void, on?: boolean, hideCompact?: boolean, always?: boolean) =>
    compact && hideCompact ? null : (
      <button type="button" className={"ofc-tb" + (on ? " on" : "")} aria-label={label} title={label} aria-pressed={on} disabled={ro && !always} onMouseDown={(e) => e.preventDefault()} onClick={onClick}>
        {icon}
      </button>
    );
  return (
    <>
      {tb(t("tb.undo"), <Undo2 size={17} />, cmd.undo)}
      {tb(t("tb.redo"), <Redo2 size={17} />, cmd.redo)}
      {tb(t("tb.print"), <Printer size={17} />, onPrint, false, true, true)}
      <span className="ofc-tb-sep" />
      {tb(t("tb.currency"), <Euro size={17} />, cmd.currency, false, true)}
      {tb(t("tb.percent"), <Percent size={17} />, cmd.percent, false, true)}
      {!compact && (
        <>
          <button type="button" className="ofc-tb sh-tb-text" title={t("tb.decDecimals")} aria-label={t("tb.decDecimals")} disabled={ro} onMouseDown={(e) => e.preventDefault()} onClick={() => cmd.decimals(-1)}>
            .0←
          </button>
          <button type="button" className="ofc-tb sh-tb-text" title={t("tb.incDecimals")} aria-label={t("tb.incDecimals")} disabled={ro} onMouseDown={(e) => e.preventDefault()} onClick={() => cmd.decimals(1)}>
            .00→
          </button>
        </>
      )}
      <DropButton label={t("tb.numberFormat")} icon={<span className="sh-tb-text">123</span>} disabled={ro}>
        {(close) => <MenuList items={formatItems} close={close} />}
      </DropButton>
      <span className="ofc-tb-sep" />
      {!compact && (
        <DropButton label={t("tb.font")} icon={<span className="sh-tb-font">{st.ff ?? "Arial"}</span>} disabled={ro}>
          {(close) => <MenuList close={close} items={FONTS.map((f) => ({ label: f, checked: (st.ff ?? "Arial") === f, onClick: () => cmd.style({ ff: f === "Arial" ? undefined : f }) }))} />}
        </DropButton>
      )}
      <DropButton label={t("tb.fontSize")} icon={<span className="sh-tb-text">{st.fs ?? 10}</span>} disabled={ro}>
        {(close) => <MenuList close={close} items={SIZES.map((s) => ({ label: String(s), checked: (st.fs ?? 10) === s, onClick: () => cmd.style({ fs: s === 10 ? undefined : s }) }))} />}
      </DropButton>
      <span className="ofc-tb-sep" />
      {tb(t("tb.bold"), <Bold size={17} />, cmd.bold, !!st.b)}
      {tb(t("tb.italic"), <Italic size={17} />, cmd.italic, !!st.i)}
      {tb(t("tb.underline"), <Underline size={17} />, cmd.underline, !!st.u, true)}
      {tb(t("fmt.strike"), <Strikethrough size={17} />, cmd.strike, !!st.st, true)}
      <DropButton label={t("tb.textColor")} icon={<span className="sh-colorbtn"><Type size={16} /><i style={{ background: st.fc ?? "#000" }} /></span>} disabled={ro}>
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
      <DropButton label={t("tb.fillColor")} icon={<span className="sh-colorbtn"><PaintBucket size={16} /><i style={{ background: st.bg ?? "transparent" }} /></span>} disabled={ro}>
        {(close) => (
          <ColorPalette
            value={st.bg}
            resetLabel={t("tb.noFill")}
            onPick={(c) => {
              cmd.style({ bg: c });
              close();
            }}
          />
        )}
      </DropButton>
      <DropButton label={t("tb.borders")} icon={<Grid3x3 size={17} />} disabled={ro}>
        {(close) => <BorderPicker ctl={ctl} close={close} />}
      </DropButton>
      <DropButton label={t("fmt.merge")} icon={<TableCellsMerge size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: t("fmt.mergeAll"), onClick: () => cmd.merge("all") },
              { label: t("fmt.mergeH"), onClick: () => cmd.merge("rows") },
              { label: t("fmt.mergeV"), onClick: () => cmd.merge("cols") },
              { label: t("fmt.unmerge"), onClick: cmd.unmerge, disabled: !m },
            ]}
          />
        )}
      </DropButton>
      <span className="ofc-tb-sep" />
      <DropButton label={t("tb.halign")} icon={st.ha === "center" ? <AlignCenter size={17} /> : st.ha === "right" ? <AlignRight size={17} /> : <AlignLeft size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: t("fmt.left"), icon: <AlignLeft size={15} />, checked: st.ha === "left", onClick: () => cmd.align("left") },
              { label: t("fmt.center"), icon: <AlignCenter size={15} />, checked: st.ha === "center", onClick: () => cmd.align("center") },
              { label: t("fmt.right"), icon: <AlignRight size={15} />, checked: st.ha === "right", onClick: () => cmd.align("right") },
              { label: t("tb.autoAlign"), checked: !st.ha, onClick: () => cmd.align(undefined) },
            ]}
          />
        )}
      </DropButton>
      {!compact && (
        <DropButton label={t("tb.valign")} icon={st.va === "top" ? <AlignVerticalJustifyStart size={17} /> : st.va === "middle" ? <AlignVerticalJustifyCenter size={17} /> : <AlignVerticalJustifyEnd size={17} />} disabled={ro}>
          {(close) => (
            <MenuList
              close={close}
              items={[
                { label: t("fmt.top"), checked: st.va === "top", onClick: () => cmd.valign("top") },
                { label: t("fmt.center"), checked: st.va === "middle", onClick: () => cmd.valign("middle") },
                { label: t("fmt.bottom"), checked: !st.va || st.va === "bottom", onClick: () => cmd.valign(undefined) },
              ]}
            />
          )}
        </DropButton>
      )}
      <DropButton label={t("tb.wrap")} icon={<WrapText size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: t("fmt.overflow"), checked: !st.wrap, onClick: () => cmd.wrap(undefined) },
              { label: t("fmt.wrap"), checked: st.wrap === "wrap", onClick: () => cmd.wrap("wrap") },
              { label: t("fmt.clip"), checked: st.wrap === "clip", onClick: () => cmd.wrap("clip") },
            ]}
          />
        )}
      </DropButton>
      <span className="ofc-tb-sep" />
      {tb(t("tb.comment"), <MessageSquarePlus size={17} />, ui.startComment, false, true)}
      {tb(t("insert.insertChart"), <BarChart3 size={17} />, () => cmd.insertChart(), false, true)}
      {tb(t("data.createFilter"), <Filter size={17} />, cmd.toggleFilter, !!ctl.view.filter)}
      <DropButton label={t("tb.functions")} icon={<Sigma size={17} />} disabled={ro}>
        {(close) => (
          <MenuList
            close={close}
            items={[
              { label: displayName("SUM", ctl.model.lang), onClick: () => cmd.autoSum("SUM") },
              { label: displayName("AVERAGE", ctl.model.lang), onClick: () => cmd.autoSum("AVERAGE") },
              { label: displayName("COUNT", ctl.model.lang), onClick: () => cmd.autoSum("COUNT") },
              { label: displayName("MAX", ctl.model.lang), onClick: () => cmd.autoSum("MAX") },
              { label: displayName("MIN", ctl.model.lang), onClick: () => cmd.autoSum("MIN") },
              "sep",
              { label: t("insert.allFunctions"), onClick: () => ui.openDialog({ t: "functions" }) },
            ]}
          />
        )}
      </DropButton>
    </>
  );
}

function BorderPicker({ ctl, close }: { ctl: SheetController; close: () => void }) {
  const t = useT();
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
          <button type="button" key={b.id} className="sh-border-btn" title={t(b.labelKey)} aria-label={t(b.labelKey)} onClick={() => apply(b.id)}>
            <BorderGlyph mode={b.id} />
          </button>
        ))}
      </div>
      <div className="sh-borders-opts">
        <label>
          {t("border.style")}
          <select defaultValue={saved.s} onChange={(e) => save({ ...saved, s: e.target.value })}>
            <option value="thin">{t("border.thin")}</option>
            <option value="medium">{t("border.medium")}</option>
            <option value="thick">{t("border.thick")}</option>
            <option value="dashed">{t("border.dashed")}</option>
            <option value="dotted">{t("border.dotted")}</option>
            <option value="double">{t("border.double")}</option>
          </select>
        </label>
        <label>
          {t("border.color")}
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
