// Editor de Hojas de cálculo: armazón común (EditorShell), barra de fórmulas, rejilla, pestañas, menús,
// atajos, comentarios anclados a celdas, presencia, gráficos, diálogos e IA.

import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type * as Y from "yjs";
import { EditorShell, useCollab, useOfficeShell, userColor, type CommentAnchorAdapter, type MenuDef, type MenuEntry, type OfficeProvider } from "../office";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { MOBILE, useMedia } from "../lib/useMedia";
import { AiIcon } from "../lib/AiIcon";
import { cellName, displayName } from "./engine";
import { initBlankWorkbook, WorkbookModel } from "./model/workbook";
import { SheetController } from "./ui/controller";
import { makeCommands, type DialogKind, type UiHooks } from "./ui/commands";
import { Grid, type GridMenuEvent } from "./ui/Grid";
import { FormulaBar } from "./ui/FormulaBar";
import { Toolbar, FORMAT_CHOICES } from "./ui/Toolbar";
import { SheetTabs } from "./ui/SheetTabs";
import { ChartEditor, ChartsLayer } from "./ui/charts";
import { CondFormatPanel, FilterPopup, FindReplace, FunctionsDialog, ListPopup, LocaleDialog, NamesDialog, NumberFormatDialog, ShortcutsDialog, SizeDialog, SortDialog, ValidationDialog } from "./ui/dialogs";
import { usePeerMarks, usePublishSelection } from "./ui/presence";
import { Floating, MenuList, type CtxItem } from "./ui/widgets";
import { AiDialog, useAiAvailable } from "./ui/AiDialog";
import { printSheet, workbookPreview } from "./io/print";
import "./formats";
import "./sheets.css";

function useWorkbook(provider: OfficeProvider | null, generation: number) {
  const model = useMemo(() => (provider ? new WorkbookModel(provider.doc) : null), [provider, generation]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => model?.destroy(), [model]);
  return model;
}

export function SheetEditor({ id }: { id: string }) {
  const { user } = useAuth();
  const collabUser = useMemo(() => (user ? { name: user.name || user.email, email: user.email, color: userColor(user.email) } : null), [user]);
  const { provider, state } = useCollab(id, collabUser);
  const generation = state?.generation ?? 0;
  const model = useWorkbook(provider, generation);
  const canEdit = !!state && (state.role === "editor" || state.role === "owner");
  const synced = !!state?.synced;
  const version = useSyncExternalStore(
    (l) => (model ? model.subscribe(l) : () => () => {}) as () => void,
    () => model?.version ?? 0,
  );

  // Libro recién creado sin contenido: hoja en blanco.
  useEffect(() => {
    if (!model || !synced || !canEdit) return;
    if (model.sheetIds().length === 0) initBlankWorkbook(model.doc);
  }, [model, synced, canEdit, version]);

  const ready = !!model && synced && model.sheetIds().length > 0;
  const ctl = useMemo(() => (ready && model ? new SheetController(model) : null), [ready, model]);
  if (model) model.canEdit = canEdit;
  if (ctl) ctl.readOnly = !canEdit;

  // Vista previa en texto para Drive (la guarda el servidor en la siguiente compactación).
  useEffect(() => {
    if (!provider || !model || !canEdit || !ready) return;
    const t = window.setTimeout(() => provider.sendControl({ t: "preview", text: workbookPreview(model).slice(0, 1200) }), 3000);
    return () => window.clearTimeout(t);
  }, [provider, model, canEdit, ready, version]);

  if (!ctl || !model) {
    return (
      <EditorShell kind="sheet" itemId={id} provider={provider} state={state} menus={[]}>
        {synced && model && !canEdit && model.sheetIds().length === 0 ? <p className="sh-empty">Esta hoja de cálculo está vacía.</p> : <div className="sh-loading" />}
      </EditorShell>
    );
  }
  return <Workbook key={generation} id={id} provider={provider!} state={state} model={model} ctl={ctl} />;
}

