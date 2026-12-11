import { describe, expect, it } from "vitest";
import * as Y from "yjs";
import { writeWorkbook, readWorkbook, workbookUpdate, type WorkbookData } from "./build";
import { exportXlsx, importXlsx, _test } from "./xlsx";
import { importDelimited, exportDelimited, detectDelimiter } from "./csv";
import { TEMPLATES } from "../model/templates";
import { WorkbookModel, initBlankWorkbook } from "../model/workbook";
import { CondEvaluator } from "../model/condfmt";
import { inSpanish } from "../../lib/i18n/test-utils";

const sample: WorkbookData = {
  sheets: [
    {
      name: "Ventas",
      cells: [
        { r: 0, c: 0, raw: "Producto", style: { b: true, bg: "#1a73e8", fc: "#ffffff" } },
        { r: 0, c: 1, raw: "Importe", style: { b: true } },
        { r: 1, c: 0, raw: "Lápiz" },
        { r: 1, c: 1, raw: 1.5, style: { nf: '#,##0.00 "€"' } },
        { r: 2, c: 0, raw: "Cuaderno" },
        { r: 2, c: 1, raw: 3.25, style: { nf: '#,##0.00 "€"', bt: { s: "thin", c: "#000000" } } },
        { r: 3, c: 0, raw: "Total", style: { i: true, ha: "right" } },
        { r: 3, c: 1, raw: "=SUM(B2:B3)" },
        { r: 4, c: 1, raw: "=XLOOKUP(\"Lápiz\",A2:A3,B2:B3)" },
        { r: 5, c: 0, raw: 46367, style: { nf: "dd/mm/yyyy" } },
        { r: 5, c: 1, raw: true },
      ],
      colWidths: { 0: 160 },
      rowHeights: { 0: 30 },
      merges: [{ r1: 7, c1: 0, r2: 7, c2: 2 }],
      frozenRows: 1,
      validations: [{ rect: { r1: 1, c1: 2, r2: 3, c2: 2 }, rule: { type: "list", values: ["Sí", "No"], strict: true } }],
    },
    { name: "Resumen", cells: [{ r: 0, c: 0, raw: "=Ventas!B4*2" }, { r: 1, c: 0, raw: "=Total" }] },
  ],
  names: { Total: "Ventas!$B$4" },
};

function docFrom(data: WorkbookData) {
  const doc = new Y.Doc();
  writeWorkbook(doc, data);
  return doc;
}

