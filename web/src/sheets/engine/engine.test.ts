import { describe, expect, it } from "vitest";
import {
  Engine,
  FMT_EN,
  FMT_ES,
  LOCALE_EN,
  LOCALE_ES,
  adjustDecimals,
  allFunctions,
  dateToSerial,
  fnAtCursor,
  formatValue,
  isError,
  moveFormula,
  parseCell,
  parseDateText,
  parseNumberText,
  partialFunctionAt,
  renameSheetInFormula,
  shiftFormula,
  toCanonical,
  toDisplay,
  type Raw,
  type Scalar,
} from "./index";

const FIXED_NOW = new Date(2026, 11, 11, 10, 30, 0);

function book(cells: Record<string, Raw> = {}, opts: { decimal?: "." | ","; lang?: "es" | "en" } = {}) {
  const e = new Engine({ decimal: opts.decimal ?? ".", lang: opts.lang ?? "en", now: () => FIXED_NOW });
  e.addSheet("s1", "Hoja1");
  e.addSheet("s2", "Datos");
  for (const [k, v] of Object.entries(cells)) {
    const [sheet, ref] = k.includes("!") ? k.split("!") : ["Hoja1", k];
    const a = parseCell(ref)!;
    e.setCell(e.sheetIdByName(sheet)!, a.row, a.col, v);
  }
  e.recalc();
  return e;
}

function val(e: Engine, ref: string): Scalar {
  const [sheet, r] = ref.includes("!") ? ref.split("!") : ["Hoja1", ref];
  const a = parseCell(r)!;
  return e.getValue(e.sheetIdByName(sheet)!, a.row, a.col);
}

function code(v: Scalar) {
  return isError(v) ? v.code : v;
}

/** Evalúa una fórmula (canónica) con datos de ejemplo en A1:C5 y Datos!A1:B3. */
const DATA: Record<string, Raw> = {
  A1: 1, A2: 2, A3: 3, A4: 4, A5: 5,
  B1: "manzana", B2: "pera", B3: "manzana", B4: "uva", B5: "pera",
  C1: 10, C2: 20, C3: 30, C4: 40, C5: 50,
  D1: true, D2: false, D3: "texto", D4: null,
  "Datos!A1": "x", "Datos!B1": 100, "Datos!A2": "y", "Datos!B2": 200, "Datos!A3": "z", "Datos!B3": 300,
};

function calc(formula: string, extra: Record<string, Raw> = {}): Scalar {
  const e = book({ ...DATA, ...extra, Z100: formula });
  return code(val(e, "Z100")) as Scalar;
}

const near = (a: Scalar, b: number, eps = 1e-6) => typeof a === "number" && Math.abs(a - b) < eps;

