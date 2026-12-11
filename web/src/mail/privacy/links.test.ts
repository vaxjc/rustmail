import { describe, expect, it } from "vitest";
import { inSpanish } from "../../lib/i18n/test-utils";
import { checkLink } from "./links";
import { t as settingsT } from "../settings/settings.i18n";
import { EXPIRY_CHOICES } from "../protected/secApi";
import { t as protectedT } from "../protected/protected.i18n";

describe("link checks", () => {
  it("explains a mismatched link in the active language", () => {
    const c = checkLink("https://evil.example/login", "bank.com", []);
    expect(c?.host).toBe("evil.example");
    expect(c?.reasons[0]).toBe("The link text shows “bank.com”, but it actually goes to another site.");
    const es = inSpanish(() => checkLink("https://evil.example/login", "bank.com", []));
    expect(es?.reasons[0]).toBe("El texto del enlace muestra «bank.com», pero en realidad lleva a otro sitio.");
  });

  it("flags IP addresses", () => {
    expect(checkLink("http://192.168.1.1/", "", [])?.reasons).toEqual(["The link goes to an IP address instead of a domain."]);
  });
});

describe("mail settings and protected mail strings", () => {
  it("uses proper plurals", () => {
    expect(settingsT("blocked.blockedMoved", { count: 1 })).toBe("Blocked. One message moved to spam.");
    expect(inSpanish(() => settingsT("blocked.blockedMoved", { count: 3 }))).toBe("Bloqueado. 3 mensajes movidos a Spam.");
  });

  it("translates expiry choices at render time, not at load", () => {
    const first = EXPIRY_CHOICES[0];
    expect(protectedT(first.labelKey)).toBe("1 hour");
    expect(inSpanish(() => protectedT(first.labelKey))).toBe("1 hora");
  });
});
