// Sheet tabs (add, rename, reorder by dragging, duplicate, colour, hide, delete)
// and selection summary (sum, average, count).

import { useMemo, useState } from "react";
import { ChevronDown, Menu as MenuIcon, Plus } from "lucide-react";
import { formatValue, isError } from "../engine";
import type { SheetController } from "./controller";
import { ColorPalette, Floating, MenuList, type CtxItem } from "./widgets";
import { useT } from "../i18n";

export function SheetTabs({ ctl, toast }: { ctl: SheetController; toast: (m: string) => void }) {
  const t = useT();
  const model = ctl.model;
  const sheets = model.sheetList();
  const [renaming, setRenaming] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ id: string; x: number; y: number } | null>(null);
  const [color, setColor] = useState<{ id: string; x: number; y: number } | null>(null);
  const [all, setAll] = useState<{ x: number; y: number } | null>(null);
  const [drag, setDrag] = useState<string | null>(null);
  const ro = ctl.readOnly;

  const rename = (id: string, name: string) => {
    const err = model.renameSheet(id, name);
    if (err) toast(err);
    setRenaming(null);
  };

  const items = (id: string): CtxItem[] => {
    const idx = sheets.findIndex((s) => s.id === id);
    const s = sheets[idx];
    return [
      { label: t("action.delete"), disabled: ro || sheets.filter((x) => !x.hidden).length <= 1, onClick: () => (model.deleteSheet(id) ? undefined : toast(t("tabs.needOneVisible"))) },
      { label: t("tabs.duplicate"), disabled: ro, onClick: () => { const n = model.duplicateSheet(id); if (n) ctl.setSheet(n); } },
      { label: t("tabs.rename"), disabled: ro, onClick: () => setRenaming(id) },
      { label: t("tabs.changeColor"), disabled: ro, onClick: () => setColor({ id, x: menu?.x ?? 100, y: (menu?.y ?? 100) - 260 }) },
      { label: s?.hidden ? t("tabs.show") : t("tabs.hide"), disabled: ro, onClick: () => { model.setSheetProp(id, "hidden", !s?.hidden); if (!s?.hidden && ctl.sheetId === id) ctl.setSheet(sheets.find((x) => !x.hidden && x.id !== id)!.id); } },
      "sep",
      { label: t("tabs.moveLeft"), disabled: ro || idx <= 0, onClick: () => model.moveSheet(id, idx - 1) },
      { label: t("tabs.moveRight"), disabled: ro || idx >= sheets.length - 1, onClick: () => model.moveSheet(id, idx + 1) },
    ];
  };

  return (
    <div className="sh-tabs" role="tablist" aria-label={t("tabs.sheets")}>
      {!ro && (
        <button
          type="button"
          className="ofc-tb"
          aria-label={t("tabs.add")}
          title={t("tabs.add")}
          onClick={() => {
            const id = model.addSheet();
            ctl.setSheet(id);
          }}
        >
          <Plus size={18} />
        </button>
      )}
      <button type="button" className="ofc-tb" aria-label={t("tabs.all")} title={t("tabs.all")} onClick={(e) => { const r = e.currentTarget.getBoundingClientRect(); setAll({ x: r.left, y: r.top - 8 }); }}>
        <MenuIcon size={18} />
      </button>
      <div className="sh-tabs-list">
        {sheets
          .filter((s) => !s.hidden)
          .map((s) => {
            const on = s.id === ctl.sheetId;
            return (
              <div
                key={s.id}
                role="tab"
                aria-selected={on}
                tabIndex={0}
                className={"sh-tab" + (on ? " on" : "") + (drag === s.id ? " dragging" : "")}
                style={s.color ? { boxShadow: `inset 0 -3px 0 ${s.color}` } : undefined}
                draggable={!ro && renaming !== s.id}
                onDragStart={(e) => {
                  setDrag(s.id);
                  e.dataTransfer.effectAllowed = "move";
                  e.dataTransfer.setData("text/x-rustmail-sheet", s.id);
                }}
                onDragEnd={() => setDrag(null)}
                onDragOver={(e) => {
                  if (drag) e.preventDefault();
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  if (drag && drag !== s.id) model.moveSheet(drag, sheets.findIndex((x) => x.id === s.id));
                  setDrag(null);
                }}
                onClick={() => ctl.setSheet(s.id)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") ctl.setSheet(s.id);
                }}
                onDoubleClick={() => !ro && setRenaming(s.id)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  ctl.setSheet(s.id);
                  setMenu({ id: s.id, x: e.clientX, y: e.clientY - 8 });
                }}
              >
                {renaming === s.id ? (
                  <input
                    className="sh-tab-input"
                    aria-label={t("tabs.name")}
                    defaultValue={s.name}
                    autoFocus
                    onFocus={(e) => e.target.select()}
                    onBlur={(e) => rename(s.id, e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") rename(s.id, e.currentTarget.value);
                      if (e.key === "Escape") setRenaming(null);
                      e.stopPropagation();
                    }}
                  />
                ) : (
                  <span>{s.name}</span>
                )}
                <button
                  type="button"
                  className="sh-tab-menu"
                  aria-label={t("tabs.optionsFor", { name: s.name })}
                  onClick={(e) => {
                    e.stopPropagation();
                    ctl.setSheet(s.id);
                    const r = e.currentTarget.getBoundingClientRect();
                    setMenu({ id: s.id, x: r.left, y: r.top - 8 });
                  }}
                >
                  <ChevronDown size={14} />
                </button>
              </div>
            );
          })}
      </div>
      <SelectionSummary ctl={ctl} />
      {menu && (
        <Floating at={{ x: menu.x, y: menu.y }} onClose={() => setMenu(null)} label={t("tabs.options")}>
          <MenuList items={items(menu.id)} close={() => setMenu(null)} />
        </Floating>
      )}
      {color && (
        <Floating at={{ x: color.x, y: Math.max(8, color.y) }} onClose={() => setColor(null)} label={t("tabs.tabColor")}>
          <ColorPalette
            value={sheets.find((s) => s.id === color.id)?.color}
            onPick={(c) => {
              model.setSheetProp(color.id, "color", c);
              setColor(null);
            }}
          />
        </Floating>
      )}
      {all && (
        <Floating at={{ x: all.x, y: Math.max(8, all.y - Math.min(400, sheets.length * 34 + 16)) }} onClose={() => setAll(null)} label={t("tabs.all")}>
          <MenuList
            close={() => setAll(null)}
            items={sheets.map((s) => ({
              label: s.hidden ? t("tabs.hiddenName", { name: s.name }) : s.name,
              checked: s.id === ctl.sheetId,
              onClick: () => {
                if (s.hidden) model.setSheetProp(s.id, "hidden", false);
                ctl.setSheet(s.id);
              },
            }))}
          />
        </Floating>
      )}
    </div>
  );
}

