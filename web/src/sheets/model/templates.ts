// Plantillas: presupuesto, lista de tareas, factura, control de gastos y horario.

import type { CellData, SheetData, WorkbookData } from "../io/build";
import type { Raw, Style } from "./types";

const HEAD: Style = { b: true, bg: "#1a73e8", fc: "#ffffff", va: "middle" };
const TITLE: Style = { b: true, fs: 16 };
const EUR = '#,##0.00 "€"';
const thin = { s: "thin", c: "#bdc1c6" };
const BOX: Style = { bt: thin, bb: thin, bl: thin, br: thin };

function grid(rows: (Raw | null | { v: Raw; s?: Style })[][], base: Style = {}, at = { r: 0, c: 0 }): CellData[] {
  const out: CellData[] = [];
  rows.forEach((row, i) =>
    row.forEach((x, j) => {
      if (x === null) return;
      const cell = typeof x === "object" ? x : { v: x };
      const st = { ...base, ...(cell.s ?? {}) };
      out.push({ r: at.r + i, c: at.c + j, raw: cell.v === "" ? undefined : cell.v, style: Object.keys(st).length ? st : undefined });
    }),
  );
  return out;
}
const h = (v: string): { v: Raw; s: Style } => ({ v, s: HEAD });

export interface TemplateDef {
  id: string;
  name: string;
  build: () => WorkbookData;
}

function budget(): WorkbookData {
  const items: [string, string, number, number][] = [
    ["Ingresos", "Nómina", 2100, 2100],
    ["Ingresos", "Otros ingresos", 150, 90],
    ["Vivienda", "Alquiler o hipoteca", 750, 750],
    ["Vivienda", "Luz, agua y gas", 120, 134.5],
    ["Alimentación", "Supermercado", 350, 382.2],
    ["Transporte", "Abono y combustible", 90, 76],
    ["Ocio", "Restaurantes y salidas", 120, 158],
    ["Ahorro", "Fondo de emergencia", 300, 300],
  ];
  const cells: CellData[] = [
    { r: 0, c: 0, raw: "Presupuesto mensual", style: TITLE },
    ...grid([[h("Categoría"), h("Concepto"), h("Previsto"), h("Real"), h("Diferencia")]], {}, { r: 2, c: 0 }),
  ];
  items.forEach(([cat, con, p, real], i) => {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: cat }, { r, c: 1, raw: con }, { r, c: 2, raw: p, style: { nf: EUR } }, { r, c: 3, raw: real, style: { nf: EUR } }, { r, c: 4, raw: `=D${r + 1}-C${r + 1}`, style: { nf: EUR } });
  });
  const last = 3 + items.length;
  cells.push(
    { r: last + 1, c: 1, raw: "Ingresos", style: { b: true } },
    { r: last + 1, c: 3, raw: `=SUMIF(A4:A${last},"Ingresos",D4:D${last})`, style: { nf: EUR, b: true } },
    { r: last + 2, c: 1, raw: "Gastos", style: { b: true } },
    { r: last + 2, c: 3, raw: `=SUMIF(A4:A${last},"<>Ingresos",D4:D${last})`, style: { nf: EUR, b: true } },
    { r: last + 3, c: 1, raw: "Saldo", style: { b: true } },
    { r: last + 3, c: 3, raw: `=D${last + 2}-D${last + 3}`, style: { nf: EUR, b: true, bt: { s: "medium", c: "#000000" } } },
  );
  const sheet: SheetData = {
    name: "Presupuesto",
    cells,
    colWidths: { 0: 130, 1: 200, 2: 110, 3: 110, 4: 110 },
    frozenRows: 3,
    condFormats: [{ rect: { r1: 3, c1: 4, r2: last - 1, c2: 4 }, rule: { type: "cell", op: "lt", a: "0" }, style: { fc: "#c5221f" } }],
    charts: [{ type: "column", rect: { r1: 2, c1: 1, r2: last - 1, c2: 3 }, at: { r: 2, c: 6 }, headers: true, legend: true, w: 460, h: 280, title: "Previsto y real" }],
  };
  return { sheets: [sheet] };
}

