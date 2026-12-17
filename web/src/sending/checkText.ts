// Texts of a server check in the user's language. The server sends a stable `code` and its values; if
// this version doesn't know the code, its English text is shown as is.
import { messages, type useT } from "./checks.i18n";
import type { Check, DnsLine } from "./sendingApi";

type T = ReturnType<typeof useT>;
type Key = keyof typeof messages.en;

const isKey = (k: string): k is Key => k in messages.en;

const FIXES: Record<string, Key> = {
  "ip.nat": "fix.ipNat",
  "ip.missing": "fix.ipMissing",
  "port25.blocked": "fix.port25",
  "port25.untested": "fix.port25",
  "a.mismatch": "fix.a",
  "a.missing": "fix.a",
  "ptr.missing": "fix.ptr",
  "ptr.mismatch": "fix.ptr",
  "ptr.unknown": "fix.ptr",
  "ptr.unconfirmed": "fix.a",
  "dnsbl.listed": "fix.dnsbl",
  "spf.missing": "fix.spf",
  "spf.multiple": "fix.spf",
  "spf.mismatch": "fix.spf",
  "dkim.missing": "fix.dkim",
  "dkim.nokey": "fix.dkimKey",
  "dmarc.missing": "fix.dmarc",
  "ipv6.on": "fix.ipv6",
};

export function checkText(c: Check, t: T): { title: string; detail: string; fix?: string; provider?: string } {
  const code = c.code ?? "";
  if (!isKey(code)) return { title: c.title, detail: c.detail, fix: c.fix };
  const p = c.params ?? {};
  const title = `title.${code.split(".")[0]}`;
  const fix = FIXES[code];
  return {
    title: isKey(title) ? t(title, p) : c.title,
    detail: t(code, p),
    fix: c.fix && (fix ? t(fix, p) : c.fix),
    provider: p.provider && p.steps ? t("fix.ptrProvider", p) : undefined,
  };
}

export function recordNote(r: DnsLine, t: T): string {
  if (r.kind === "A") return t("note.a");
  if (r.kind === "PTR") return t("note.ptr");
  if (r.kind === "MX") return t("note.mx");
  if (r.host.startsWith("_dmarc.")) return t("note.dmarc");
  if (r.value.startsWith("v=spf1")) return t("note.spf");
  if (r.host.includes("._domainkey.")) return t(r.value.includes("k=ed25519") ? "note.dkimEd" : "note.dkimRsa");
  return r.note;
}
