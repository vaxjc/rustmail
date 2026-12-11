// Análisis de enlaces del visor de correo: ¿el texto visible promete un sitio y el enlace lleva a
// otro? ¿el dominio usa punycode o letras de otro alfabeto? ¿imita al dominio de la organización?

/** Decodifica una etiqueta punycode (sin `xn--`). RFC 3492. */
export function punycodeDecode(input: string): string | null {
  const base = 36, tmin = 1, tmax = 26, skew = 38, damp = 700;
  const adapt = (delta: number, points: number, first: boolean) => {
    delta = first ? Math.floor(delta / damp) : delta >> 1;
    delta += Math.floor(delta / points);
    let k = 0;
    while (delta > ((base - tmin) * tmax) >> 1) {
      delta = Math.floor(delta / (base - tmin));
      k += base;
    }
    return k + Math.floor(((base - tmin + 1) * delta) / (delta + skew));
  };
  const dash = input.lastIndexOf("-");
  const out = dash > 0 ? Array.from(input.slice(0, dash)) : [];
  const rest = dash >= 0 ? input.slice(dash + 1) : input;
  let n = 128, i = 0, bias = 72, pos = 0;
  while (pos < rest.length) {
    const oldi = i;
    let w = 1;
    for (let k = base; ; k += base) {
      if (pos >= rest.length) return null;
      const c = rest.charCodeAt(pos++);
      const digit = c >= 48 && c <= 57 ? c - 22 : c >= 65 && c <= 90 ? c - 65 : c >= 97 && c <= 122 ? c - 97 : base;
      if (digit >= base) return null;
      i += digit * w;
      const t = k <= bias ? tmin : k >= bias + tmax ? tmax : k - bias;
      if (digit < t) break;
      w *= base - t;
    }
    const len = out.length + 1;
    bias = adapt(i - oldi, len, oldi === 0);
    n += Math.floor(i / len);
    i %= len;
    if (n > 0x10ffff) return null;
    out.splice(i++, 0, String.fromCodePoint(n));
  }
  return out.join("");
}

export function toUnicode(host: string): string {
  return host
    .split(".")
    .map((l) => (l.toLowerCase().startsWith("xn--") ? punycodeDecode(l.slice(4)) ?? l : l))
    .join(".");
}

const CONFUSABLE: Record<string, string> = {
  а: "a", в: "b", с: "c", ԁ: "d", е: "e", һ: "h", і: "l", ј: "j", к: "k", ӏ: "l", м: "m", о: "o", р: "p", ԛ: "q", ѕ: "s",
  т: "t", ԝ: "w", х: "x", у: "y", α: "a", ε: "e", ι: "l", κ: "k", ν: "v", ο: "o", ρ: "p", τ: "t", υ: "u", χ: "x",
  "0": "o", "1": "l", i: "l", "|": "l", "5": "s",
};

/** Cómo se ve un dominio: dos con el mismo esqueleto son indistinguibles a simple vista. */
export function skeleton(s: string): string {
  const base = s
    .toLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "");
  return Array.from(base)
    .map((c) => CONFUSABLE[c] ?? c)
    .join("")
    .replace(/rn/g, "m")
    .replace(/vv/g, "w")
    .replace(/cl/g, "d");
}

const stripWww = (h: string) => h.replace(/^www\d?\./, "");

/** Mismo sitio: iguales o uno es subdominio del otro. */
function sameSite(a: string, b: string): boolean {
  const x = stripWww(a.toLowerCase().replace(/\.$/, ""));
  const y = stripWww(b.toLowerCase().replace(/\.$/, ""));
  return x === y || x.endsWith("." + y) || y.endsWith("." + x);
}

/** Dominio que aparenta el texto visible del enlace, si parece una URL o un dominio. */
export function hostInText(text: string): string | null {
  const t = text.trim().replace(/[.,;:!?)»"']+$/, "");
  if (!t || /\s/.test(t) || t.includes("@")) return null;
  const m = /^(?:https?:\/\/)?((?:[\p{L}\p{N}-]+\.)+[\p{L}]{2,63})(?::\d+)?(?:[/?#].*)?$/iu.exec(t);
  return m ? m[1].toLowerCase() : null;
}

export type LinkCheck = {
  /** URL a abrir (http/https). */
  href: string;
  /** Dominio real, como lo vería una persona (Unicode). */
  host: string;
  /** Motivos para desconfiar (vacío = nada raro). */
  reasons: string[];
};

/** `orgDomains`: dominios propios (p. ej. el de la cuenta) para detectar imitaciones. */
export function checkLink(href: string, text: string, orgDomains: string[]): LinkCheck | null {
  let url: URL;
  try {
    url = new URL(href);
  } catch {
    return null;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return null;
  const ascii = url.hostname.replace(/^\[|\]$/g, "");
  const host = toUnicode(ascii);
  const reasons: string[] = [];
  const shown = hostInText(text);
  if (shown && !sameSite(toUnicode(shown), host) && !sameSite(shown, ascii)) {
    reasons.push(`El texto del enlace muestra «${shown}», pero en realidad lleva a otro sitio.`);
  }
  if (ascii.split(".").some((l) => l.startsWith("xn--"))) {
    reasons.push(`El dominio usa caracteres especiales (${ascii}); puede imitar a otro con letras parecidas.`);
  } else if (/[^\x00-\x7f]/.test(host)) {
    reasons.push("El dominio usa letras que no son del alfabeto latino básico.");
  }
  if (/^[\d.]+$/.test(ascii) || ascii.includes(":")) {
    reasons.push("El enlace lleva a una dirección IP en lugar de a un dominio.");
  }
  for (const d of orgDomains) {
    if (!d || sameSite(host, d)) continue;
    const label = (h: string) => skeleton(stripWww(h).split(".").slice(-2).join("."));
    if (label(host) === label(d)) {
      reasons.push(`El dominio se parece a «${d}», pero no es el mismo.`);
      break;
    }
  }
  if (url.username || url.password) reasons.push("El enlace incluye un usuario o contraseña antes del dominio, un truco habitual para engañar.");
  return { href: url.href, host, reasons };
}
