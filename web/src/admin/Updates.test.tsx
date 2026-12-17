import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { UpdateStatus } from "../api";
import { inSpanish } from "../lib/i18n/test-utils";
import { UpdateBanner, UpdateCard } from "./Updates";

const base: UpdateStatus = { current: "0.1.0", enabled: true, locked: false, available: false, checked_at: 1_800_000_000, latest: { version: "0.1.0", url: "https://example.com/v0.1.0", published_at: "2026-12-12T00:50:01Z" }, error: null };
const newer: UpdateStatus = { ...base, available: true, latest: { version: "0.2.0", url: "https://example.com/v0.2.0", published_at: "2027-01-10T00:00:00Z" } };
const card = (status: UpdateStatus) => renderToStaticMarkup(<UpdateCard status={status} busy={false} error={null} check={() => {}} setEnabled={() => {}} />);

describe("new version notice", () => {
  it("only appears when there is a newer version", () => {
    expect(renderToStaticMarkup(<UpdateBanner status={base} />)).toBe("");
    const html = renderToStaticMarkup(<UpdateBanner status={newer} />);
    expect(html).toContain("RustMail 0.2.0 is available.");
    expect(html).toContain('href="https://example.com/v0.2.0"');
    expect(inSpanish(() => renderToStaticMarkup(<UpdateBanner status={newer} />))).toContain("RustMail 0.2.0 está disponible.");
  });

  it("says what happened with the last check", () => {
    expect(card(base)).toContain("You have the latest version.");
    expect(card(newer)).toContain("Latest version: 0.2.0");
    expect(card({ ...base, latest: null, checked_at: null })).toContain("Not checked yet.");
    expect(card({ ...base, error: "HTTP 503" })).toContain("Couldn&#x27;t check: HTTP 503");
  });

  it("turned off, it doesn't offer to check; turned off on the server, it can't be changed", () => {
    expect(card({ ...base, enabled: false })).not.toContain("Check now");
    const html = card({ ...base, enabled: false, locked: true });
    expect(html).toContain("RUSTMAIL_UPDATE_CHECK");
    expect(html).toContain("disabled");
  });
});