describe("funciones: casos de la tabla", () => {
  const cases: [string, Scalar | ((v: Scalar) => boolean)][] = [
    // Aritmética y precedencia
    ["=1+2*3", 7],
    ["=(1+2)*3", 9],
    ["=2^3^2", 64],
    ["=-2^2", 4],
    ["=10/4", 2.5],
    ["=5%", 0.05],
    ["=1/0", "#DIV/0!"],
    ["=0.1+0.2", 0.3],
    ['="a"&"b"&1', "ab1"],
    ["=1=1", true],
    ['="A"="a"', true],
    ["=2<>3", true],
    ['="b">"a"', true],
    ['=1<"a"', true],
    ["=A1+A2", 3],
    ["=A1:A5*2", 2],
    ['=A1+"3"', 4],
    ['=A1+"x"', "#VALUE!"],
    ["=D4+1", 1],
    ['=D4&"x"', "x"],
    ["=Datos!B2", 200],
    ["='Datos'!B3*2", 600],
    ["=Hoja1!$A$2", 2],
    ["=NoExiste!A1", "#REF!"],
    ["=FOO(1)", "#NAME?"],
    ["=nombre_raro", "#NAME?"],
    ["=SUM(A1:A5)", 15],
    ["=SUM(A1:A5,C1)", 25],
    ["=SUM(A:A)", 15],
    ["=SUM(1,2,3)", 6],
    ['=SUM("2",3)', 5],
    ["=SUM(B1:B5)", 0],
    ["=SUM(A1:A5 )", 15],
    ["=PRODUCT(A1:A4)", 24],
    ["=SUMSQ(1,2,3)", 14],
    ["=AVERAGE(A1:A5)", 3],
    ["=AVERAGE(B1:B2)", "#DIV/0!"],
    ["=AVERAGEA(A1:A2,D1)", (v) => near(v, 4 / 3)],
    ["=COUNT(A1:D5)", 10],
    ["=COUNTA(A1:D5)", 18],
    ["=COUNTBLANK(D1:D5)", 2],
    ["=MAX(A1:A5,C1:C5)", 50],
    ["=MIN(A1:A5)", 1],
    ["=MAX(B1:B2)", 0],
    ["=MEDIAN(1,3,2,4)", 2.5],
    ["=MODE(1,2,2,3)", 2],
    ["=MODE(1,2,3)", "#N/A"],
    ["=STDEV(2,4,4,4,5,5,7,9)", (v) => near(v, 2.138089935)],
    ["=STDEV.P(2,4,4,4,5,5,7,9)", 2],
    ["=VAR.S(1,2,3,4)", (v) => near(v, 1.6666666667)],
    ["=VAR.P(1,2,3,4)", 1.25],
    ["=LARGE(C1:C5,2)", 40],
    ["=SMALL(C1:C5,2)", 20],
    ["=SMALL(C1:C5,9)", "#NUM!"],
    ["=RANK(30,C1:C5)", 3],
    ["=RANK(30,C1:C5,1)", 3],
    ["=PERCENTILE(A1:A5,0.25)", 2],
    ["=QUARTILE(A1:A5,3)", 4],
    ["=CORREL(A1:A5,C1:C5)", (v) => near(v, 1)],
    ["=SLOPE(C1:C5,A1:A5)", 10],
    ["=INTERCEPT(C1:C5,A1:A5)", (v) => near(v, 0)],
    ["=FORECAST(6,C1:C5,A1:A5)", (v) => near(v, 60)],
    ["=GEOMEAN(2,8)", 4],
    ["=COUNTUNIQUE(B1:B5)", 3],
    // Condicionales
    ['=SUMIF(B1:B5,"manzana",C1:C5)', 40],
    ['=SUMIF(A1:A5,">2")', 12],
    ['=SUMIF(B1:B5,"p*",C1:C5)', 70],
    ['=SUMIF(B1:B5,"<>pera",C1:C5)', 80],
    ['=SUMIFS(C1:C5,B1:B5,"pera",A1:A5,">2")', 50],
    ['=COUNTIF(B1:B5,"manzana")', 2],
    ['=COUNTIF(A1:A5,">=3")', 3],
    ['=COUNTIF(B1:B5,"?era")', 2],
    ['=COUNTIFS(B1:B5,"pera",C1:C5,"<30")', 1],
    ['=AVERAGEIF(B1:B5,"pera",C1:C5)', 35],
    ['=AVERAGEIFS(C1:C5,A1:A5,">1",A1:A5,"<5")', 30],
    ['=MAXIFS(C1:C5,B1:B5,"manzana")', 30],
    ['=MINIFS(C1:C5,B1:B5,"pera")', 20],
    ["=SUMPRODUCT(A1:A3,C1:C3)", 140],
    ["=SUBTOTAL(9,A1:A5)", 15],
    ["=SUBTOTAL(1,A1:A5)", 3],
    // Redondeo y matemáticas
    ["=ROUND(2.345,2)", 2.35],
    ["=ROUND(1.005,2)", 1.01],
    ["=ROUND(-2.5,0)", -3],
    ["=ROUND(1234,-2)", 1200],
    ["=ROUNDUP(2.341,2)", 2.35],
    ["=ROUNDDOWN(2.349,2)", 2.34],
    ["=TRUNC(-4.7)", -4],
    ["=INT(-4.3)", -5],
    ["=ABS(-3)", 3],
    ["=SIGN(-0.5)", -1],
    ["=SQRT(16)", 4],
    ["=SQRT(-1)", "#NUM!"],
    ["=POWER(2,10)", 1024],
    ["=MOD(10,3)", 1],
    ["=MOD(-3,2)", 1],
    ["=MOD(1,0)", "#DIV/0!"],
    ["=QUOTIENT(7,2)", 3],
    ["=MROUND(10,3)", 9],
    ["=CEILING(4.2,1)", 5],
    ["=FLOOR(4.8,2)", 4],
    ["=EVEN(3)", 4],
    ["=ODD(4)", 5],
    ["=FACT(5)", 120],
    ["=COMBIN(5,2)", 10],
    ["=GCD(12,18)", 6],
    ["=LCM(4,6)", 12],
    ["=LN(EXP(2))", 2],
    ["=LOG(100)", 2],
    ["=LOG(8,2)", 3],
    ["=LOG10(1000)", 3],
    ["=PI()", Math.PI],
    ["=SIN(0)", 0],
    ["=COS(0)", 1],
    ["=DEGREES(PI())", 180],
    ["=RADIANS(180)", (v) => near(v, Math.PI)],
    ["=ATAN2(1,1)", (v) => near(v, Math.PI / 4)],
    ["=ROMAN(1994)", "MCMXCIV"],
    ['=RANDBETWEEN(1,1)', 1],
    ["=AND(RAND()>=0,RAND()<1)", true],
    // Lógicas
    ['=IF(A1>0,"sí","no")', "sí"],
    ['=IF(A1>5,"sí")', false],
    ["=IF(TRUE,1/0,1)", "#DIV/0!"],
    ["=IF(FALSE,1/0,1)", 1],
    ["=AND(TRUE,1)", true],
    ["=AND(TRUE,0)", false],
    ["=OR(FALSE,0,A1)", true],
    ["=NOT(TRUE)", false],
    ["=XOR(TRUE,TRUE,TRUE)", true],
    ['=IFERROR(1/0,"error")', "error"],
    ["=IFERROR(5,0)", 5],
    ['=IFNA(NA(),"nd")', "nd"],
    ['=IFNA(1/0,"nd")', "#DIV/0!"],
    ['=IFS(A1>5,"a",A1>0,"b")', "b"],
    ["=IFS(A1>5,1)", "#N/A"],
    ['=SWITCH(2,1,"uno",2,"dos","otro")', "dos"],
    ['=SWITCH(9,1,"uno","otro")', "otro"],
    ["=SWITCH(9,1,2)", "#N/A"],
    ['=CHOOSE(2,"a","b","c")', "b"],
    ["=CHOOSE(4,1,2)", "#VALUE!"],
    // Texto
    ['=CONCATENATE("Hola"," ","mundo")', "Hola mundo"],
    ["=CONCAT(B1:B2)", "manzanapera"],
    ['=TEXTJOIN(", ",TRUE,B1:B3,D4)', "manzana, pera, manzana"],
    ['=LEFT("Ñandú",2)', "Ña"],
    ['=LEFT("abc")', "a"],
    ['=RIGHT("abcdef",3)', "def"],
    ['=MID("abcdef",2,3)', "bcd"],
    ['=LEN("cañón")', 5],
    ['=UPPER("ñandú")', "ÑANDÚ"],
    ['=LOWER("ABC")', "abc"],
    ['=PROPER("hola mUNDO")', "Hola Mundo"],
    ['=TRIM("  a   b  ")', "a b"],
    ['=SUBSTITUTE("a-b-c","-","+")', "a+b+c"],
    ['=SUBSTITUTE("a-b-c","-","+",2)', "a-b+c"],
    ['=REPLACE("abcdef",2,3,"X")', "aXef"],
    ['=FIND("c","abcabc")', 3],
    ['=FIND("C","abc")', "#VALUE!"],
    ['=SEARCH("C","abc")', 3],
    ['=SEARCH("b*d","abcd")', 2],
    ['=REPT("ab",3)', "ababab"],
    ['=EXACT("a","A")', false],
    ['=VALUE("12.5")', 12.5],
    ['=VALUE("abc")', "#VALUE!"],
    ["=CHAR(65)", "A"],
    ['=CODE("A")', 65],
    ['=T("x")', "x"],
    ["=T(1)", ""],
    ['=TEXT(1234.5,"#,##0.00")', "1,234.50"],
    ['=TEXT(0.256,"0.0%")', "25.6%"],
    ['=TEXT(DATE(2026,12,11),"dd/mm/yyyy")', "11/12/2026"],
    ['=TEXT(DATE(2026,12,11),"d mmmm yyyy")', "11 December 2026"],
    ['=FIXED(1234.567,1)', "1,234.6"],
    ['=TEXTBEFORE("a@b.com","@")', "a"],
    ['=TEXTAFTER("a@b.com","@")', "b.com"],
    ['=REGEXMATCH("abc123","\\d+")', true],
    ['=REGEXEXTRACT("abc123","\\d+")', "123"],
    ['=REGEXREPLACE("a1b2","\\d","#")', "a#b#"],
    // Búsqueda
    ["=VLOOKUP(3,A1:C5,3,FALSE)", 30],
    ['=VLOOKUP("pera",B1:C5,2,FALSE)', 20],
    ["=VLOOKUP(3.5,A1:C5,3)", 30],
    ["=VLOOKUP(9,A1:C5,3,FALSE)", "#N/A"],
    ["=VLOOKUP(3,A1:C5,9,FALSE)", "#REF!"],
    ['=HLOOKUP("y",Datos!A1:B3,1,FALSE)', "#N/A"],
    ["=HLOOKUP(2,A1:A5,1)", 1],
    ['=XLOOKUP("uva",B1:B5,C1:C5)', 40],
    ['=XLOOKUP("kiwi",B1:B5,C1:C5,"no")', "no"],
    ["=XLOOKUP(25,C1:C5,A1:A5,,-1)", 2],
    ["=XLOOKUP(25,C1:C5,A1:A5,,1)", 3],
    ['=XLOOKUP("pera",B1:B5,C1:C5,,0,-1)', 50],
    ["=INDEX(C1:C5,4)", 40],
    ["=INDEX(A1:C5,2,3)", 20],
    ["=SUM(INDEX(A1:C5,0,3))", 150],
    ["=INDEX(A1:C5,9,1)", "#REF!"],
    ['=MATCH("uva",B1:B5,0)', 4],
    ["=MATCH(35,C1:C5)", 3],
    ["=MATCH(35,C1:C5,0)", "#N/A"],
    ['=XMATCH("pera",B1:B5)', 2],
    ["=LOOKUP(3,A1:A5,C1:C5)", 30],
    ["=ROW(C4)", 4],
    ["=ROW()", 100],
    ["=COLUMN(C4)", 3],
    ["=COLUMN()", 26],
    ["=ROWS(A1:C5)", 5],
    ["=COLUMNS(A1:C5)", 3],
    ["=SUM(OFFSET(A1,1,0,2,1))", 5],
    ['=INDIRECT("C2")', 20],
    ['=INDIRECT("Datos!B3")', 300],
    ['=INDIRECT("nada")', "#REF!"],
    ["=ADDRESS(2,3)", "$C$2"],
    ['=ADDRESS(2,3,4,TRUE,"Datos")', "Datos!C2"],
    // Fechas
    ["=DATE(2026,12,11)", 46367],
    ["=DATE(2026,13,1)", dateToSerial(2027, 1, 1)],
    ["=DAY(DATE(2026,12,11))", 11],
    ["=MONTH(DATE(2026,12,11))", 12],
    ["=YEAR(DATE(2026,12,11))", 2026],
    ["=TODAY()", dateToSerial(2026, 12, 11)],
    ["=INT(NOW())", dateToSerial(2026, 12, 11)],
    ["=DAYS(DATE(2026,12,31),DATE(2026,12,1))", 30],
    ["=WEEKDAY(DATE(2026,12,11))", 6],
    ["=WEEKDAY(DATE(2026,12,11),2)", 5],
    ["=EOMONTH(DATE(2026,2,10),0)", dateToSerial(2026, 2, 28)],
    ["=EOMONTH(DATE(2024,1,31),1)", dateToSerial(2024, 2, 29)],
    ["=EDATE(DATE(2026,1,31),1)", dateToSerial(2026, 2, 28)],
    ['=DATEDIF(DATE(2000,5,15),DATE(2026,12,11),"Y")', 26],
    ['=DATEDIF(DATE(2026,1,1),DATE(2026,3,15),"M")', 2],
    ['=DATEDIF(DATE(2026,1,1),DATE(2026,3,15),"D")', 73],
    ["=HOUR(TIME(13,45,10))", 13],
    ["=MINUTE(TIME(13,45,10))", 45],
    ["=SECOND(TIME(13,45,10))", 10],
    ['=DATEVALUE("11/12/2026")', 46367],
    ['=DATEVALUE("2026-12-11")', 46367],
    ['=TIMEVALUE("12:00")', 0.5],
    ["=NETWORKDAYS(DATE(2026,12,7),DATE(2026,12,13))", 5],
    ["=WORKDAY(DATE(2026,12,11),1)", dateToSerial(2026, 12, 14)],
    ["=ISOWEEKNUM(DATE(2026,1,1))", 1],
    ["=YEARFRAC(DATE(2026,1,1),DATE(2026,7,1))", 0.5],
    ['=DATE(2026,12,11)-"01/12/2026"', 10],
    // Financieras
    ["=PMT(0.05/12,360,200000)", (v) => near(v, -1073.643246, 1e-5)],
    ["=PV(0.05/12,360,-1073.643246)", (v) => near(v, 200000, 1e-3)],
    ["=FV(0.06/12,120,-100)", (v) => near(v, 16387.93468, 1e-4)],
    ["=RATE(360,-1073.643246,200000)*12", (v) => near(v, 0.05, 1e-7)],
    ["=NPER(0.01,-100,1000)", (v) => near(v, 10.5886444594, 1e-6)],
    ["=NPV(0.1,-1000,500,600)", (v) => near(v, -45.0788880541, 1e-6)],
    ["=IRR({-1000,500,600})", (v) => near(v, 0.0639, 1e-3)],
    ["=IPMT(0.1,1,3,1000)", (v) => near(v, -100, 1e-9)],
    ["=PPMT(0.1,1,3,1000)", (v) => near(v, -302.1148036, 1e-6)],
    ["=SLN(1000,100,9)", 100],
    ["=EFFECT(0.12,12)", (v) => near(v, 0.12682503, 1e-7)],
    // Información
    ["=ISBLANK(D4)", true],
    ["=ISBLANK(D3)", false],
    ["=ISNUMBER(A1)", true],
    ["=ISTEXT(B1)", true],
    ["=ISLOGICAL(D1)", true],
    ["=ISERROR(1/0)", true],
    ["=ISERR(NA())", false],
    ["=ISNA(NA())", true],
    ["=ISEVEN(4)", true],
    ["=ISODD(4)", false],
    ["=ISREF(A1)", true],
    ["=ISFORMULA(A1)", false],
    ["=ERROR.TYPE(1/0)", 2],
    ['=TYPE("a")', 2],
    ["=N(TRUE)", 1],
    ["=SHEET()", 1],
    ["=SHEETS()", 2],
    // Matrices constantes y difusión
    ["=SUM({1,2;3,4})", 10],
    ["=SUM({1,2,3}*2)", 12],
    ["=SUMPRODUCT((A1:A5>2)*C1:C5)", 120],
    ["=ROWS(SEQUENCE(4))", 4],
    ["=SUM(SEQUENCE(10))", 55],
    ["=SUM(FILTER(C1:C5,B1:B5=\"pera\"))", 70],
    ["=COUNTA(UNIQUE(B1:B5))", 3],
    ["=INDEX(SORT(C1:C5,1,-1),1)", 50],
    ["=INDEX(SORTBY(B1:B5,C1:C5,-1),1)", "pera"],
    ["=SUM(TRANSPOSE(A1:A5))", 15],
    ["=ROWS(TOCOL(A1:C2))", 6],
    ['=COUNTA(SPLIT("a,b,,c",","))', 3],
    ["=SUM(LEN(B1:B3))", 18],
    ["=MMULT({1,2},{3;4})", 11],
    // Errores
    ["=#N/A", "#N/A"],
    ["=SUM(1,#DIV/0!)", "#DIV/0!"],
    ["=SUM(", "#NAME?"],
    ["=1+", "#NAME?"],
    ["=SUM(1,2", "#NAME?"],
    ["=IF()", "#N/A"],
  ];

  for (const [f, expected] of cases) {
    it(f, () => {
      const v = calc(f);
      if (typeof expected === "function") expect(expected(v), `${f} → ${String(v)}`).toBe(true);
      else if (typeof expected === "number" && typeof v === "number") expect(v).toBeCloseTo(expected, 9);
      else expect(v).toEqual(expected);
    });
  }
});

