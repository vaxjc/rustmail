// Presentation images. Uploaded to Drive (the uploader's "Presentation images" folder)
// and registered in the presentation (`/api/slides/{deck}/assets`): that way anyone who can see the
// presentation sees the image, even if the Drive file isn't shared with them. In the model the image
// is "asset:ID"; to render it, `/api/slides/{deck}/assets/{ID}` is requested.
import { req } from "../../api";
import { driveApi, uploadFile, type Item } from "../../drive/driveApi";
import { messages, t } from "../i18n";

export const ASSET_PREFIX = "asset:";
/** Names the images folder has had (both languages): an existing one is reused whatever the language. */
const FOLDER_NAMES = [messages.en["assets.folder"], messages.es["assets.folder"]];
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
      const found = root.items.find((i) => i.kind === "folder" && FOLDER_NAMES.includes(i.name) && !i.trashed_at);
      if (found) return found.id;
      const r = await driveApi.createFolder(t("assets.folder"), null);
      return r.item.id;
    })().catch((err) => {
      folderPromise = null;
      throw err;
    });
  }
  return folderPromise;
}

/** Scales down huge images before uploading (max. 2400 px per side); the rest are uploaded as is. */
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

/** Uploads an image to Drive and registers it in the presentation. Returns the model `src` and the item. */
export async function uploadImage(deckId: string, file: Blob, name = `${t("assets.imageName")}.png`): Promise<{ src: string; item: Item; width: number; height: number }> {
  const folder = await imagesFolder();
  const f = await downscale(file, name);
  const size = await imageSize(f);
  const item = await uploadFile(f, folder, () => undefined, f.name || name).promise;
  return { ...(await registerAsset(deckId, item.id)), item, ...size };
}

/** Registers an image that's already in Drive in the presentation. */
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

/** Reads a model image as a data URL (for exporting to PPTX/PNG). */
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
