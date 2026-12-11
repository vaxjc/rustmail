/**
 * Geometría del recorte cuadrado de la foto de perfil (sin DOM, para poder probarla).
 *
 * La imagen (`w`×`h` px) se dibuja escalada sobre un visor cuadrado de `view` px. Con zoom 1 la cubre
 * justo (el lado corto llena el visor); `x`/`y` es la esquina superior izquierda de la imagen en el visor
 * (≤ 0) y siempre se ajusta para que no quede hueco.
 */
export type Crop = { zoom: number; x: number; y: number };

export const MIN_ZOOM = 1;
export const MAX_ZOOM = 4;
/** Lado de la imagen que se sube. */
export const OUTPUT = 512;

export function baseScale(w: number, h: number, view: number): number {
  return view / Math.min(w, h);
}

/** Ajusta la posición para que la imagen cubra todo el visor. */
export function clamp(c: Crop, w: number, h: number, view: number): Crop {
  const zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, c.zoom));
  const s = baseScale(w, h, view) * zoom;
  const minX = view - w * s;
  const minY = view - h * s;
  return { zoom, x: Math.min(0, Math.max(minX, c.x)), y: Math.min(0, Math.max(minY, c.y)) };
}

/** Recorte inicial: centrado, sin zoom. */
export function centered(w: number, h: number, view: number): Crop {
  const s = baseScale(w, h, view);
  return clamp({ zoom: 1, x: (view - w * s) / 2, y: (view - h * s) / 2 }, w, h, view);
}

/** Cambia el zoom manteniendo fijo el punto (`cx`, `cy`) del visor (por defecto, el centro). */
export function zoomTo(c: Crop, zoom: number, w: number, h: number, view: number, cx = view / 2, cy = view / 2): Crop {
  const z = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
  const k = z / c.zoom;
  return clamp({ zoom: z, x: cx - (cx - c.x) * k, y: cy - (cy - c.y) * k }, w, h, view);
}

/** Mueve la imagen `dx`, `dy` píxeles del visor. */
export function pan(c: Crop, dx: number, dy: number, w: number, h: number, view: number): Crop {
  return clamp({ ...c, x: c.x + dx, y: c.y + dy }, w, h, view);
}

/** Rectángulo de origen (en píxeles de la imagen) que se ve en el visor: lo que se exporta. */
export function sourceRect(c: Crop, w: number, h: number, view: number): { sx: number; sy: number; size: number } {
  const s = baseScale(w, h, view) * c.zoom;
  return { sx: -c.x / s, sy: -c.y / s, size: view / s };
}
