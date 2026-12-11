import { describe, expect, it } from "vitest";
import { migrateLegacyStorage } from "./legacyStorage";

class Mem implements Storage {
  m = new Map<string, string>();
  get length() { return this.m.size; }
  clear() { this.m.clear(); }
  getItem(k: string) { return this.m.has(k) ? this.m.get(k)! : null; }
  key(i: number) { return [...this.m.keys()][i] ?? null; }
  removeItem(k: string) { this.m.delete(k); }
  setItem(k: string, v: string) { this.m.set(k, v); }
}

describe("migrateLegacyStorage", () => {
  it("copia las claves orbita.* / orbita-* y respeta las nuevas", () => {
    const s = new Mem();
    s.setItem("orbita.sidebar", "collapsed");
    s.setItem("orbita-slides-clipboard", "x");
    s.setItem("orbita.drive.layout", "grid");
    s.setItem("rustmail.drive.layout", "list");
    s.setItem("otra", "1");
    expect(migrateLegacyStorage([s])).toBe(3);
    expect(s.getItem("rustmail.sidebar")).toBe("collapsed");
    expect(s.getItem("rustmail-slides-clipboard")).toBe("x");
    expect(s.getItem("rustmail.drive.layout")).toBe("list");
    expect(s.getItem("orbita.sidebar")).toBeNull();
    expect(s.getItem("otra")).toBe("1");
  });
});