describe("configuración regional (español)", () => {
  const es = LOCALE_ES;
  const cases: [string, string][] = [
    ["=SUMA(A1:A3;2)", "=SUM(A1:A3,2)"],
    ["=SI(A1>0;\"sí\";\"no\")", '=IF(A1>0,"sí","no")'],
    ["=REDONDEAR(1,256;2)", "=ROUND(1.256,2)"],
    ["=SUMAR.SI(B1:B5;\"pera\";C1:C5)", '=SUMIF(B1:B5,"pera",C1:C5)'],
    ["=SI.ERROR(1/0;0)", "=IFERROR(1/0,0)"],
    ["=BUSCARV(3;A1:C5;3;FALSO)", "=VLOOKUP(3,A1:C5,3,FALSE)"],
    ["=AÑO(HOY())", "=YEAR(TODAY())"],
    ["=Y(VERDADERO;NO(FALSO))", "=AND(TRUE,NOT(FALSE))"],
    ["=SUM(A1,B1)", "=SUM(A1,B1)"],
    ["=IF(A1>0,1,2)", "=IF(A1>0,1,2)"],
    ["=sumar.si.conjunto(C1:C5;B1:B5;\"x\")", '=SUMIFS(C1:C5,B1:B5,"x")'],
    ["={1\\2;3\\4}", "={1,2;3,4}"],
    ["=CONTAR.SI(A1:A5;\">2,5\")", '=COUNTIF(A1:A5,">2,5")'],
    ["=0,5*A1", "=0.5*A1"],
    ["=SUMA(A1;,5)", "=SUM(A1,.5)"],
    ["=#¡DIV/0!", "=#DIV/0!"],
    ["=UNIRCADENAS(\", \";VERDADERO;B1:B3)", '=TEXTJOIN(", ",TRUE,B1:B3)'],
    ["=FIN.MES(HOY();1)", "=EOMONTH(TODAY(),1)"],
    ["=DIVIDIR(\"a b\";\" \")", '=SPLIT("a b"," ")'],
    ["=BUSCARX(1;A1:A5;C1:C5)", "=XLOOKUP(1,A1:A5,C1:C5)"],
  ];
  for (const [input, canon] of cases) {
    it(`${input} → ${canon}`, () => expect(toCanonical(input, es)).toBe(canon));
  }

  const display: [string, string][] = [
    ["=SUM(A1:A3,2.5)", "=SUMA(A1:A3;2,5)"],
    ['=IF(A1>0,"a,b",FALSE)', '=SI(A1>0;"a,b";FALSO)'],
    ["=IFERROR(VLOOKUP(1,A:B,2,FALSE),#N/A)", "=SI.ERROR(BUSCARV(1;A:B;2;FALSO);#N/A)"],
    ["={1,2;3,4}", "={1\\2;3\\4}"],
    ["='Mi hoja'!A1+#REF!", "='Mi hoja'!A1+#¡REF!"],
    ["=YEAR(NOW())", "=AÑO(AHORA())"],
  ];
  for (const [canon, shown] of display) {
    it(`muestra ${canon} como ${shown}`, () => expect(toDisplay(canon, es)).toBe(shown));
    it(`ida y vuelta ${shown}`, () => expect(toCanonical(shown, es)).toBe(canon));
  }

  it("en inglés no cambia", () => expect(toDisplay("=SUM(A1,1.5)", LOCALE_EN)).toBe("=SUM(A1,1.5)"));

  it("evalúa con coma decimal", () => {
    const e = book({ A1: toCanonical("=SUMA(1,5;2,5)", es), A2: '=VALUE("1,5")', A3: '=TEXT(1234.5,"#.##0,00")', A4: '=1.5&""' }, { decimal: ",", lang: "es" });
    expect(val(e, "A1")).toBe(4);
    expect(val(e, "A2")).toBe(1.5);
    expect(val(e, "A3")).toBe("1.234,50");
    expect(val(e, "A4")).toBe("1,5");
  });

  it("los nombres españoles no chocan con otros ingleses", () => {
    const en = new Set(allFunctions().map((f) => f.name));
    for (const f of allFunctions()) if (en.has(f.es.toUpperCase())) expect(f.es.toUpperCase(), f.name).toBe(f.name);
  });

  it("hay al menos 120 funciones con nombre español y ayuda", () => {
    const fs = allFunctions();
    expect(fs.length).toBeGreaterThanOrEqual(120);
    for (const f of fs) {
      expect(f.es.length).toBeGreaterThan(0);
      expect(f.desc.length).toBeGreaterThan(3);
    }
  });
});

