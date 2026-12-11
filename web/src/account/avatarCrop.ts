/**
 * Geometry of the square profile photo crop (no DOM, so it can be tested).
 *
 * The image (`w`×`h` px) is drawn scaled over a square viewport of `view` px. At zoom 1 it covers it
 * exactly (the short side fills the viewport); `x`/`y` is the image's top-left corner in the viewport
 * (≤ 0) and is always adjusted so no gap is left.
 */
export type Crop = { zoom: number; x: number; y: number };

export const MIN_ZOOM = 1;
export const MAX_ZOOM = 4;
/** Side length of the uploaded image. */
export const OUTPUT = 512;

export function baseScale(w: number, h: number, view: number): number {
  return view / Math.min(w, h);
}

/** Adjusts the position so the image covers the whole viewport. */
export function clamp(c: Crop, w: number, h: number, view: number): Crop {
  const zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, c.zoom));
  const s = baseScale(w, h, view) * zoom;
  const minX = view - w * s;
  const minY = view - h * s;
  return { zoom, x: Math.min(0, Math.max(minX, c.x)), y: Math.min(0, Math.max(minY, c.y)) };
}

/** Initial crop: centred, no zoom. */
export function centered(w: number, h: number, view: number): Crop {
  const s = baseScale(w, h, view);
  return clamp({ zoom: 1, x: (view - w * s) / 2, y: (view - h * s) / 2 }, w, h, view);
}

/** Changes the zoom keeping the viewport point (`cx`, `cy`) fixed (by default, the centre). */
export function zoomTo(c: Crop, zoom: number, w: number, h: number, view: number, cx = view / 2, cy = view / 2): Crop {
  const z = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
  const k = z / c.zoom;
  return clamp({ zoom: z, x: cx - (cx - c.x) * k, y: cy - (cy - c.y) * k }, w, h, view);
}

/** Moves the image `dx`, `dy` viewport pixels. */
export function pan(c: Crop, dx: number, dy: number, w: number, h: number, view: number): Crop {
  return clamp({ ...c, x: c.x + dx, y: c.y + dy }, w, h, view);
}

/** Source rectangle (in image pixels) visible in the viewport: what gets exported. */
export function sourceRect(c: Crop, w: number, h: number, view: number): { sx: number; sy: number; size: number } {
  const s = baseScale(w, h, view) * c.zoom;
  return { sx: -c.x / s, sy: -c.y / s, size: view / s };
}