function SelectionSummary({ ctl }: { ctl: SheetController }) {
  const t = useT();
  const v = ctl.view;
  const model = ctl.model;
  const key = JSON.stringify(ctl.sel.ranges) + ctl.sheetId + model.engine.version;
  const sum = useMemo(() => {
    let n = 0;
    let count = 0;
    let total = 0;
    let numeric = 0;
    let cells = 0;
    const used = v.usedBounds();
    for (const r of ctl.sel.ranges) {
      for (let i = r.r1; i <= Math.min(r.r2, used.rows - 1); i++)
        for (let j = r.c1; j <= Math.min(r.c2, used.cols - 1); j++) {
          if (++cells > 2_000_000) break;
          const x = v.value(i, j);
          if (x === null || x === "") continue;
          count++;
          if (typeof x === "number" && !isError(x)) {
            numeric++;
            total += x;
          }
        }
      n++;
    }
    void n;
    return { count, total, numeric };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  const single = ctl.sel.ranges.length === 1 && ctl.range.r1 === ctl.range.r2 && ctl.range.c1 === ctl.range.c2;
  if (single || !sum.count) return <div className="sh-summary" />;
  const nf = v.style(ctl.sel.active.r, ctl.sel.active.c).nf;
  const fmt = (x: number) => formatValue(x, nf, model.fmtLocale).text;
  return (
    <div className="sh-summary" aria-live="polite">
      {sum.numeric > 0 ? (
        <>
          <span>{t("summary.sum", { value: fmt(sum.total) })}</span>
          <span className="sh-hide-mobile">{t("summary.average", { value: fmt(sum.total / sum.numeric) })}</span>
          <span className="sh-hide-mobile">{t("summary.count", { n: sum.count })}</span>
        </>
      ) : (
        <span>{t("summary.count", { n: sum.count })}</span>
      )}
    </div>
  );
}