describe("números y fechas escritos", () => {
  const nums: [string, "." | ",", number | null][] = [
    ["1,5", ",", 1.5],
    ["1.234,56", ",", 1234.56],
    ["1.234", ",", 1234],
    ["1.5", ",", 1.5],
    ["15%", ",", 0.15],
    ["12,5 €", ",", 12.5],
    ["1,234.56", ".", 1234.56],
    ["-3", ".", -3],
    ["(5)", ".", -5],
    ["1e3", ".", 1000],
    ["abc", ".", null],
    ["", ".", null],
  ];
  for (const [t, d, n] of nums) it(`«${t}» (${d}) → ${n}`, () => expect(parseNumberText(t, d)).toBe(n));
  const dates: [string, number | null][] = [
    ["11/12/2026", 46367],
    ["2026-12-11", 46367],
    ["11-dic-2026", 46367],
    ["31/02/2026", null],
    ["10:30", 0.4375],
    ["7:00 PM", 19 / 24],
    ["hola", null],
  ];
  for (const [t, n] of dates) it(`fecha «${t}»`, () => expect(parseDateText(t)).toBe(n));
});

describe("formatos de número", () => {
  const cases: [number | string | boolean, string, string, "es" | "en"][] = [
    [1234.5, "#,##0.00", "1,234.50", "en"],
    [1234.5, "#,##0.00", "1.234,50", "es"],
    [-1234.5, "#,##0.00", "-1,234.50", "en"],
    [0.256, "0%", "26%", "en"],
    [0.256, "0.00%", "25,60%", "es"],
    [1234.5, '#,##0.00 "€"', "1.234,50 €", "es"],
    [5, '"$"#,##0.00', "$5.00", "en"],
    [-5, "#,##0;(#,##0)", "(5)", "en"],
    [0, '#,##0;-#,##0;"cero"', "cero", "en"],
    [12345678, "0.00E+00", "1.23E+07", "en"],
    [46367, "dd/mm/yyyy", "11/12/2026", "es"],
    [46367, "d mmm yyyy", "11 dic 2026", "es"],
    [46367, "dddd", "viernes", "es"],
    [46367, "dd/mm/aaaa", "11/12/2026", "es"],
    [0.75, "hh:mm", "18:00", "es"],
    [0.75, "h:mm AM/PM", "6:00 PM", "en"],
    [1.5, "[h]:mm", "36:00", "en"],
    [46367.5, "dd/mm/yyyy hh:mm:ss", "11/12/2026 12:00:00", "es"],
    [3.14159, "0.00", "3.14", "en"],
    [3.14159, "0.###", "3.142", "en"],
    [3, "0.##", "3", "en"],
    [0.5, "#.00", ".50", "en"],
    [42, "000000", "000042", "en"],
    [1500000, '#,##0,,"M"', "2M", "en"],
    [1234.5678, "General", "1234.5678", "en"],
    [1234.5678, "General", "1234,5678", "es"],
    [1 / 3, "General", "0.333333333", "en"],
    [1e15, "General", "1E+15", "en"],
    [-10, "[Red]0;[Blue]-0", "-10", "en"],
    ["hola", '"Texto: "@', "Texto: hola", "es"],
    [true, "General", "VERDADERO", "es"],
    [5, "@", "5", "en"],
  ];
  for (const [v, fmt, expected, lang] of cases) {
    it(`${String(v)} con «${fmt}» (${lang}) → «${expected}»`, () => {
      expect(formatValue(v, fmt, lang === "es" ? FMT_ES : FMT_EN).text).toBe(expected);
    });
  }
  it("color de sección", () => expect(formatValue(-10, "0;[Red]-0", FMT_EN).color).toBeTruthy());
  it("errores en español", () => expect(formatValue(calc("=1/0") as never, undefined, FMT_ES).text).toBe("#DIV/0!"));
  it("aumentar decimales", () => expect(adjustDecimals("#,##0.00", 1, 0)).toBe("#,##0.000"));
  it("disminuir decimales", () => expect(adjustDecimals("0.0%", -1, 0)).toBe("0%"));
  it("decimales desde General", () => expect(adjustDecimals(undefined, 1, 2.5)).toBe("0.00"));
});

