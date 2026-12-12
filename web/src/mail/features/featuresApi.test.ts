import { describe, expect, it } from "vitest";
import { bytesToGb, fmtBytes, gbToBytes } from "./featuresApi";

describe("mail quota helpers", () => {
  it("turns the GB typed in the quota dialog into bytes", () => {
    expect(gbToBytes("1")).toBe(1024 ** 3);
    expect(gbToBytes("2,5")).toBe(Math.round(2.5 * 1024 ** 3));
    expect(gbToBytes("0.5")).toBe(512 * 1024 ** 2);
  });

  it("rejects empty, zero, negative and non-numeric limits", () => {
    for (const s of ["", "0", "-3", "abc"]) expect(gbToBytes(s)).toBeNull();
  });

  it("shows a stored limit back in GB", () => {
    expect(bytesToGb(null)).toBe("");
    expect(bytesToGb(0)).toBe("");
    expect(bytesToGb(10 * 1024 ** 3)).toBe("10");
    expect(bytesToGb(gbToBytes("1.25"))).toBe("1.25");
  });

  it("formats usage with binary units", () => {
    expect(fmtBytes(512, "en")).toBe("512 B");
    expect(fmtBytes(1536, "en")).toBe("1.5 KB");
    expect(fmtBytes(200 * 1024 ** 2, "en")).toBe("200 MB");
  });
});
