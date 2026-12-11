// Imágenes de las presentaciones. Se suben a Drive (carpeta «Imágenes de presentaciones» de quien las
// sube) y se registran en la presentación (`/api/slides/{deck}/assets`): así cualquiera que pueda ver la
// presentación ve la imagen, aunque el archivo de Drive no esté compartido con él. En el modelo la imagen
// es «asset:ID»; para pintarla se pide a `/api/slides/{deck}/assets/{ID}`.
import { req } from "../../api";
import { driveApi, uploadFile, type Item } from "../../drive/driveApi";

export const ASSET_PREFIX = "asset:";
const FOLDER = "Imágenes de presentaciones";
const e = encodeURIComponent;

export function assetUrl(deckId: string, src: string): string {
  if (src.startsWith(ASSET_PREFIX)) return `/api/slides/${e(deckId)}/assets/${e(src.slice(ASSET_PREFIX.length))}`;
  return src;
}

let folderPromise: Promise<string> | null = null;

async function imagesFolder(): Promise<string> {
  if (!folderPromise) {
    folderPromise = (async () => {
      const root = await driveApi.list(null);
      const found = root.items.find((i) => i.kind === "folder" && i.name === FOLDER && !i.trashed_at);
      if (found) return found.id;
      const r = await driveApi.createFolder(FOLDER, null);
      return r.item.id;
    })().catch((err) => {
      folderPromise = null;
      throw err;
    });
  }
  return folderPromise;
}

/** Reduce imágenes enormes antes de subirlas (máx. 2400 px de lado); las demás se suben tal cual. */
async function downscale(file: Blob, name: string): Promise<File> {
  const f = file instanceof File ? file : new File([file], name, { type: file.type });
  if (!/^image\/(png|jpeg|webp)$/.test(f.type) || f.size < 1.5 * 1024 * 1024) return f;
  try {
    const bmp = await createImageBitmap(f);
    const max = 2400;
    const k = Math.min(1, max / Math.max(bmp.width, bmp.height));
    if (k >= 1) return f;
    const c = document.createElement("canvas");
    c.width = Math.round(bmp.width * k);
    c.height = Math.round(bmp.height * k);
    c.getContext("2d")!.drawImage(bmp, 0, 0, c.width, c.height);
    const type = f.type === "image/png" ? "image/png" : "image/jpeg";
    const blob = await new Promise<Blob | null>((res) => c.toBlob(res, type, 0.88));
    return blob ? new File([blob], f.name, { type }) : f;
  } catch {
    return f;
  }
}

/** Sube una imagen a Drive y la registra en la presentación. Devuelve el `src` del modelo y el elemento. */
export async function uploadImage(deckId: string, file: Blob, name = "imagen.png"): Promise<{ src: string; item: Item; width: number; height: number }> {
  const folder = await imagesFolder();
  const f = await downscale(file, name);
  const size = await imageSize(f);
  const item = await uploadFile(f, folder, () => undefined, f.name || name).promise;
  return { ...(await registerAsset(deckId, item.id)), item, ...size };
}

/** Registra en la presentación una imagen que ya está en Drive. */
export async function registerAsset(deckId: string, itemId: string): Promise<{ src: string }> {
  await req("POST", `/api/slides/${e(deckId)}/assets`, { item_id: itemId });
  return { src: ASSET_PREFIX + itemId };
}

export async function imageSize(f: Blob): Promise<{ width: number; height: number }> {
  try {
    const bmp = await createImageBitmap(f);
    return { width: bmp.width, height: bmp.height };
  } catch {
    return { width: 800, height: 600 };
  }
}

export function dataUrlToBlob(url: string): Blob {
  const [head, data] = url.split(",", 2);
  const mime = head.match(/data:([^;]+)/)?.[1] ?? "application/octet-stream";
  const bin = atob(data ?? "");
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return new Blob([out], { type: mime });
}

/** Lee una imagen del modelo como data URL (para exportar a PPTX/PNG). */
export async function srcToDataUrl(deckId: string, src: string): Promise<string | null> {
  if (src.startsWith("data:")) return src;
  try {
    const res = await fetch(assetUrl(deckId, src), { credentials: "same-origin" });
    if (!res.ok) return null;
    const blob = await res.blob();
    return await new Promise((resolve) => {
      const r = new FileReader();
      r.onload = () => resolve(String(r.result));
      r.onerror = () => resolve(null);
      r.readAsDataURL(blob);
    });
  } catch {
    return null;
  }
}