describe("recálculo", () => {
  it("propaga en cadena y en orden", () => {
    const e = book({ A1: 1, A2: "=A1*2", A3: "=A2+A1", A4: "=SUM(A1:A3)" });
    expect(val(e, "A4")).toBe(6);
    e.setCell("s1", 0, 0, 10);
    e.recalc();
    expect(val(e, "A2")).toBe(20);
    expect(val(e, "A3")).toBe(30);
    expect(val(e, "A4")).toBe(60);
  });

  it("solo evalúa lo que depende del cambio", () => {
    const cells: Record<string, Raw> = { A1: 1, B1: 1 };
    for (let i = 2; i <= 50; i++) {
      cells[`A${i}`] = `=A${i - 1}+1`;
      cells[`B${i}`] = `=B${i - 1}+1`;
    }
    const e = book(cells);
    e.setCell("s1", 0, 0, 5);
    const n = e.recalc();
    expect(n).toBe(49);
    expect(val(e, "A50")).toBe(54);
    expect(val(e, "B50")).toBe(50);
  });

  it("cadena larga sin desbordar la pila", () => {
    const e = new Engine({ decimal: "." });
    e.addSheet("s", "S");
    e.setCell("s", 0, 0, 1);
    for (let r = 1; r < 20000; r++) e.setCell("s", r, 0, `=A${r}+1`);
    e.recalc();
    expect(e.getValue("s", 19999, 0)).toBe(20000);
    e.setCell("s", 0, 0, 2);
    e.recalc();
    expect(e.getValue("s", 19999, 0)).toBe(20001);
  });

  it("orden correcto con dependencias en diamante", () => {
    const e = book({ A1: 2, B1: "=A1*10", C1: "=A1+B1", D1: "=B1+C1" });
    expect(val(e, "D1")).toBe(42);
    e.setCell("s1", 0, 0, 3);
    e.recalc();
    expect(val(e, "D1")).toBe(63);
  });

  it("referencias entre hojas", () => {
    const e = book({ "Datos!A1": 5, A1: "=Datos!A1*2" });
    expect(val(e, "A1")).toBe(10);
    e.setCell("s2", 0, 0, 7);
    e.recalc();
    expect(val(e, "A1")).toBe(14);
  });

  it("rango que crece al añadir datos", () => {
    const e = book({ A1: 1, B1: "=SUM(A:A)" });
    e.setCell("s1", 999, 0, 9);
    e.recalc();
    expect(val(e, "B1")).toBe(10);
  });

  it("hoja que aparece después", () => {
    const e = book({ A1: "=Nueva!A1+1" });
    expect(code(val(e, "A1"))).toBe("#REF!");
    e.addSheet("s3", "Nueva");
    e.setCell("s3", 0, 0, 4);
    e.recalc();
    expect(val(e, "A1")).toBe(5);
  });

  it("nombres definidos", () => {
    const e = book({ A1: 1, A2: 2, B1: "=SUM(Datos_x)" });
    expect(code(val(e, "B1"))).toBe("#NAME?");
    e.defineName("Datos_x", "Hoja1!$A$1:$A$2");
    e.recalc();
    expect(val(e, "B1")).toBe(3);
    e.setCell("s1", 1, 0, 10);
    e.recalc();
    expect(val(e, "B1")).toBe(11);
  });

  it("volátiles se recalculan siempre", () => {
    let day = 1;
    const e = new Engine({ decimal: ".", now: () => new Date(2026, 0, day) });
    e.addSheet("s", "S");
    e.setCell("s", 0, 0, "=DAY(TODAY())");
    e.recalc();
    expect(e.getValue("s", 0, 0)).toBe(1);
    day = 2;
    e.recalc();
    expect(e.getValue("s", 0, 0)).toBe(2);
  });

  it("borrar una celda la vacía para sus dependientes", () => {
    const e = book({ A1: 5, B1: "=A1+1" });
    e.setCell("s1", 0, 0, null);
    e.recalc();
    expect(val(e, "B1")).toBe(1);
  });

  it("cambiar una fórmula por un valor", () => {
    const e = book({ A1: "=1+1", B1: "=A1*3" });
    expect(val(e, "B1")).toBe(6);
    e.setCell("s1", 0, 0, 4);
    e.recalc();
    expect(val(e, "B1")).toBe(12);
  });

  it("recargar una hoja (filas insertadas)", () => {
    const e = book({ A1: 1, A2: 2, A3: "=SUM(A1:A2)" });
    e.loadSheet("s1", [
      [0, 0, 1],
      [2, 0, 2],
      [3, 0, "=SUM(A1:A3)"],
    ]);
    e.recalc();
    expect(e.getValue("s1", 3, 0)).toBe(3);
  });
});

