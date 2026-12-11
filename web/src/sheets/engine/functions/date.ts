import { dateToSerial, err, isError, nowSerial, serialToDate, serialToTime, todaySerial, type Value } from "../values";
import { collectNums, int, num, parseDateText, scalar, str, type Ctx, type FnSpec } from "./helpers";

function d1(name: string, es: string, desc: string, f: (serial: number) => number | ReturnType<typeof err>, arg = "fecha"): FnSpec {
  return {
    name,
    es,
    cat: "date",
    args: [arg],
    desc,
    min: 1,
    max: 1,
    lift: true,
    impl: (ctx, [a]) => {
      const n = num(ctx, a);
      if (isError(n)) return n;
      if (n < 0) return err("#NUM!");
      return f(n);
    },
  };
}

const daysInMonth = (y: number, m: number) => new Date(Date.UTC(y, m, 0)).getUTCDate();

function addMonths(serial: number, months: number): number {
  const { y, m, d } = serialToDate(serial);
  const total = y * 12 + (m - 1) + months;
  const ny = Math.floor(total / 12);
  const nm = (total % 12) + 1;
  return dateToSerial(ny, nm, Math.min(d, daysInMonth(ny, nm)));
}

function holidaysSet(ctx: Ctx, h: Value | undefined): Set<number> | ReturnType<typeof err> {
  if (h === undefined || h === null) return new Set();
  const ns = collectNums(ctx, [h]);
  if (isError(ns)) return ns;
  return new Set(ns.map(Math.floor));
}

function weekday(serial: number, type: number): number | null {
  const wd = serialToDate(serial).wd; // 0 = domingo
  switch (type) {
    case 1:
    case 17:
      return wd + 1;
    case 2:
    case 11:
      return ((wd + 6) % 7) + 1;
    case 3:
      return (wd + 6) % 7;
    case 12:
      return ((wd + 5) % 7) + 1;
    case 13:
      return ((wd + 4) % 7) + 1;
    case 14:
      return ((wd + 3) % 7) + 1;
    case 15:
      return ((wd + 2) % 7) + 1;
    case 16:
      return ((wd + 1) % 7) + 1;
    default:
      return null;
  }
}

function isoWeek(serial: number): number {
  const { y, m, d } = serialToDate(serial);
  const dt = new Date(Date.UTC(y, m - 1, d));
  const day = (dt.getUTCDay() + 6) % 7;
  dt.setUTCDate(dt.getUTCDate() - day + 3);
  const firstThursday = new Date(Date.UTC(dt.getUTCFullYear(), 0, 4));
  return 1 + Math.round(((dt.getTime() - firstThursday.getTime()) / 86400000 - 3 + ((firstThursday.getUTCDay() + 6) % 7)) / 7);
}

function days360(a: number, b: number, european: boolean): number {
  const s = serialToDate(a);
  const e = serialToDate(b);
  let d1 = s.d;
  let d2 = e.d;
  if (european) {
    if (d1 === 31) d1 = 30;
    if (d2 === 31) d2 = 30;
  } else {
    const lastFeb = (y: number, m: number, d: number) => m === 2 && d === daysInMonth(y, 2);
    if (lastFeb(s.y, s.m, s.d)) d1 = 30;
    if (d1 === 31) d1 = 30;
    if (d2 === 31 && d1 >= 30) d2 = 30;
  }
  return (e.y - s.y) * 360 + (e.m - s.m) * 30 + (d2 - d1);
}

