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

const SIMPLE = `<div><b>Ana Ruiz</b> · <i>Ventas</i></div><div><a href="https://empresa.test"><img src="/api/mail/signature-images/sgi_1" alt="Logo" width="120"></a></div><ul><li>Tel. 600</li></ul>`;
const TABLE = `<table cellpadding="0" style="border-collapse:collapse"><tbody><tr><td style="padding:4px"><img src="/api/mail/signature-images/sgi_1"></td><td><b>Ana</b></td></tr></tbody></table>`;

describe("firma: modo HTML y editor visual", () => {
  it("lo sencillo se edita en visual", () => {
    expect(visualUnsupported(SIMPLE)).toEqual([]);
    expect(initialSigState(SIMPLE).mode).toBe("visual");
  });

  it("detecta tablas y otras estructuras que el editor visual rompería", () => {
    expect(visualUnsupported(TABLE)).toEqual(["tablas"]);
    expect(visualUnsupported("<h2>Ana</h2><hr><center>x</center>")).toEqual(["títulos", "líneas horizontales", "centrado antiguo"]);
    expect(visualUnsupported("<!-- <table> --><style>table{}</style><b>x</b>")).toEqual([]);
    expect(initialSigState(TABLE)).toEqual({ mode: "html", html: TABLE, blocked: ["tablas"] });
  });

  it("ida y vuelta visual → HTML → visual sin cambiar el HTML", () => {
    let st = initialSigState(SIMPLE);
    st = switchSigMode(st, "html", SIMPLE);
    expect(st).toEqual({ mode: "html", html: SIMPLE, blocked: [] });
    const edited = SIMPLE.replace("Ventas", "Ventas y soporte");
    st = switchSigMode(st, "visual", edited);
    expect(st).toEqual({ mode: "visual", html: edited, blocked: [] });
  });

  it("no vuelve a visual con una tabla: se queda en HTML sin perder nada", () => {
    let st = switchSigMode(initialSigState(SIMPLE), "html", SIMPLE);
    st = switchSigMode(st, "visual", TABLE);
    expect(st.mode).toBe("html");
    expect(st.html).toBe(TABLE);
    expect(st.blocked).toEqual(["tablas"]);
  });
});

describe("firma: imágenes", () => {
  it("cuenta solo las imágenes externas", () => {
    const html = `<img src="https://cdn.test/a.png"><img src='http://x.test/b.gif'><img src="//x.test/c.png"><img src="/api/mail/signature-images/sgi_1"><img src="cid:x@y">`;
    expect(externalImageCount(html)).toBe(3);
    expect(externalImageCount(SIMPLE)).toBe(0);
  });

  it("valida tipo y tamaño antes de subir", () => {
    expect(imageFileProblem({ type: "image/png", size: 1000, name: "a.png" })).toBeNull();
    expect(imageFileProblem({ type: "image/svg+xml", size: 10, name: "a.svg" })).toMatch(/no es una imagen/);
    expect(imageFileProblem({ type: "image/jpeg", size: 2 * 1024 * 1024, name: "b.jpg" })).toMatch(/1 MB/);
  });

  it("etiqueta de imagen escapada", () => {
    expect(imageTag("/api/mail/signature-images/sgi_1", 120, 'Logo "A" <b>')).toBe('<img src="/api/mail/signature-images/sgi_1" alt="Logo &quot;A&quot; &lt;b>" width="120">');
  });

  it("importar: usa el text/html del portapapeles si se pegó la firma ya formateada", () => {
    expect(pastedSignatureHtml("<table><tr><td>x</td></tr></table>", "")).toBe("<table><tr><td>x</td></tr></table>");
    const clip = `<html><body><!--StartFragment--><table><tr><td>Ana</td></tr></table><!--EndFragment--></body></html>`;
    expect(pastedSignatureHtml("Ana", clip)).toBe("<table><tr><td>Ana</td></tr></table>");
    expect(pastedSignatureHtml("Ana", "")).toBe("Ana");
  });
});