describe("ciclos", () => {
  it("auto-referencia", () => {
    const e = book({ A1: "=A1+1" });
    expect(code(val(e, "A1"))).toBe("#CYCLE!");
  });
  it("ciclo de dos y lo que depende de él", () => {
    const e = book({ A1: "=B1", B1: "=A1", C1: "=A1+1", D1: "=IFERROR(A1,0)" });
    expect(code(val(e, "A1"))).toBe("#CYCLE!");
    expect(code(val(e, "B1"))).toBe("#CYCLE!");
    expect(code(val(e, "C1"))).toBe("#CYCLE!");
    expect(val(e, "D1")).toBe(0);
  });
  it("ciclo a través de un rango", () => {
    const e = book({ A1: 1, A2: "=SUM(A1:A3)", A3: 2 });
    expect(code(val(e, "A2"))).toBe("#CYCLE!");
  });
  it("romper el ciclo lo resuelve", () => {
    const e = book({ A1: "=B1+1", B1: "=A1" });
    expect(code(val(e, "A1"))).toBe("#CYCLE!");
    e.setCell("s1", 0, 1, 5);
    e.recalc();
    expect(val(e, "A1")).toBe(6);
  });
  it("ciclo largo", () => {
    const cells: Record<string, Raw> = { A1: "=A30" };
    for (let i = 2; i <= 30; i++) cells[`A${i}`] = `=A${i - 1}`;
    const e = book(cells);
    expect(code(val(e, "A15"))).toBe("#CYCLE!");
    expect(e.lastRecalc.cycles).toBeGreaterThanOrEqual(30);
  });
});

