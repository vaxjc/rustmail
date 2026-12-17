import { describe, expect, it } from "vitest";
import { withLocale } from "../lib/i18n/test-utils";
import { checkText, recordNote } from "./checkText";
import { t } from "./checks.i18n";
import type { Check } from "./sendingApi";

const ptr: Check = {
  id: "ptr",
  title: "Reverse DNS (PTR)",
  status: "fail",
  detail: "server text",
  fix: "server fix",
  code: "ptr.mismatch",
  params: { ip: "203.0.113.9", host: "mail.example.com", found: "vmi9.contaboserver.net", provider: "Contabo", steps: "Network → DNS" },
};

describe("checkText", () => {
  it("names the provider and says where its panel sets the PTR", () => {
    const r = checkText(ptr, t);
    expect(r.detail).toContain("vmi9.contaboserver.net");
    expect(r.fix).toContain("mail.example.com");
    expect(r.provider).toContain("Contabo");
    expect(r.provider).toContain("Network → DNS");
  });

  it("uses the user's language", () => {
    withLocale("es", () => expect(checkText(ptr, t).title).toBe("DNS inverso (PTR)"));
  });

  it("without a known provider there are only the general steps", () => {
    const { provider: _p, steps: _s, ...params } = ptr.params!;
    expect(checkText({ ...ptr, params }, t).provider).toBeUndefined();
  });

  it("shows the server's text for a code it doesn't know", () => {
    expect(checkText({ ...ptr, code: "new.thing" }, t)).toEqual({ title: ptr.title, detail: "server text", fix: "server fix" });
    expect(checkText({ ...ptr, code: undefined }, t).detail).toBe("server text");
  });

  it("explains each DNS record", () => {
    const rec = (kind: string, host: string, value: string) => recordNote({ kind, host, value, note: "x", status: "ok" }, t);
    expect(rec("TXT", "example.com", "v=spf1 ~all")).toContain("SPF");
    expect(rec("TXT", "_dmarc.example.com", "v=DMARC1")).toContain("DMARC");
    expect(rec("TXT", "s._domainkey.example.com", "v=DKIM1; k=ed25519; p=a")).toContain("Ed25519");
    expect(rec("TXT", "s._domainkey.example.com", "v=DKIM1; k=rsa; p=a")).toContain("RSA");
  });
});