function todo(): WorkbookData {
  const tasks: [string, string, string, number, boolean][] = [
    ["Preparar la reunión de equipo", "Ana", "En curso", 46370, false],
    ["Revisar el contrato", "Luis", "Pendiente", 46373, false],
    ["Enviar la factura de noviembre", "Marta", "Hecho", 46360, true],
    ["Actualizar la web", "Ana", "Pendiente", 46380, false],
  ];
  const cells: CellData[] = [{ r: 0, c: 0, raw: "Lista de tareas", style: TITLE }, ...grid([[h("Hecho"), h("Tarea"), h("Responsable"), h("Estado"), h("Fecha límite")]], {}, { r: 2, c: 0 })];
  tasks.forEach(([t, who, st, d, done], i) => {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: done }, { r, c: 1, raw: t }, { r, c: 2, raw: who }, { r, c: 3, raw: st }, { r, c: 4, raw: d, style: { nf: "dd/mm/yyyy" } });
  });
  for (let r = 3 + tasks.length; r < 23; r++) cells.push({ r, c: 0, raw: false });
  return {
    sheets: [
      {
        name: "Tareas",
        cells,
        colWidths: { 0: 60, 1: 280, 2: 130, 3: 110, 4: 110 },
        frozenRows: 3,
        validations: [
          { rect: { r1: 3, c1: 0, r2: 22, c2: 0 }, rule: { type: "checkbox" } },
          { rect: { r1: 3, c1: 3, r2: 22, c2: 3 }, rule: { type: "list", values: ["Pendiente", "En curso", "Hecho"], strict: true } },
        ],
        condFormats: [
          { rect: { r1: 3, c1: 0, r2: 22, c2: 4 }, rule: { type: "formula", f: "=$A4=TRUE" }, style: { st: true, fc: "#80868b" } },
          { rect: { r1: 3, c1: 3, r2: 22, c2: 3 }, rule: { type: "text", op: "eq", a: "En curso" }, style: { bg: "#fce8b2" } },
        ],
      },
    ],
  };
}

function invoice(): WorkbookData {
  const cells: CellData[] = [
    { r: 0, c: 0, raw: "FACTURA", style: { b: true, fs: 20, fc: "#1a73e8" } },
    { r: 1, c: 0, raw: "Tu empresa S. L." },
    { r: 2, c: 0, raw: "NIF: B00000000" },
    { r: 0, c: 3, raw: "Número", style: { b: true } },
    { r: 0, c: 4, raw: "2026-001" },
    { r: 1, c: 3, raw: "Fecha", style: { b: true } },
    { r: 1, c: 4, raw: "=TODAY()", style: { nf: "dd/mm/yyyy" } },
    { r: 2, c: 3, raw: "Vencimiento", style: { b: true } },
    { r: 2, c: 4, raw: "=E2+30", style: { nf: "dd/mm/yyyy" } },
    { r: 4, c: 0, raw: "Cliente", style: { b: true } },
    { r: 5, c: 0, raw: "Nombre del cliente" },
    ...grid([[h("Concepto"), h(""), h("Cantidad"), h("Precio"), h("Importe")]], {}, { r: 7, c: 0 }),
  ];
  const lines: [string, number, number][] = [
    ["Consultoría", 10, 60],
    ["Diseño", 1, 450],
    ["Mantenimiento mensual", 1, 90],
  ];
  for (let i = 0; i < 8; i++) {
    const r = 8 + i;
    const l = lines[i];
    if (l) cells.push({ r, c: 0, raw: l[0] }, { r, c: 2, raw: l[1] }, { r, c: 3, raw: l[2], style: { nf: EUR } });
    cells.push({ r, c: 4, raw: `=IF(C${r + 1}="","",C${r + 1}*D${r + 1})`, style: { nf: EUR } });
  }
  cells.push(
    { r: 17, c: 3, raw: "Base imponible", style: { b: true } },
    { r: 17, c: 4, raw: "=SUM(E9:E16)", style: { nf: EUR } },
    { r: 18, c: 3, raw: "IVA (21 %)", style: { b: true } },
    { r: 18, c: 4, raw: "=ROUND(E18*21%,2)", style: { nf: EUR } },
    { r: 19, c: 3, raw: "Total", style: { b: true, fs: 12 } },
    { r: 19, c: 4, raw: "=E18+E19", style: { nf: EUR, b: true, fs: 12, bt: { s: "medium", c: "#000000" } } },
    { r: 21, c: 0, raw: "Forma de pago: transferencia bancaria.", style: { i: true, fc: "#5f6368" } },
  );
  const merges = Array.from({ length: 9 }, (_, i) => ({ r1: 7 + i, c1: 0, r2: 7 + i, c2: 1 }));
  for (const c of cells) if (c.r >= 8 && c.r <= 15) c.style = { ...(c.style ?? {}), ...BOX };
  return { sheets: [{ name: "Factura", cells, merges, colWidths: { 0: 180, 1: 120, 2: 90, 3: 120, 4: 120 } }] };
}

