import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { inSpanish } from "../lib/i18n/test-utils";
import { ReadinessDetails, ReadinessPanel, ReadinessSummary } from "./Readiness";
import type { Check, Level, Readiness } from "./sendingApi";

const check = (id: string, status: Level): Check => ({ id, title: `Title ${id}`, status, detail: `Detail ${id}` });
const report = (...checks: Check[]): Readiness => ({
  ip: "203.0.113.5",
  hostname: "mail.example.com",
  checks,
  records: [{ kind: "A", host: "mail.example.com", value: "203.0.113.5", note: "", status: "ok" }],
  ready: !checks.some((c) => c.status === "fail"),
  checked_at: 1_800_000_000,
});

describe("can this server send email?", () => {
  it("sums up how many things need attention", () => {
    const r = report(check("a", "fail"), check("b", "fail"), check("c", "warn"), check("d", "ok"));
    const html = renderToStaticMarkup(<ReadinessSummary report={r} />);
    expect(html).toContain("2 things to fix");
    expect(html).toContain("1 to review");
    expect(inSpanish(() => renderToStaticMarkup(<ReadinessSummary report={r} />))).toContain("2 cosas por arreglar");
    expect(renderToStaticMarkup(<ReadinessSummary report={report(check("a", "fail"))} />)).toContain("1 thing to fix");
  });

  it("says everything is fine only if every check passed", () => {
    expect(renderToStaticMarkup(<ReadinessSummary report={report(check("a", "ok"))} />)).toContain("Everything is fine.");
    const html = renderToStaticMarkup(<ReadinessSummary report={report(check("a", "ok"), check("b", "unknown"))} />);
    expect(html).not.toContain("Everything is fine.");
    expect(html).toContain("be checked: 1");
  });

  it("the details show what's pending first and fold the rest", () => {
    const html = renderToStaticMarkup(<ReadinessDetails report={report(check("good", "ok"), check("look", "warn"), check("bad", "fail"))} />);
    expect(html.indexOf("Detail bad")).toBeLessThan(html.indexOf("Detail look"));
    expect(html).toContain("1 correct check");
    expect(html).not.toContain("Detail good");
    expect(html).not.toContain("203.0.113.5");
  });

  it("the page only has the summary", () => {
    const html = renderToStaticMarkup(<ReadinessPanel />);
    expect(html).toContain("Not checked yet.");
    expect(html).not.toContain("dialog");
  });
});
