import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { UpdateRun, UpdateStatus } from "../api";
import { inSpanish } from "../lib/i18n/test-utils";
import { RunProgress, UpdateBanner, UpdateCard, UpdateDialogs, type Updates } from "./Updates";

const base: UpdateStatus = { method: null, run: null, current: "0.1.0", enabled: true, locked: false, available: false, checked_at: 1_800_000_000, latest: { version: "0.1.0", url: "https://example.com/v0.1.0", published_at: "2026-12-12T00:50:01Z" }, error: null };
const newer: UpdateStatus = { ...base, available: true, latest: { version: "0.2.0", url: "https://example.com/v0.2.0", published_at: "2027-01-10T00:00:00Z" } };
const props = (status: UpdateStatus, dialog: Updates["dialog"] = null): Updates => ({
  status, dialog, busy: false, error: null, check: () => {}, setEnabled: () => {}, install: () => {}, setWebhook: async () => true, open: () => {},
});
const card = (status: UpdateStatus) => renderToStaticMarkup(<UpdateCard {...props(status)} />);
const run: UpdateRun = { from: "0.1.0", to: "0.2.0", stage: "backup", started_at: 1, updated_at: 1, reason: null, detail: null, backup: null };

describe("new version notice", () => {
  it("only appears when there is a newer version", () => {
    expect(renderToStaticMarkup(<UpdateBanner status={base} open={() => {}} />)).toBe("");
    const html = renderToStaticMarkup(<UpdateBanner status={newer} open={() => {}} />);
    expect(html).toContain("RustMail 0.2.0 is available.");
    expect(html).toContain('href="https://example.com/v0.2.0"');
    expect(inSpanish(() => renderToStaticMarkup(<UpdateBanner status={newer} open={() => {}} />))).toContain("RustMail 0.2.0 está disponible.");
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

  it("offers the button only if someone can install it", () => {
    const banner = (s: UpdateStatus) => renderToStaticMarkup(<UpdateBanner status={s} open={() => {}} />);
    expect(banner(newer)).toContain("Set up");
    expect(banner(newer)).not.toContain("Update now");
    expect(banner({ ...newer, method: "webhook" })).toContain("Update now");
    expect(card({ ...base, method: "webhook" })).toContain("through your panel");
    expect(card({ ...base, method: "host" })).not.toContain("Change");
  });

  it("asks first and then shows how it's going", () => {
    const dialog = (r: UpdateRun | null) => renderToStaticMarkup(<UpdateDialogs {...props({ ...newer, method: "host", run: r }, "install")} />);
    expect(dialog(null)).toContain("Back up and update");
    expect(dialog(run)).not.toContain("Back up and update");
    expect(dialog({ ...run, stage: "done", backup: "b.obk" })).toContain("Reload the page");
    expect(dialog({ ...run, stage: "failed", reason: "timeout", backup: "b.obk" })).toContain("Try again");
    // A failure from an earlier version isn't about this one.
    expect(dialog({ ...run, to: "0.1.5", stage: "failed", reason: "timeout" })).toContain("Back up and update");
  });

  it("explains what failed", () => {
    const html = renderToStaticMarkup(<RunProgress run={{ ...run, stage: "failed", reason: "rejected", detail: "HTTP 404", backup: "b.obk" }} />);
    expect(html).toContain("accept the update");
    expect(html).toContain("HTTP 404");
    expect(html).toContain("Backup: b.obk");
  });
});