export function dateFunctions(): FnSpec[] {
  return [
    { name: "TODAY", es: "HOY", cat: "date", args: [], desc: "Fecha de hoy.", min: 0, max: 0, volatile: true, impl: (ctx) => todaySerial(ctx.now()) },
    { name: "NOW", es: "AHORA", cat: "date", args: [], desc: "Fecha y hora actuales.", min: 0, max: 0, volatile: true, impl: (ctx) => nowSerial(ctx.now()) },
    {
      name: "DATE", es: "FECHA", cat: "date", args: ["año", "mes", "día"], desc: "Fecha a partir de año, mes y día.", min: 3, max: 3, lift: true,
      impl: (ctx, [y, m, d]) => {
        const yy = int(ctx, y);
        const mm = int(ctx, m);
        const dd = int(ctx, d);
        if (isError(yy)) return yy;
        if (isError(mm)) return mm;
        if (isError(dd)) return dd;
        const year = yy < 1900 ? yy + 1900 : yy;
        if (year > 9999) return err("#NUM!");
        const s = dateToSerial(year, mm, dd);
        return s < 0 ? err("#NUM!") : s;
      },
    },
    {
      name: "TIME", es: "NSHORA", cat: "date", args: ["hora", "minuto", "segundo"], desc: "Hora a partir de horas, minutos y segundos.", min: 3, max: 3, lift: true,
      impl: (ctx, [h, m, s]) => {
        const hh = int(ctx, h);
        const mm = int(ctx, m);
        const ss = int(ctx, s);
        if (isError(hh)) return hh;
        if (isError(mm)) return mm;
        if (isError(ss)) return ss;
        const t = (hh * 3600 + mm * 60 + ss) / 86400;
        if (t < 0) return err("#NUM!");
        return t - Math.floor(t);
      },
    },
    d1("DAY", "DIA", "Día del mes (1-31).", (s) => serialToDate(s).d),
    d1("MONTH", "MES", "Mes (1-12).", (s) => serialToDate(s).m),
    d1("YEAR", "AÑO", "Año.", (s) => serialToDate(s).y),
    d1("HOUR", "HORA", "Hora (0-23).", (s) => serialToTime(s).h, "hora"),
    d1("MINUTE", "MINUTO", "Minuto (0-59).", (s) => serialToTime(s).mi, "hora"),
    d1("SECOND", "SEGUNDO", "Segundo (0-59).", (s) => serialToTime(s).s, "hora"),
    d1("ISOWEEKNUM", "ISO.NUM.DE.SEMANA", "Número de semana ISO.", isoWeek),
    {
      name: "DAYS", es: "DIAS", cat: "date", args: ["fecha_final", "fecha_inicial"], desc: "Días entre dos fechas.", min: 2, max: 2, lift: true,
      impl: (ctx, [e, s]) => {
        const a = num(ctx, e);
        const b = num(ctx, s);
        if (isError(a)) return a;
        if (isError(b)) return b;
        return Math.floor(a) - Math.floor(b);
      },
    },
    {
      name: "DAYS360", es: "DIAS360", cat: "date", args: ["fecha_inicial", "fecha_final", "[método]"], desc: "Días entre fechas con años de 360 días.", min: 2, max: 3, lift: true,
      impl: (ctx, [s, e, m]) => {
        const a = num(ctx, s);
        const b = num(ctx, e);
        if (isError(a)) return a;
        if (isError(b)) return b;
        const eu = m === undefined || m === null ? false : !!scalar(m);
        return days360(a, b, eu);
      },
    },
    {
      name: "WEEKDAY", es: "DIASEM", cat: "date", args: ["fecha", "[tipo]"], desc: "Día de la semana (1 = domingo por defecto; tipo 2: 1 = lunes).", min: 1, max: 2, lift: true,
      impl: (ctx, [a, t]) => {
        const n = num(ctx, a);
        const type = t === undefined || t === null ? 1 : int(ctx, t);
        if (isError(n)) return n;
        if (isError(type)) return type;
        const w = weekday(n, type);
        return w === null ? err("#NUM!") : w;
      },
    },
    {
      name: "WEEKNUM", es: "NUM.DE.SEMANA", cat: "date", args: ["fecha", "[tipo]"], desc: "Número de semana del año.", min: 1, max: 2, lift: true,
      impl: (ctx, [a, t]) => {
        const n = num(ctx, a);
        const type = t === undefined || t === null ? 1 : int(ctx, t);
        if (isError(n)) return n;
        if (isError(type)) return type;
        if (type === 21) return isoWeek(n);
        const { y } = serialToDate(n);
        const jan1 = dateToSerial(y, 1, 1);
        const start = type === 1 || type === 17 ? 0 : type === 2 || type === 11 ? 1 : type - 10;
        const wdJan1 = (serialToDate(jan1).wd - start + 7) % 7;
        return Math.floor((Math.floor(n) - jan1 + wdJan1) / 7) + 1;
      },
    },
    {
      name: "EOMONTH", es: "FIN.MES", cat: "date", args: ["fecha_inicial", "meses"], desc: "Último día del mes, n meses antes o después.", min: 2, max: 2, lift: true,
      impl: (ctx, [s, m]) => {
        const a = num(ctx, s);
        const mm = int(ctx, m);
        if (isError(a)) return a;
        if (isError(mm)) return mm;
        const { y, m: mo } = serialToDate(a);
        return dateToSerial(y, mo + mm + 1, 0);
      },
    },
    {
      name: "EDATE", es: "FECHA.MES", cat: "date", args: ["fecha_inicial", "meses"], desc: "La misma fecha n meses antes o después.", min: 2, max: 2, lift: true,
      impl: (ctx, [s, m]) => {
        const a = num(ctx, s);
        const mm = int(ctx, m);
        if (isError(a)) return a;
        if (isError(mm)) return mm;
        return addMonths(Math.floor(a), mm);
      },
    },
    {
      name: "DATEDIF", es: "SIFECHA", cat: "date", args: ["fecha_inicial", "fecha_final", "unidad"], desc: "Diferencia entre fechas en «Y», «M», «D», «MD», «YM» o «YD».", min: 3, max: 3, lift: true,
      impl: (ctx, [s, e, u]) => {
        const a = num(ctx, s);
        const b = num(ctx, e);
        const unit = str(ctx, u);
        if (isError(a)) return a;
        if (isError(b)) return b;
        if (isError(unit)) return unit;
        if (b < a) return err("#NUM!");
        const A = serialToDate(a);
        const B = serialToDate(b);
        let months = (B.y - A.y) * 12 + (B.m - A.m);
        if (B.d < A.d) months--;
        switch (unit.toUpperCase()) {
          case "Y":
            return Math.floor(months / 12);
          case "M":
            return months;
          case "D":
            return Math.floor(b) - Math.floor(a);
          case "MD": {
            let d = B.d - A.d;
            if (d < 0) d += daysInMonth(B.m === 1 ? B.y - 1 : B.y, B.m === 1 ? 12 : B.m - 1);
            return d;
          }
          case "YM":
            return months % 12;
          case "YD": {
            let start = dateToSerial(B.y, A.m, A.d);
            if (start > Math.floor(b)) start = dateToSerial(B.y - 1, A.m, A.d);
            return Math.floor(b) - start;
          }
          default:
            return err("#NUM!");
        }
      },
    },
    {
      name: "DATEVALUE", es: "FECHANUMERO", cat: "date", args: ["texto_de_fecha"], desc: "Convierte un texto de fecha en número de serie.", min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const s = str(ctx, a);
        if (isError(s)) return s;
        const v = parseDateText(s);
        return v === null ? err("#VALUE!") : Math.floor(v);
      },
    },
    {
      name: "TIMEVALUE", es: "HORANUMERO", cat: "date", args: ["texto_de_hora"], desc: "Convierte un texto de hora en número de serie.", min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const s = str(ctx, a);
        if (isError(s)) return s;
        const v = parseDateText(s);
        return v === null ? err("#VALUE!") : v - Math.floor(v);
      },
    },
    {
      name: "NETWORKDAYS", es: "DIAS.LAB", cat: "date", args: ["fecha_inicial", "fecha_final", "[festivos]"], desc: "Días laborables (lunes a viernes) entre dos fechas.", min: 2, max: 3,
      impl: (ctx, [s, e, h]) => {
        const a = num(ctx, s);
        const b = num(ctx, e);
        if (isError(a)) return a;
        if (isError(b)) return b;
        const hol = holidaysSet(ctx, h);
        if (isError(hol)) return hol;
        const [lo, hi, sign] = a <= b ? [Math.floor(a), Math.floor(b), 1] : [Math.floor(b), Math.floor(a), -1];
        if (hi - lo > 1_000_000) return err("#NUM!");
        let n = 0;
        for (let d = lo; d <= hi; d++) {
          const wd = serialToDate(d).wd;
          if (wd !== 0 && wd !== 6 && !hol.has(d)) n++;
        }
        return n * sign;
      },
    },
    {
      name: "WORKDAY", es: "DIA.LAB", cat: "date", args: ["fecha_inicial", "días", "[festivos]"], desc: "Fecha tras n días laborables.", min: 2, max: 3,
      impl: (ctx, [s, n, h]) => {
        const a = num(ctx, s);
        const k = int(ctx, n);
        if (isError(a)) return a;
        if (isError(k)) return k;
        const hol = holidaysSet(ctx, h);
        if (isError(hol)) return hol;
        let d = Math.floor(a);
        let left = Math.abs(k);
        const step = k >= 0 ? 1 : -1;
        let guard = 0;
        while (left > 0 && guard++ < 10_000_000) {
          d += step;
          const wd = serialToDate(d).wd;
          if (wd !== 0 && wd !== 6 && !hol.has(d)) left--;
        }
        return d;
      },
    },
    {
      name: "YEARFRAC", es: "FRAC.AÑO", cat: "date", args: ["fecha_inicial", "fecha_final", "[base]"], desc: "Fracción de año entre dos fechas.", min: 2, max: 3, lift: true,
      impl: (ctx, [s, e, b]) => {
        let a = num(ctx, s);
        let c = num(ctx, e);
        const basis = b === undefined || b === null ? 0 : int(ctx, b);
        if (isError(a)) return a;
        if (isError(c)) return c;
        if (isError(basis)) return basis;
        if (a > c) [a, c] = [c, a];
        switch (basis) {
          case 0:
            return days360(a, c, false) / 360;
          case 1: {
            const ya = serialToDate(a).y;
            const yc = serialToDate(c).y;
            let total = 0;
            for (let y = ya; y <= yc; y++) total += dateToSerial(y + 1, 1, 1) - dateToSerial(y, 1, 1);
            return (Math.floor(c) - Math.floor(a)) / (total / (yc - ya + 1));
          }
          case 2:
            return (Math.floor(c) - Math.floor(a)) / 360;
          case 3:
            return (Math.floor(c) - Math.floor(a)) / 365;
          case 4:
            return days360(a, c, true) / 360;
          default:
            return err("#NUM!");
        }
      },
    },
  ];
}

export { nowSerial };
