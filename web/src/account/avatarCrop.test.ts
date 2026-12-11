import { describe, expect, it } from "vitest";
import { MAX_ZOOM, centered, clamp, pan, sourceRect, zoomTo } from "./avatarCrop";

describe("recorte de la foto de perfil", () => {
  it("centra una imagen apaisada y exporta el cuadrado central", () => {
    const c = centered(1200, 800, 300);
    expect(c.zoom).toBe(1);
    expect(c.y).toBe(0);
    const r = sourceRect(c, 1200, 800, 300);
    expect(r.size).toBeCloseTo(800);
    expect(r.sx).toBeCloseTo(200);
    expect(r.sy).toBeCloseTo(0);
  });

  it("no deja huecos al arrastrar", () => {
    const c = centered(1200, 800, 300);
    const left = pan(c, 10_000, 10_000, 1200, 800, 300);
    expect(left.x).toBe(0);
    expect(left.y).toBe(0);
    const right = pan(c, -10_000, 0, 1200, 800, 300);
    expect(sourceRect(right, 1200, 800, 300).sx + 800).toBeCloseTo(1200);
  });

  it("acerca sobre el centro y respeta los límites", () => {
    const c = centered(1000, 1000, 250);
    const z = zoomTo(c, 2, 1000, 1000, 250);
    const r = sourceRect(z, 1000, 1000, 250);
    expect(r.size).toBeCloseTo(500);
    expect(r.sx).toBeCloseTo(250);
    expect(zoomTo(z, 99, 1000, 1000, 250).zoom).toBe(MAX_ZOOM);
    expect(clamp({ zoom: 0.1, x: 5, y: 5 }, 1000, 1000, 250)).toEqual({ zoom: 1, x: 0, y: 0 });
  });
});