describe("flat workbook ↔ Y.Doc", () => {
  it("calculates on load", () => {
    const { sheets, model } = readWorkbook(docFrom(sample));
    const v = sheets[0].cells.find((c) => c.r === 3 && c.c === 1)!;
    expect(v.value).toBe(4.75);
    expect(sheets[0].cells.find((c) => c.r === 4 && c.c === 1)!.value).toBe(1.5);
    expect(sheets[1].cells.find((c) => c.r === 0)!.value).toBe(9.5);
    expect(sheets[1].cells.find((c) => c.r === 1)!.value).toBe(4.75);
    expect(sheets[0].frozenRows).toBe(1);
    model.destroy();
  });
  it("all templates build and calculate without name errors", () => {
    for (const t of TEMPLATES) {
      const doc = new Y.Doc();
      Y.applyUpdate(doc, workbookUpdate(t.build()));
      const { sheets, model } = readWorkbook(doc);
      expect(sheets.length).toBeGreaterThan(0);
      for (const s of sheets) for (const c of s.cells) expect(String(c.text)).not.toMatch(/#(NAME|¿NOMBRE)/);
      model.destroy();
    }
  });
});

describe("xlsx", () => {
  it("_xlfn prefixes", () => {
    expect(_test.toXlsxFormula('=XLOOKUP("a",A1:A2,B1:B2)+SUM(1)')).toBe('_xlfn.XLOOKUP("a",A1:A2,B1:B2)+SUM(1)');
    expect(_test.toXlsxFormula('="XLOOKUP(x)"')).toBe('"XLOOKUP(x)"');
    expect(_test.fromXlsxFormula("_xlfn.XLOOKUP(1,A:A,B:B)")).toBe("=XLOOKUP(1,A:A,B:B)");
  });
  it("round trip keeps sheets, formulas, formats, merges and widths", async () => {
    const blob = await exportXlsx(docFrom(sample));
    expect(blob.size).toBeGreaterThan(1000);
    const data = await importXlsx(await blob.arrayBuffer());
    expect(data.sheets.map((s) => s.name)).toEqual(["Ventas", "Resumen"]);
    const s0 = data.sheets[0];
    const at = (r: number, c: number) => s0.cells.find((x) => x.r === r && x.c === c);
    expect(at(0, 0)?.raw).toBe("Producto");
    expect(at(0, 0)?.style?.b).toBe(true);
    expect(at(0, 0)?.style?.bg).toBe("#1a73e8");
    expect(at(0, 0)?.style?.fc).toBe("#ffffff");
    expect(at(1, 1)?.raw).toBe(1.5);
    expect(at(1, 1)?.style?.nf).toBe('#,##0.00 "€"');
    expect(at(2, 1)?.style?.bt?.s).toBe("thin");
    expect(at(3, 0)?.style?.ha).toBe("right");
    expect(at(3, 1)?.raw).toBe("=SUM(B2:B3)");
    expect(at(4, 1)?.raw).toBe('=XLOOKUP("Lápiz",A2:A3,B2:B3)');
    expect(at(5, 0)?.raw).toBe(46367);
    expect(at(5, 1)?.raw).toBe(true);
    expect(s0.merges).toEqual([{ r1: 7, c1: 0, r2: 7, c2: 2 }]);
    expect(Math.abs((s0.colWidths?.[0] ?? 0) - 160)).toBeLessThanOrEqual(2);
    expect(s0.frozenRows).toBe(1);
    expect(s0.validations?.[0]?.rule).toMatchObject({ type: "list", values: ["Sí", "No"] });
    expect(data.sheets[1].cells[0].raw).toBe("=Ventas!B4*2");
    expect(data.names?.Total).toContain("B$4");
    // And it recalculates the same.
    const { sheets, model } = readWorkbook(docFrom(data));
    expect(sheets[1].cells.find((c) => c.r === 0)!.value).toBe(9.5);
    model.destroy();
  });
});

describe("csv", () => {
  it("detects the separator", () => {
    expect(detectDelimiter("a;b;c\n1;2;3")).toBe(";");
    expect(detectDelimiter("a,b\n1,2")).toBe(",");
    expect(detectDelimiter("a\tb\n1\t2")).toBe("\t");
  });
  it("imports with decimal comma and exports what is shown", () => {
    const data = importDelimited('nombre;importe;fecha\n"Ana; S.";1.234,5;11/12/2026\nLuis;7;', "datos.csv");
    const cells = data.sheets[0].cells;
    expect(data.sheets[0].name).toBe("datos");
    expect(cells.find((c) => c.r === 1 && c.c === 0)!.raw).toBe("Ana; S.");
    expect(cells.find((c) => c.r === 1 && c.c === 1)!.raw).toBe(1234.5);
    expect(typeof cells.find((c) => c.r === 1 && c.c === 2)!.raw).toBe("number");
    const out = exportDelimited(docFrom(data), undefined, ",");
    expect(out.split("\r\n")[0]).toBe("nombre,importe,fecha");
    expect(out).toContain("Ana; S.");
    expect(out).toContain("11/12/2026");
  });
  it("with comma as separator, decimal point", () => {
    const data = importDelimited("x,y\n1.5,2\n", "a.csv");
    expect(data.sheets[0].cells.find((c) => c.r === 1 && c.c === 0)!.raw).toBe(1.5);
  });
});

describe("collaborative model", () => {
  const sync = (a: Y.Doc, b: Y.Doc) => {
    Y.applyUpdate(b, Y.encodeStateAsUpdate(a, Y.encodeStateVector(b)));
    Y.applyUpdate(a, Y.encodeStateAsUpdate(b, Y.encodeStateVector(a)));
  };
  it("two people editing different cells do not conflict", () => {
    const d1 = new Y.Doc();
    initBlankWorkbook(d1);
    const d2 = new Y.Doc();
    sync(d1, d2);
    const m1 = new WorkbookModel(d1);
    const m2 = new WorkbookModel(d2);
    const s = m1.sheetIds()[0];
    m1.setInput(s, 0, 0, "5");
    m2.setInput(s, 1, 0, "=A1*2");
    sync(d1, d2);
    expect(m1.engine.getValue(s, 1, 0)).toBe(10);
    expect(m2.engine.getValue(s, 1, 0)).toBe(10);
    m1.destroy();
    m2.destroy();
  });
  it("inserting rows rewrites formulas and undo reverts it", () => {
    const d = new Y.Doc();
    initBlankWorkbook(d);
    const m = new WorkbookModel(d);
    const s = m.sheetIds()[0];
    m.setInput(s, 0, 0, "1");
    m.setInput(s, 1, 0, "2");
    m.setInput(s, 2, 0, "=SUMA(A1:A2)");
    expect(m.engine.getValue(s, 2, 0)).toBe(3);
    m.insertRows(s, 1, 2);
    expect(m.view(s)!.raw(4, 0)).toBe("=SUM(A1:A4)");
    expect(m.engine.getValue(s, 4, 0)).toBe(3);
    m.setInput(s, 1, 0, "10");
    expect(m.engine.getValue(s, 4, 0)).toBe(13);
    m.undoLast();
    m.undoLast();
    expect(m.view(s)!.raw(2, 0)).toBe("=SUM(A1:A2)");
    expect(m.engine.getValue(s, 2, 0)).toBe(3);
    m.deleteRows(s, 0, 1);
    expect(m.engine.getValue(s, 1, 0)).toBe(2);
    m.destroy();
  });
  it("renaming a sheet updates references; sort and merge", () => {
    const d = new Y.Doc();
    initBlankWorkbook(d);
    const m = new WorkbookModel(d);
    const s = m.sheetIds()[0];
    const s2 = m.addSheet("Datos");
    m.setInput(s2, 0, 0, "7");
    m.setInput(s, 0, 0, "=Datos!A1+1");
    expect(m.engine.getValue(s, 0, 0)).toBe(8);
    expect(m.renameSheet(s2, "Mis datos")).toBeNull();
    expect(m.view(s)!.raw(0, 0)).toBe("='Mis datos'!A1+1");
    expect(m.engine.getValue(s, 0, 0)).toBe(8);
    for (const [i, v] of ["c", "a", "b"].entries()) m.setInput(s2, i, 1, v);
    m.sortRange(s2, { r1: 0, c1: 1, r2: 2, c2: 1 }, [{ c: 1, dir: 1 }]);
    expect([0, 1, 2].map((r) => m.view(s2)!.raw(r, 1))).toEqual(["a", "b", "c"]);
    m.merge(s2, { r1: 5, c1: 0, r2: 6, c2: 1 });
    expect(m.view(s2)!.mergeAt(6, 1)).toEqual({ r1: 5, c1: 0, r2: 6, c2: 1 });
    const dup = m.duplicateSheet(s2)!;
    expect(m.view(dup)!.name).toBe("Copy of Mis datos");
    expect(m.view(inSpanish(() => m.duplicateSheet(s2)!))!.name).toBe("Copia de Mis datos");
    expect(m.view(dup)!.mergeAt(5, 0)).not.toBeNull();
    m.destroy();
  });
  it("conditional format with custom formula", () => {
    const d = new Y.Doc();
    initBlankWorkbook(d);
    const m = new WorkbookModel(d);
    const s = m.sheetIds()[0];
    const v = m.view(s)!;
    m.setInput(s, 0, 0, "5");
    m.setInput(s, 1, 0, "50");
    m.putObject(s, "condFormats", null, { range: v.idRange({ r1: 0, c1: 0, r2: 1, c2: 0 }), rule: { type: "formula", f: "=$A1>10" }, style: { bg: "#ff0000" }, order: 0 });
    const ev = new CondEvaluator(v);
    expect(ev.styleAt(0, 0)).toBeNull();
    expect(ev.styleAt(1, 0)).toEqual({ bg: "#ff0000" });
    m.destroy();
  });
});