function expenses(): WorkbookData {
  const rows: [number, string, string, number, string][] = [
    [46357, "Supermercado", "Alimentación", 64.3, "Tarjeta"],
    [46358, "Gasolina", "Transporte", 55, "Tarjeta"],
    [46360, "Cine", "Ocio", 18, "Efectivo"],
    [46362, "Farmacia", "Salud", 12.4, "Tarjeta"],
    [46365, "Cena con amigos", "Ocio", 42, "Bizum"],
    [46366, "Supermercado", "Alimentación", 81.75, "Tarjeta"],
  ];
  const cells: CellData[] = [{ r: 0, c: 0, raw: "Control de gastos", style: TITLE }, ...grid([[h("Fecha"), h("Concepto"), h("Categoría"), h("Importe"), h("Pago")]], {}, { r: 2, c: 0 })];
  rows.forEach(([d, con, cat, imp, pay], i) => {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: d, style: { nf: "dd/mm/yyyy" } }, { r, c: 1, raw: con }, { r, c: 2, raw: cat }, { r, c: 3, raw: imp, style: { nf: EUR } }, { r, c: 4, raw: pay });
  });
  const cats = ["Alimentación", "Transporte", "Ocio", "Salud", "Vivienda", "Otros"];
  cells.push(...grid([[h("Categoría"), h("Total")]], {}, { r: 2, c: 6 }));
  cats.forEach((c, i) => {
    cells.push({ r: 3 + i, c: 6, raw: c }, { r: 3 + i, c: 7, raw: `=SUMIF($C$4:$C$500,G${4 + i},$D$4:$D$500)`, style: { nf: EUR } });
  });
  cells.push({ r: 10, c: 6, raw: "Total", style: { b: true } }, { r: 10, c: 7, raw: "=SUM(H4:H9)", style: { b: true, nf: EUR } });
  return {
    sheets: [
      {
        name: "Gastos",
        cells,
        frozenRows: 3,
        colWidths: { 0: 100, 1: 200, 2: 130, 3: 100, 4: 100, 6: 130, 7: 110 },
        validations: [
          { rect: { r1: 3, c1: 2, r2: 499, c2: 2 }, rule: { type: "list", values: cats, strict: false } },
          { rect: { r1: 3, c1: 4, r2: 499, c2: 4 }, rule: { type: "list", values: ["Tarjeta", "Efectivo", "Bizum", "Transferencia"] } },
        ],
        charts: [{ type: "pie", rect: { r1: 2, c1: 6, r2: 8, c2: 7 }, at: { r: 12, c: 6 }, headers: true, legend: true, w: 380, h: 280, title: "Gastos por categoría" }],
      },
    ],
  };
}

function schedule(): WorkbookData {
  const days = ["Lunes", "Martes", "Miércoles", "Jueves", "Viernes"];
  const cells: CellData[] = [{ r: 0, c: 0, raw: "Horario semanal", style: TITLE }, ...grid([[h("Hora"), ...days.map(h)]], { ha: "center" }, { r: 2, c: 0 })];
  for (let i = 0; i < 12; i++) {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: (8 + i) / 24, style: { nf: "hh:mm", b: true, ha: "center", bg: "#f1f3f4" } });
    for (let c = 1; c <= 5; c++) cells.push({ r, c, style: { ...BOX, ha: "center", wrap: "wrap" } });
  }
  const set = (r: number, c: number, v: string, bg: string) => {
    const cell = cells.find((x) => x.r === r && x.c === c);
    if (cell) {
      cell.raw = v;
      cell.style = { ...(cell.style ?? {}), bg };
    }
  };
  set(4, 1, "Reunión de equipo", "#c6dafc");
  set(6, 3, "Formación", "#b7e1cd");
  set(9, 5, "Revisión semanal", "#fce8b2");
  return { sheets: [{ name: "Horario", cells, frozenRows: 3, frozenCols: 1, colWidths: { 0: 70, 1: 150, 2: 150, 3: 150, 4: 150, 5: 150 }, rowHeights: Object.fromEntries(Array.from({ length: 12 }, (_, i) => [3 + i, 32])) }] };
}

export const TEMPLATES: TemplateDef[] = [
  { id: "blank", name: "En blanco", build: () => ({ sheets: [{ name: "Hoja 1", cells: [] }] }) },
  { id: "budget", name: "Presupuesto", build: budget },
  { id: "todo", name: "Lista de tareas", build: todo },
  { id: "invoice", name: "Factura", build: invoice },
  { id: "expenses", name: "Control de gastos", build: expenses },
  { id: "schedule", name: "Horario", build: schedule },
];
