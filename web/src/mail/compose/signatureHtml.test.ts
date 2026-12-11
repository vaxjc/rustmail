import { describe, expect, it } from "vitest";
import {
  externalImageCount,
  imageFileProblem,
  imageTag,
  initialSigState,
  pastedSignatureHtml,
  switchSigMode,
  visualUnsupported,
} from "./signatureHtml";
import { inSpanish } from "../../lib/i18n/test-utils";

const SIMPLE = `<div><b>Ana Ruiz</b> · <i>Ventas</i></div><div><a href="https://empresa.test"><img src="/api/mail/signature-images/sgi_1" alt="Logo" width="120"></a></div><ul><li>Tel. 600</li></ul>`;
const TABLE = `<table cellpadding="0" style="border-collapse:collapse"><tbody><tr><td style="padding:4px"><img src="/api/mail/signature-images/sgi_1"></td><td><b>Ana</b></td></tr></tbody></table>`;

describe("signature: HTML mode and visual editor", () => {
  it("simple content is edited in visual mode", () => {
    expect(visualUnsupported(SIMPLE)).toEqual([]);
    expect(initialSigState(SIMPLE).mode).toBe("visual");
  });

  it("detects tables and other structures the visual editor would break", () => {
    expect(visualUnsupported(TABLE)).toEqual(["tables"]);
    expect(visualUnsupported("<h2>Ana</h2><hr><center>x</center>")).toEqual(["headings", "horizontal lines", "old-style centering"]);
    expect(inSpanish(() => visualUnsupported("<h2>Ana</h2><hr><center>x</center>"))).toEqual(["títulos", "líneas horizontales", "centrado antiguo"]);
    expect(visualUnsupported("<!-- <table> --><style>table{}</style><b>x</b>")).toEqual([]);
    expect(initialSigState(TABLE)).toEqual({ mode: "html", html: TABLE, blocked: ["tables"] });
  });

  it("round trip visual → HTML → visual without changing the HTML", () => {
    let st = initialSigState(SIMPLE);
    st = switchSigMode(st, "html", SIMPLE);
    expect(st).toEqual({ mode: "html", html: SIMPLE, blocked: [] });
    const edited = SIMPLE.replace("Ventas", "Ventas y soporte");
    st = switchSigMode(st, "visual", edited);
    expect(st).toEqual({ mode: "visual", html: edited, blocked: [] });
  });

  it("does not go back to visual with a table: stays in HTML losing nothing", () => {
    let st = switchSigMode(initialSigState(SIMPLE), "html", SIMPLE);
    st = switchSigMode(st, "visual", TABLE);
    expect(st.mode).toBe("html");
    expect(st.html).toBe(TABLE);
    expect(st.blocked).toEqual(["tables"]);
  });
});

describe("signature: images", () => {
  it("counts only external images", () => {
    const html = `<img src="https://cdn.test/a.png"><img src='http://x.test/b.gif'><img src="//x.test/c.png"><img src="/api/mail/signature-images/sgi_1"><img src="cid:x@y">`;
    expect(externalImageCount(html)).toBe(3);
    expect(externalImageCount(SIMPLE)).toBe(0);
  });

  it("validates type and size before upload", () => {
    expect(imageFileProblem({ type: "image/png", size: 1000, name: "a.png" })).toBeNull();
    expect(imageFileProblem({ type: "image/svg+xml", size: 10, name: "a.svg" })).toMatch(/isn't a PNG, JPEG, GIF or WebP image/);
    expect(inSpanish(() => imageFileProblem({ type: "image/svg+xml", size: 10, name: "a.svg" }))).toMatch(/no es una imagen/);
    expect(imageFileProblem({ type: "image/jpeg", size: 2 * 1024 * 1024, name: "b.jpg" })).toMatch(/1 MB/);
  });

  it("escaped image tag", () => {
    expect(imageTag("/api/mail/signature-images/sgi_1", 120, 'Logo "A" <b>')).toBe('<img src="/api/mail/signature-images/sgi_1" alt="Logo &quot;A&quot; &lt;b>" width="120">');
  });

  it("import: uses the clipboard text/html if the signature was pasted already formatted", () => {
    expect(pastedSignatureHtml("<table><tr><td>x</td></tr></table>", "")).toBe("<table><tr><td>x</td></tr></table>");
    const clip = `<html><body><!--StartFragment--><table><tr><td>Ana</td></tr></table><!--EndFragment--></body></html>`;
    expect(pastedSignatureHtml("Ana", clip)).toBe("<table><tr><td>Ana</td></tr></table>");
    expect(pastedSignatureHtml("Ana", "")).toBe("Ana");
  });
});