describe("desbordamiento", () => {
  it("SEQUENCE desborda y se puede leer", () => {
    const e = book({ A1: "=SEQUENCE(3,2)", D1: "=SUM(A1:B3)", D2: "=B3" });
    expect(val(e, "A1")).toBe(1);
    expect(val(e, "B1")).toBe(2);
    expect(val(e, "B3")).toBe(6);
    expect(val(e, "D1")).toBe(21);
    expect(val(e, "D2")).toBe(6);
    expect(e.spillAnchor("s1", 2, 1)).toEqual({ r: 0, c: 0 });
  });
  it("bloqueado da #SPILL! y se libera al vaciar", () => {
    const e = book({ A1: "=SEQUENCE(3)", A3: "x", C1: "=A2" });
    expect(code(val(e, "A1"))).toBe("#SPILL!");
    expect(val(e, "C1")).toBe(0);
    e.setCell("s1", 2, 0, null);
    e.recalc();
    expect(val(e, "A1")).toBe(1);
    expect(val(e, "A3")).toBe(3);
    expect(val(e, "C1")).toBe(2);
  });
  it("escribir encima bloquea", () => {
    const e = book({ A1: "=SEQUENCE(3)", C1: "=SUM(A1:A3)" });
    expect(val(e, "C1")).toBe(6);
    e.setCell("s1", 1, 0, 100);
    e.recalc();
    expect(code(val(e, "A1"))).toBe("#SPILL!");
    expect(code(val(e, "C1"))).toBe("#SPILL!");
    expect(val(e, "A2")).toBe(100);
  });
  it("cambia de tamaño con sus datos", () => {
    const e = book({ A1: 1, A2: 2, A3: 3, B1: '=FILTER(A1:A3,A1:A3>1)', C1: "=COUNT(B1:B5)" });
    expect(val(e, "B2")).toBe(3);
    expect(val(e, "C1")).toBe(2);
    e.setCell("s1", 0, 0, 5);
    e.recalc();
    expect(val(e, "B1")).toBe(5);
    expect(val(e, "B3")).toBe(3);
    expect(val(e, "C1")).toBe(3);
  });
  it("UNIQUE y SORT desbordan", () => {
    const e = book({ ...DATA, F1: "=SORT(UNIQUE(B1:B5))" });
    expect(val(e, "F1")).toBe("manzana");
    expect(val(e, "F2")).toBe("pera");
    expect(val(e, "F3")).toBe("uva");
    expect(val(e, "F4")).toBe(null);
  });
  it("rango de referencia desborda", () => {
    const e = book({ A1: 1, A2: 2, C1: "=A1:A2*10" });
    expect(val(e, "C1")).toBe(10);
    expect(val(e, "C2")).toBe(20);
  });
  it("borrar la fórmula ancla libera las celdas", () => {
    const e = book({ A1: "=SEQUENCE(2)", C1: "=A2" });
    e.setCell("s1", 0, 0, null);
    e.recalc();
    expect(val(e, "A2")).toBe(null);
    expect(val(e, "C1")).toBe(0);
  });
});

