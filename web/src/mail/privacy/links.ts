// Link analysis for the mail viewer: does the visible text promise one site while the link goes to
// another? does the domain use punycode or letters from another alphabet? does it imitate the organization's domain?
import { t as tr } from "./privacy.i18n";

/** Decodes a punycode label (without `xn--`). RFC 3492. */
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

/** How a domain looks: two with the same skeleton are indistinguishable at a glance. */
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

/** Same site: equal or one is a subdomain of the other. */
function sameSite(a: string, b: string): boolean {
  const x = stripWww(a.toLowerCase().replace(/\.$/, ""));
  const y = stripWww(b.toLowerCase().replace(/\.$/, ""));
  return x === y || x.endsWith("." + y) || y.endsWith("." + x);
}

/** Domain the link's visible text pretends to be, if it looks like a URL or a domain. */
export function hostInText(text: string): string | null {
  const t = text.trim().replace(/[.,;:!?)»"']+$/, "");
  if (!t || /\s/.test(t) || t.includes("@")) return null;
  const m = /^(?:https?:\/\/)?((?:[\p{L}\p{N}-]+\.)+[\p{L}]{2,63})(?::\d+)?(?:[/?#].*)?$/iu.exec(t);
  return m ? m[1].toLowerCase() : null;
}

export type LinkCheck = {
  /** URL to open (http/https). */
  href: string;
  /** Real domain, as a person would see it (Unicode). */
  host: string;
  /** Reasons for distrust (empty = nothing odd). */
  reasons: string[];
};

/** `orgDomains`: own domains (e.g. the account's) to detect imitations. */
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
    reasons.push(tr("link.textMismatch", { shown }));
  }
  if (ascii.split(".").some((l) => l.startsWith("xn--"))) {
    reasons.push(tr("link.punycode", { ascii }));
  } else if (/[^\x00-\x7f]/.test(host)) {
    reasons.push(tr("link.nonLatin"));
  }
  if (/^[\d.]+$/.test(ascii) || ascii.includes(":")) {
    reasons.push(tr("link.ip"));
  }
  for (const d of orgDomains) {
    if (!d || sameSite(host, d)) continue;
    const label = (h: string) => skeleton(stripWww(h).split(".").slice(-2).join("."));
    if (label(host) === label(d)) {
      reasons.push(tr("link.lookalike", { domain: d }));
      break;
    }
  }
  if (url.username || url.password) reasons.push(tr("link.userinfo"));
  return { href: url.href, host, reasons };
}