function Workbook({ id, provider, state, model, ctl }: { id: string; provider: OfficeProvider; state: Parameters<typeof EditorShell>[0]["state"]; model: WorkbookModel; ctl: SheetController }) {
  const toast = useToast();
  const mobile = useMedia(MOBILE);
  const touch = useMedia("(pointer: coarse)");
  const ai = useAiAvailable();
  useSyncExternalStore(
    (l) => ctl.subscribe(l),
    () => ctl.version,
  );
  const [dialog, setDialog] = useState<DialogKind | null>(null);
  const [panel, setPanel] = useState<"cond" | { chart: string } | null>(null);
  const [findOpen, setFindOpen] = useState<{ replace: boolean } | null>(null);
  const [menu, setMenu] = useState<(GridMenuEvent & { items: CtxItem[] }) | null>(null);
  const [listPop, setListPop] = useState<{ r: number; c: number; x: number; y: number } | null>(null);
  const [filterPop, setFilterPop] = useState<{ c: number; x: number; y: number } | null>(null);
  const [selChart, setSelChart] = useState<string | null>(null);
  const [showGrid, setShowGrid] = useState(() => localStorage.getItem("rustmail.sheets.grid") !== "0");
  const [comments, setComments] = useState<{ id: string; anchor: string }[]>([]);
  const focusRef = useRef<(() => void) | null>(null);
  const gridBox = useRef<HTMLDivElement>(null);
  const startCommentRef = useRef<() => void>(() => {});

  ctl.notify = toast;
  const focusGrid = useCallback(() => focusRef.current?.(), []);

  const ui: UiHooks = useMemo(
    () => ({
      openDialog: (d) => {
        if (d.t === "find") setFindOpen({ replace: !!d.replace });
        else if (d.t === "cond") setPanel("cond");
        else if (d.t === "chart") setPanel({ chart: d.id });
        else setDialog(d);
      },
      toast,
      startComment: () => startCommentRef.current(),
    }),
    [toast],
  );
  const cmd = useMemo(() => makeCommands(ctl, ui), [ctl, ui]);

  usePublishSelection(ctl, provider.awareness);
  const peers = usePeerMarks(ctl, provider.awareness);

  // Comentarios: ancla = {s: hoja, r: id de fila, c: id de columna}.
  const adapter: CommentAnchorAdapter = useMemo(
    () => ({
      capture: () => {
        const v = ctl.view;
        const { r, c } = ctl.sel.active;
        const anchor = JSON.stringify({ s: ctl.sheetId, r: v.rowIds[r], c: v.colIds[c] });
        const text = v.display(r, c).text;
        return { anchor, quote: `${v.name}!${cellName(r, c)}${text ? ` · ${text.slice(0, 120)}` : ""}` };
      },
      exists: (anchor) => {
        try {
          const a = JSON.parse(anchor) as { s: string; r: string; c: string };
          const v = model.view(a.s);
          return !!v && v.rowIdx.has(a.r) && v.colIdx.has(a.c);
        } catch {
          return false;
        }
      },
      focus: (anchor) => {
        try {
          const a = JSON.parse(anchor) as { s: string; r: string; c: string };
          const v = model.view(a.s);
          const r = v?.rowIdx.get(a.r);
          const c = v?.colIdx.get(a.c);
          if (!v || r === undefined || c === undefined) return;
          ctl.setSheet(a.s);
          ctl.select({ r, c });
        } catch {
          /* ancla ajena */
        }
      },
      highlight: (threads) => setComments(threads),
    }),
    [ctl, model],
  );
  const commentCells = useMemo(() => {
    const set = new Set<string>();
    const v = ctl.view;
    for (const t of comments) {
      try {
        const a = JSON.parse(t.anchor) as { s: string; r: string; c: string };
        if (a.s !== ctl.sheetId) continue;
        const r = v.rowIdx.get(a.r);
        const c = v.colIdx.get(a.c);
        if (r !== undefined && c !== undefined) set.add(`${r}:${c}`);
      } catch {
        /* nada */
      }
    }
    return set;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [comments, ctl.sheetId, model.version]);

  // ---------- Atajos ----------

  const onKeyCommand = (e: KeyboardEvent | React.KeyboardEvent): boolean => {
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (e.altKey && (e.key === "=" || e.code === "Equal") && !mod) {
      cmd.autoSum();
      return true;
    }
    if (!mod) return false;
    if (e.shiftKey) {
      if (k === "z") return cmd.redo(), true;
      if (e.code === "Digit4") return cmd.currency(), true;
      if (e.code === "Digit5") return cmd.percent(), true;
      if (e.code === "Digit1") return cmd.format("#,##0.00"), true;
      if (k === "e") return cmd.align("center"), true;
      if (k === "l") return cmd.align("left"), true;
      if (k === "r") return cmd.align("right"), true;
      if (k === "x") return cmd.strike(), true;
      if (k === ";" || k === ":" || e.code === "Semicolon") return cmd.insertNow(), true;
      return false;
    }
    switch (k) {
      case "z":
        return cmd.undo(), true;
      case "y":
        return cmd.redo(), true;
      case "b":
        return cmd.bold(), true;
      case "i":
        return cmd.italic(), true;
      case "u":
        return cmd.underline(), true;
      case "a":
        return cmd.selectAll(), true;
      case "d":
        return cmd.fillDown(), true;
      case "r":
        return cmd.fillRight(), true;
      case "f":
        return setFindOpen({ replace: false }), true;
      case "h":
        return setFindOpen({ replace: true }), true;
      case ";":
        return cmd.insertToday(), true;
      case "\\":
        return cmd.clearFormats(), true;
      case "/":
        return setDialog({ t: "shortcuts" }), true;
    }
    return false;
  };

  // ---------- Menús ----------

  const fmtItems: MenuEntry[] = [
    ...FORMAT_CHOICES.map((f) => ({ label: f.label, onClick: () => cmd.format(f.nf) })),
    "sep" as const,
    { label: "Formato personalizado…", onClick: () => setDialog({ t: "numfmt" }) },
  ];
  const ro = ctl.readOnly;
  const v = ctl.view;
  const fr = v.frozenRows;
  const fc = v.frozenCols;
  const nRows = ctl.selectedRows().length;
  const nCols = ctl.selectedCols().length;
  const rowsLabel = nRows > 1 ? `${nRows} filas` : "una fila";
  const colsLabel = nCols > 1 ? `${nCols} columnas` : "una columna";
  const menus: MenuDef[] = [
    {
      id: "edit",
      label: "Editar",
      items: [
        { label: "Deshacer", shortcut: "Ctrl+Z", onClick: cmd.undo, disabled: ro },
        { label: "Rehacer", shortcut: "Ctrl+Y", onClick: cmd.redo, disabled: ro },
        "sep",
        { label: "Cortar", shortcut: "Ctrl+X", onClick: cmd.cut, disabled: ro },
        { label: "Copiar", shortcut: "Ctrl+C", onClick: cmd.copy },
        { label: "Pegar", shortcut: "Ctrl+V", onClick: cmd.paste, disabled: ro },
        { label: "Pegar solo valores", shortcut: "Ctrl+Mayús+V", onClick: cmd.pasteValues, disabled: ro },
        "sep",
        { label: "Buscar y reemplazar", shortcut: "Ctrl+H", onClick: () => setFindOpen({ replace: true }) },
        "sep",
        { label: "Borrar valores", shortcut: "Supr", onClick: cmd.clearValues, disabled: ro },
        { label: `Eliminar ${rowsLabel}`, onClick: cmd.deleteRows, disabled: ro },
        { label: `Eliminar ${colsLabel}`, onClick: cmd.deleteCols, disabled: ro },
      ],
    },
    {
      id: "view",
      label: "Ver",
      items: [
        {
          label: "Inmovilizar",
          submenu: [
            { label: "Sin filas", checked: fr === 0, onClick: () => cmd.freezeRows(0), disabled: ro },
            { label: "1 fila", checked: fr === 1, onClick: () => cmd.freezeRows(1), disabled: ro },
            { label: "2 filas", checked: fr === 2, onClick: () => cmd.freezeRows(2), disabled: ro },
            { label: `Hasta la fila ${ctl.sel.active.r + 1}`, onClick: () => cmd.freezeRows(ctl.sel.active.r + 1), disabled: ro },
            "sep",
            { label: "Sin columnas", checked: fc === 0, onClick: () => cmd.freezeCols(0), disabled: ro },
            { label: "1 columna", checked: fc === 1, onClick: () => cmd.freezeCols(1), disabled: ro },
            { label: "2 columnas", checked: fc === 2, onClick: () => cmd.freezeCols(2), disabled: ro },
            { label: `Hasta la columna ${cellName(0, ctl.sel.active.c).replace(/\d+$/, "")}`, onClick: () => cmd.freezeCols(ctl.sel.active.c + 1), disabled: ro },
          ],
        },
        {
          label: "Cuadrícula",
          checked: showGrid,
          onClick: () => {
            localStorage.setItem("rustmail.sheets.grid", showGrid ? "0" : "1");
            setShowGrid(!showGrid);
          },
        },
        "sep",
        { label: `Ocultar ${rowsLabel}`, onClick: cmd.hideRows, disabled: ro },
        { label: `Ocultar ${colsLabel}`, onClick: cmd.hideCols, disabled: ro },
        { label: "Mostrar filas ocultas de la selección", onClick: cmd.unhideRows, disabled: ro },
        { label: "Mostrar columnas ocultas de la selección", onClick: cmd.unhideCols, disabled: ro },
      ],
    },
    {
      id: "insert",
      label: "Insertar",
      items: [
        { label: `Insertar ${rowsLabel} encima`, onClick: cmd.insertRowsAbove, disabled: ro },
        { label: `Insertar ${rowsLabel} debajo`, onClick: cmd.insertRowsBelow, disabled: ro },
        { label: `Insertar ${colsLabel} a la izquierda`, onClick: cmd.insertColsLeft, disabled: ro },
        { label: `Insertar ${colsLabel} a la derecha`, onClick: cmd.insertColsRight, disabled: ro },
        { label: "Hoja nueva", onClick: () => ctl.setSheet(model.addSheet()), disabled: ro },
        "sep",
        { label: "Gráfico", onClick: () => cmd.insertChart(), disabled: ro },
        {
          label: "Función",
          disabled: ro,
          submenu: [
            ...["SUM", "AVERAGE", "COUNT", "MAX", "MIN", "IF", "VLOOKUP", "XLOOKUP", "SUMIF", "CONCAT", "TODAY"].map((f) => ({ label: model.lang === "es" ? displayNameEs(f) : f, onClick: () => cmd.insertFunction(f) })),
            "sep" as const,
            { label: "Todas las funciones…", onClick: () => setDialog({ t: "functions" }) },
          ],
        },
        { label: "Casilla de verificación", onClick: cmd.insertCheckbox, disabled: ro },
        { label: "Desplegable", onClick: () => setDialog({ t: "validation", preset: "list" }), disabled: ro },
        { label: "Comentario", shortcut: "Ctrl+Alt+M", onClick: () => startCommentRef.current() },
        "sep",
        { label: "Fecha de hoy", shortcut: "Ctrl+;", onClick: cmd.insertToday, disabled: ro },
        { label: "Hora actual", shortcut: "Ctrl+Mayús+;", onClick: cmd.insertNow, disabled: ro },
      ],
    },
    {
      id: "format",
      label: "Formato",
      items: [
        { label: "Número", submenu: fmtItems, disabled: ro },
        {
          label: "Texto",
          disabled: ro,
          submenu: [
            { label: "Negrita", shortcut: "Ctrl+B", onClick: cmd.bold },
            { label: "Cursiva", shortcut: "Ctrl+I", onClick: cmd.italic },
            { label: "Subrayado", shortcut: "Ctrl+U", onClick: cmd.underline },
            { label: "Tachado", shortcut: "Ctrl+Mayús+X", onClick: cmd.strike },
          ],
        },
        {
          label: "Alineación",
          disabled: ro,
          submenu: [
            { label: "Izquierda", shortcut: "Ctrl+Mayús+L", onClick: () => cmd.align("left") },
            { label: "Centro", shortcut: "Ctrl+Mayús+E", onClick: () => cmd.align("center") },
            { label: "Derecha", shortcut: "Ctrl+Mayús+R", onClick: () => cmd.align("right") },
            "sep",
            { label: "Arriba", onClick: () => cmd.valign("top") },
            { label: "En medio", onClick: () => cmd.valign("middle") },
            { label: "Abajo", onClick: () => cmd.valign(undefined) },
          ],
        },
        {
          label: "Ajuste",
          disabled: ro,
          submenu: [
            { label: "Desbordar", onClick: () => cmd.wrap(undefined) },
            { label: "Ajustar", onClick: () => cmd.wrap("wrap") },
            { label: "Recortar", onClick: () => cmd.wrap("clip") },
          ],
        },
        {
          label: "Combinar celdas",
          disabled: ro,
          submenu: [
            { label: "Combinar todo", onClick: () => cmd.merge("all") },
            { label: "Combinar horizontalmente", onClick: () => cmd.merge("rows") },
            { label: "Combinar verticalmente", onClick: () => cmd.merge("cols") },
            { label: "Separar", onClick: cmd.unmerge },
          ],
        },
        { label: "Formato condicional", onClick: () => setPanel("cond") },
        "sep",
        { label: "Borrar formato", shortcut: "Ctrl+\\", onClick: cmd.clearFormats, disabled: ro },
        "sep",
        { label: "Alto de fila…", onClick: () => setDialog({ t: "rowSize", axis: "row" }), disabled: ro },
        { label: "Ancho de columna…", onClick: () => setDialog({ t: "rowSize", axis: "col" }), disabled: ro },
      ],
    },
    {
      id: "data",
      label: "Datos",
      items: [
        { label: "Ordenar hoja (A → Z)", onClick: cmd.sortSheetAsc, disabled: ro },
        { label: "Ordenar hoja (Z → A)", onClick: cmd.sortSheetDesc, disabled: ro },
        { label: "Ordenar intervalo…", onClick: () => setDialog({ t: "sort" }), disabled: ro },
        "sep",
        { label: v.filter ? "Quitar filtro" : "Crear un filtro", onClick: cmd.toggleFilter, disabled: ro },
        { label: "Validación de datos…", onClick: () => setDialog({ t: "validation" }), disabled: ro },
        { label: "Intervalos con nombre…", onClick: () => setDialog({ t: "names" }) },
        "sep",
        { label: "Quitar duplicados", onClick: cmd.removeDuplicates, disabled: ro },
        { label: "Recortar espacios", onClick: cmd.trimSpaces, disabled: ro },
        {
          label: "Dividir texto en columnas",
          disabled: ro,
          submenu: [
            { label: "Detectar automáticamente", onClick: () => cmd.splitText("auto") },
            { label: "Coma", onClick: () => cmd.splitText(",") },
            { label: "Punto y coma", onClick: () => cmd.splitText(";") },
            { label: "Espacio", onClick: () => cmd.splitText(" ") },
          ],
        },
      ],
    },
    {
      id: "tools",
      label: "Herramientas",
      items: [
        { label: "Generar fórmula", icon: <AiIcon size={15} />, hidden: !ai, disabled: ro, onClick: () => setDialog({ t: "ai", mode: "formula" }) },
        { label: "Analizar datos", icon: <AiIcon size={15} />, hidden: !ai, onClick: () => setDialog({ t: "ai", mode: "analyze" }) },
        { label: "Rellenar columna", icon: <AiIcon size={15} />, hidden: !ai, disabled: ro, onClick: () => setDialog({ t: "ai", mode: "fill" }) },
        ...(ai ? ["sep" as const] : []),
        { label: "Todas las funciones…", onClick: () => setDialog({ t: "functions" }) },
        { label: "Configuración regional…", onClick: () => setDialog({ t: "locale" }) },
        { label: "Combinaciones de teclas", shortcut: "Ctrl+/", onClick: () => setDialog({ t: "shortcuts" }) },
      ],
    },
  ];

  // ---------- Menú contextual ----------

  const openContext = (e: GridMenuEvent) => {
    const items: CtxItem[] =
      e.area === "row"
        ? [
            { label: `Insertar ${rowsLabel} encima`, onClick: cmd.insertRowsAbove, disabled: ro },
            { label: `Insertar ${rowsLabel} debajo`, onClick: cmd.insertRowsBelow, disabled: ro },
            { label: `Eliminar ${rowsLabel}`, onClick: cmd.deleteRows, disabled: ro },
            "sep",
            { label: `Ocultar ${rowsLabel}`, onClick: cmd.hideRows, disabled: ro },
            { label: "Mostrar filas ocultas", onClick: cmd.unhideRows, disabled: ro },
            { label: "Alto de fila…", onClick: () => setDialog({ t: "rowSize", axis: "row" }), disabled: ro },
            "sep",
            { label: "Borrar fila", onClick: cmd.clearValues, disabled: ro },
          ]
        : e.area === "col"
          ? [
              { label: `Insertar ${colsLabel} a la izquierda`, onClick: cmd.insertColsLeft, disabled: ro },
              { label: `Insertar ${colsLabel} a la derecha`, onClick: cmd.insertColsRight, disabled: ro },
              { label: `Eliminar ${colsLabel}`, onClick: cmd.deleteCols, disabled: ro },
              "sep",
              { label: "Ordenar hoja (A → Z)", onClick: cmd.sortSheetAsc, disabled: ro },
              { label: "Ordenar hoja (Z → A)", onClick: cmd.sortSheetDesc, disabled: ro },
              "sep",
              { label: `Ocultar ${colsLabel}`, onClick: cmd.hideCols, disabled: ro },
              { label: "Mostrar columnas ocultas", onClick: cmd.unhideCols, disabled: ro },
              { label: "Ancho de columna…", onClick: () => setDialog({ t: "rowSize", axis: "col" }), disabled: ro },
            ]
          : [
              { label: "Cortar", shortcut: "Ctrl+X", onClick: cmd.cut, disabled: ro },
              { label: "Copiar", shortcut: "Ctrl+C", onClick: cmd.copy },
              { label: "Pegar", shortcut: "Ctrl+V", onClick: cmd.paste, disabled: ro },
              { label: "Pegar solo valores", shortcut: "Ctrl+Mayús+V", onClick: cmd.pasteValues, disabled: ro },
              "sep",
              { label: `Insertar ${rowsLabel} encima`, onClick: cmd.insertRowsAbove, disabled: ro },
              { label: `Insertar ${colsLabel} a la izquierda`, onClick: cmd.insertColsLeft, disabled: ro },
              { label: `Eliminar ${rowsLabel}`, onClick: cmd.deleteRows, disabled: ro },
              { label: `Eliminar ${colsLabel}`, onClick: cmd.deleteCols, disabled: ro },
              "sep",
              { label: "Ordenar intervalo (A → Z)", onClick: cmd.sortAsc, disabled: ro },
              { label: "Ordenar intervalo (Z → A)", onClick: cmd.sortDesc, disabled: ro },
              "sep",
              { label: "Comentar", shortcut: "Ctrl+Alt+M", onClick: () => startCommentRef.current() },
              { label: "Insertar gráfico", onClick: () => cmd.insertChart(), disabled: ro },
              { label: "Desplegable", onClick: () => setDialog({ t: "validation", preset: "list" }), disabled: ro },
              { label: "Casilla de verificación", onClick: cmd.insertCheckbox, disabled: ro },
              { label: "Formato condicional", onClick: () => setPanel("cond") },
              "sep",
              { label: "Borrar valores", onClick: cmd.clearValues, disabled: ro },
              { label: "Borrar formato", onClick: cmd.clearFormats, disabled: ro },
            ];
    setMenu({ ...e, items });
  };

  const onPrint = useCallback(() => {
    ctl.commitEdit();
    printSheet(model, ctl.sheetId);
  }, [ctl, model]);

  const closeDialog = () => {
    setDialog(null);
    focusGrid();
  };

  const headerExtra = ai ? (
    <button type="button" className="icon-btn" aria-label="IA: generar fórmula o analizar datos" title="IA: generar fórmula o analizar datos" onClick={() => setDialog({ t: "ai", mode: ro ? "analyze" : "formula" })}>
      <AiIcon size={20} />
    </button>
  ) : undefined;

  return (
    <EditorShell
      kind="sheet"
      itemId={id}
      provider={provider}
      state={state}
      menus={menus}
      fileExtra={[{ label: "Configuración de la hoja de cálculo", onClick: () => setDialog({ t: "locale" }) }]}
      exportApp={() => ({ model, sheetId: ctl.sheetId })}
      onPrint={onPrint}
      toolbar={<Toolbar ctl={ctl} cmd={cmd} ui={ui} compact={mobile} onPrint={onPrint} />}
      headerExtra={headerExtra}
      comments={adapter}
      renderPreview={(doc) => <ReadOnlyWorkbook doc={doc} />}
    >
      <ShellBridge onStartComment={(fn) => (startCommentRef.current = fn)} />
      <div className="sh-root">
        <FormulaBar ctl={ctl} focusGrid={focusGrid} />
        <div className="sh-main">
          <div className="sh-gridbox" ref={gridBox}>
            <Grid
              ctl={ctl}
              peers={peers}
              comments={commentCells}
              dark={false}
              showGrid={showGrid}
              touch={touch}
              focusRef={focusRef}
              onContextMenu={openContext}
              onOpenList={(r, c, at) => {
                const box = gridBox.current!.getBoundingClientRect();
                setListPop({ r, c, x: box.left + at.x, y: box.top + at.y });
              }}
              onOpenFilter={(c, at) => {
                const box = gridBox.current!.getBoundingClientRect();
                setFilterPop({ c, x: box.left + at.x, y: box.top + at.y });
              }}
              onKeyCommand={onKeyCommand}
              overlay={(L) => <ChartsLayer ctl={ctl} L={L} dark={false} selected={selChart} onSelect={setSelChart} onEdit={(cid) => setPanel({ chart: cid })} />}
            />
            {findOpen && (
              <FindReplace
                ctl={ctl}
                replace={findOpen.replace}
                onClose={() => {
                  setFindOpen(null);
                  focusGrid();
                }}
              />
            )}
          </div>
          {panel === "cond" && <CondFormatPanel ctl={ctl} onClose={() => setPanel(null)} />}
          {panel && typeof panel === "object" && <ChartEditor ctl={ctl} id={panel.chart} onClose={() => setPanel(null)} />}
        </div>
        <SheetTabs ctl={ctl} toast={toast} />
      </div>
      {menu && (
        <Floating at={{ x: menu.x, y: menu.y }} onClose={() => setMenu(null)} label="Menú contextual">
          <MenuList items={menu.items} close={() => setMenu(null)} />
        </Floating>
      )}
      {listPop && <ListPopup ctl={ctl} r={listPop.r} c={listPop.c} at={{ x: listPop.x, y: listPop.y }} onClose={() => setListPop(null)} />}
      {filterPop && v.filter && <FilterPopup ctl={ctl} c={filterPop.c} at={{ x: filterPop.x, y: filterPop.y }} onClose={() => setFilterPop(null)} />}
      {dialog?.t === "numfmt" && <NumberFormatDialog ctl={ctl} onClose={closeDialog} />}
      {dialog?.t === "validation" && <ValidationDialog ctl={ctl} onClose={closeDialog} />}
      {dialog?.t === "sort" && <SortDialog ctl={ctl} onClose={closeDialog} />}
      {dialog?.t === "names" && <NamesDialog ctl={ctl} onClose={closeDialog} />}
      {dialog?.t === "locale" && <LocaleDialog ctl={ctl} onClose={closeDialog} />}
      {dialog?.t === "functions" && <FunctionsDialog ctl={ctl} onClose={closeDialog} onInsert={cmd.insertFunction} />}
      {dialog?.t === "shortcuts" && <ShortcutsDialog onClose={closeDialog} />}
      {dialog?.t === "rowSize" && <SizeDialog ctl={ctl} axis={dialog.axis} onClose={closeDialog} />}
      {dialog?.t === "ai" && <AiDialog ctl={ctl} mode={dialog.mode} onClose={closeDialog} />}
    </EditorShell>
  );
}

/** Da acceso a `startComment` del armazón (solo existe dentro de EditorShell). */
function ShellBridge({ onStartComment }: { onStartComment: (fn: () => void) => void }) {
  const shell = useOfficeShell();
  onStartComment(shell.startComment);
  return null;
}

function displayNameEs(fn: string) {
  return displayName(fn, "es");
}

/** Vista de solo lectura de una versión anterior. */
export function ReadOnlyWorkbook({ doc }: { doc: Y.Doc }) {
  const model = useMemo(() => new WorkbookModel(doc), [doc]);
  useEffect(() => () => model.destroy(), [model]);
  const ctl = useMemo(() => {
    if (!model.sheetIds().length) return null;
    const c = new SheetController(model);
    c.readOnly = true;
    return c;
  }, [model]);
  useSyncExternalStore(
    (l) => (ctl ? ctl.subscribe(l) : () => {}),
    () => ctl?.version ?? 0,
  );
  model.canEdit = false;
  if (!ctl) return <p className="sh-empty">Esta versión está vacía.</p>;
  return (
    <div className="sh-root sh-preview">
      <div className="sh-main">
        <div className="sh-gridbox">
          <Grid
            ctl={ctl}
            peers={[]}
            comments={new Set()}
            dark={false}
            showGrid
            touch={false}
            onContextMenu={() => {}}
            onOpenList={() => {}}
            onOpenFilter={() => {}}
            onKeyCommand={(e) => {
              const mod = e.ctrlKey || e.metaKey;
              if (mod && e.key.toLowerCase() === "a") {
                ctl.selectAll();
                return true;
              }
              return false;
            }}
            overlay={(L) => <ChartsLayer ctl={ctl} L={L} dark={false} selected={null} onSelect={() => {}} onEdit={() => {}} />}
          />
        </div>
      </div>
      <SheetTabs ctl={ctl} toast={() => {}} />
    </div>
  );
}