describe("re-escritura de fórmulas", () => {
  const moves: [string, number, number, string][] = [
    ["=A1+B2", 1, 0, "=A2+B3"],
    ["=$A$1+A1", 2, 2, "=$A$1+C3"],
    ["=$A1+A$1", 1, 1, "=$A2+B$1"],
    ["=SUM(A1:B2)", 0, 1, "=SUM(B1:C2)"],
    ["=A1", -1, 0, "=#REF!"],
    ["=Datos!A1", 1, 0, "=Datos!A2"],
    ["=SUM(A:A)", 5, 1, "=SUM(B:B)"],
  ];
  for (const [f, dr, dc, out] of moves) it(`mover ${f} (${dr},${dc}) → ${out}`, () => expect(moveFormula(f, dr, dc)).toBe(out));

  const shifts: [string, Parameters<typeof shiftFormula>[2], string][] = [
    ["=A5", { sheet: "Hoja1", axis: "row", at: 2, count: 1 }, "=A6"],
    ["=A1", { sheet: "Hoja1", axis: "row", at: 2, count: 1 }, "=A1"],
    ["=SUM(A1:A10)", { sheet: "Hoja1", axis: "row", at: 4, count: 2 }, "=SUM(A1:A12)"],
    ["=$B$5", { sheet: "Hoja1", axis: "row", at: 0, count: 1 }, "=$B$6"],
    ["=A5", { sheet: "Hoja1", axis: "row", at: 4, count: -1 }, "=#REF!"],
    ["=SUM(A1:A10)", { sheet: "Hoja1", axis: "row", at: 2, count: -3 }, "=SUM(A1:A7)"],
    ["=C1", { sheet: "Hoja1", axis: "col", at: 1, count: 1 }, "=D1"],
    ["=C1", { sheet: "Hoja1", axis: "col", at: 2, count: -1 }, "=#REF!"],
    ["=Datos!A5", { sheet: "Hoja1", axis: "row", at: 0, count: 1 }, "=Datos!A5"],
    ["=Datos!A5", { sheet: "Datos", axis: "row", at: 0, count: 1 }, "=Datos!A6"],
    ["=SUM(A:A)", { sheet: "Hoja1", axis: "row", at: 0, count: 1 }, "=SUM(A:A)"],
    ["=SUM(3:5)", { sheet: "Hoja1", axis: "row", at: 0, count: 1 }, "=SUM(4:6)"],
  ];
  for (const [f, op, out] of shifts) it(`${f} con ${op.axis} ${op.at} ${op.count} → ${out}`, () => expect(shiftFormula(f, "Hoja1", op)).toBe(out));

  it("renombrar hoja", () => expect(renameSheetInFormula("=Datos!A1+datos!B2+A1", "Datos", "Mis datos")).toBe("='Mis datos'!A1+'Mis datos'!B2+A1"));
  it("ayuda de argumentos", () => expect(fnAtCursor("=SUMA(A1;SI(B1;", 15, LOCALE_ES)).toEqual({ name: "IF", argIndex: 1 }));
  it("autocompletar", () => expect(partialFunctionAt("=1+bus", 6)).toEqual({ start: 3, word: "bus" }));
  it("no autocompleta en texto", () => expect(partialFunctionAt('="bus', 5)).toBe(null));
});
