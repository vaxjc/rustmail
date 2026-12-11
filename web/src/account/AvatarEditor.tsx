/**
 * Dialog to choose, crop and upload a profile photo (your own or, in admin, someone else's).
 *
 * All in the browser with <canvas> (no dependencies): choose, drag or paste an image; square crop
 * with zoom (slider, wheel or pinch) and drag (mouse or finger); keyboard (arrows
 * to move, + and − to zoom, 0 to recenter); round preview. "Save" exports
 * 512×512 as WebP (JPEG if the browser can't) and calls `onUpload`. The server re-encodes it.
 */
import { useCallback, useEffect, useId, useRef, useState, type DragEvent, type KeyboardEvent, type PointerEvent, type WheelEvent } from "react";
import { ImagePlus, Trash2, ZoomIn, ZoomOut } from "lucide-react";
import { Avatar, Dialog } from "../lib/ui";
import { MAX_ZOOM, MIN_ZOOM, OUTPUT, centered, pan, sourceRect, zoomTo, type Crop } from "./avatarCrop";
import { t as tr, useT } from "./security.i18n";
import "./avatar.css";

const ACCEPT = ["image/png", "image/jpeg", "image/webp"];
/** What is accepted from disk (scaled down here to 512 px before uploading). */
const MAX_INPUT_BYTES = 25 * 1024 * 1024;
const MAX_INPUT_SIDE = 8192;

type Loaded = { img: HTMLImageElement; w: number; h: number; url: string };

function draw(canvas: HTMLCanvasElement | null, l: Loaded | null, c: Crop | null, view: number, px: number) {
  if (!canvas) return;
  const dpr = px === view ? Math.min(window.devicePixelRatio || 1, 3) : 1;
  const side = Math.round(px * dpr);
  if (canvas.width !== side) canvas.width = side;
  if (canvas.height !== side) canvas.height = side;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.clearRect(0, 0, side, side);
  if (!l || !c) return;
  const r = sourceRect(c, l.w, l.h, view);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(l.img, r.sx, r.sy, r.size, r.size, 0, 0, side, side);
}

function toBlob(canvas: HTMLCanvasElement, type: string, quality: number): Promise<Blob | null> {
  return new Promise((resolve) => canvas.toBlob(resolve, type, quality));
}

/** Exports the crop at 512×512: WebP if the browser can produce it, otherwise JPEG. */
async function exportCrop(l: Loaded, c: Crop, view: number): Promise<Blob> {
  const canvas = document.createElement("canvas");
  draw(canvas, l, c, view, OUTPUT);
  for (const [type, q] of [["image/webp", 0.9], ["image/jpeg", 0.9], ["image/jpeg", 0.75]] as const) {
    const b = await toBlob(canvas, type, q);
    if (b && b.type === type && b.size <= 2 * 1024 * 1024) return b;
  }
  throw new Error(tr("avatar.prepareFailed"));
}

export function AvatarEditor({
  name,
  current,
  title,
  onUpload,
  onRemove,
  onClose,
}: {
  /** Name (for the initials when there is no photo). */
  name: string;
  /** Current photo, if any. */
  current?: string | null;
  title?: string;
  onUpload: (img: Blob) => Promise<void>;
  onRemove?: () => Promise<void>;
  onClose: () => void;
}) {
  const t = useT();
  const [view] = useState(() => Math.max(200, Math.min(300, (typeof window === "undefined" ? 360 : window.innerWidth) - 80)));
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [crop, setCrop] = useState<Crop | null>(null);
  const [busy, setBusy] = useState<"save" | "remove" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [over, setOver] = useState(false);
  const stage = useRef<HTMLCanvasElement>(null);
  const preview = useRef<HTMLCanvasElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const pinch = useRef<{ dist: number; zoom: number } | null>(null);
  const ids = useId();
  const helpId = `${ids}-help`;
  const zoomId = `${ids}-zoom`;

  // Release the object URL when the image changes or the dialog closes.
  useEffect(() => () => {
    if (loaded) URL.revokeObjectURL(loaded.url);
  }, [loaded]);

  useEffect(() => {
    draw(stage.current, loaded, crop, view, view);
    draw(preview.current, loaded, crop, view, 96);
  }, [loaded, crop, view]);

  const openFile = useCallback(
    async (file: File | null | undefined) => {
      if (!file) return;
      setError(null);
      if (file.type && !ACCEPT.includes(file.type)) {
        setError(t("avatar.badType"));
        return;
      }
      if (file.size > MAX_INPUT_BYTES) {
        setError(t("avatar.tooLarge"));
        return;
      }
      const url = URL.createObjectURL(file);
      const img = new Image();
      img.decoding = "async";
      img.src = url;
      try {
        await img.decode();
      } catch {
        URL.revokeObjectURL(url);
        setError(t("avatar.unreadable"));
        return;
      }
      const w = img.naturalWidth;
      const h = img.naturalHeight;
      if (!w || !h || w > MAX_INPUT_SIDE || h > MAX_INPUT_SIDE) {
        URL.revokeObjectURL(url);
        setError(t("avatar.badSize"));
        return;
      }
      setLoaded({ img, w, h, url });
      setCrop(centered(w, h, view));
      window.setTimeout(() => stage.current?.focus(), 0);
    },
    [view, t],
  );

  // Paste an image (Ctrl/Cmd+V) while the dialog is open.
  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      const item = [...(e.clipboardData?.items ?? [])].find((i) => i.kind === "file" && i.type.startsWith("image/"));
      if (!item) return;
      e.preventDefault();
      void openFile(item.getAsFile());
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [openFile]);

  const setZoom = (z: number, cx?: number, cy?: number) => {
    if (!loaded || !crop) return;
    setCrop(zoomTo(crop, z, loaded.w, loaded.h, view, cx, cy));
  };

  const local = (e: { clientX: number; clientY: number }) => {
    const r = stage.current!.getBoundingClientRect();
    return { x: ((e.clientX - r.left) * view) / r.width, y: ((e.clientY - r.top) * view) / r.height };
  };

  const onPointerDown = (e: PointerEvent<HTMLCanvasElement>) => {
    if (!loaded) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    pointers.current.set(e.pointerId, local(e));
    if (pointers.current.size === 2 && crop) {
      const [a, b] = [...pointers.current.values()];
      pinch.current = { dist: Math.hypot(a.x - b.x, a.y - b.y) || 1, zoom: crop.zoom };
    }
  };

  const onPointerMove = (e: PointerEvent<HTMLCanvasElement>) => {
    const prev = pointers.current.get(e.pointerId);
    if (!prev || !loaded || !crop) return;
    const p = local(e);
    pointers.current.set(e.pointerId, p);
    if (pointers.current.size >= 2 && pinch.current) {
      const [a, b] = [...pointers.current.values()];
      const dist = Math.hypot(a.x - b.x, a.y - b.y);
      setCrop(zoomTo(crop, (pinch.current.zoom * dist) / pinch.current.dist, loaded.w, loaded.h, view, (a.x + b.x) / 2, (a.y + b.y) / 2));
      return;
    }
    setCrop(pan(crop, p.x - prev.x, p.y - prev.y, loaded.w, loaded.h, view));
  };

  const onPointerUp = (e: PointerEvent<HTMLCanvasElement>) => {
    pointers.current.delete(e.pointerId);
    if (pointers.current.size < 2) pinch.current = null;
  };

  const onWheel = (e: WheelEvent<HTMLCanvasElement>) => {
    if (!crop) return;
    const p = local(e);
    setZoom(crop.zoom * (e.deltaY < 0 ? 1.1 : 1 / 1.1), p.x, p.y);
  };

  const onKey = (e: KeyboardEvent<HTMLCanvasElement>) => {
    if (!loaded || !crop) return;
    const step = e.shiftKey ? 32 : 8;
    const moves: Record<string, [number, number]> = { ArrowLeft: [step, 0], ArrowRight: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] };
    if (moves[e.key]) {
      e.preventDefault();
      setCrop(pan(crop, moves[e.key][0], moves[e.key][1], loaded.w, loaded.h, view));
    } else if (e.key === "+" || e.key === "=") {
      e.preventDefault();
      setZoom(crop.zoom + 0.1);
    } else if (e.key === "-" || e.key === "_") {
      e.preventDefault();
      setZoom(crop.zoom - 0.1);
    } else if (e.key === "0") {
      e.preventDefault();
      setCrop(centered(loaded.w, loaded.h, view));
    }
  };

  const onDrop = (e: DragEvent) => {
    e.preventDefault();
    setOver(false);
    void openFile(e.dataTransfer.files?.[0]);
  };

  const save = async () => {
    if (!loaded || !crop) return;
    setBusy("save");
    setError(null);
    try {
      await onUpload(await exportCrop(loaded, crop, view));
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("avatar.saveFailed"));
    } finally {
      setBusy(null);
    }
  };

  const remove = async () => {
    if (!onRemove) return;
    setBusy("remove");
    setError(null);
    try {
      await onRemove();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("avatar.removeFailed"));
    } finally {
      setBusy(null);
    }
  };

  const picker = (
    <input
      ref={fileInput}
      type="file"
      accept={ACCEPT.join(",")}
      className="avatar-file"
      aria-label={t("avatar.pick")}
      onChange={(e) => {
        void openFile(e.target.files?.[0]);
        e.target.value = "";
      }}
    />
  );

  return (
    <Dialog
      title={title ?? t("avatar.title")}
      onClose={onClose}
      width={420}
      footer={
        <>
          {current && onRemove && (
            <button type="button" className="btn text danger avatar-remove" onClick={() => void remove()} disabled={!!busy}>
              <Trash2 size={16} /> {busy === "remove" ? t("avatar.removing") : t("avatar.remove")}
            </button>
          )}
          <button type="button" className="btn outline" onClick={onClose} disabled={!!busy}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" onClick={() => void save()} disabled={!loaded || !!busy}>
            {busy === "save" ? t("action.saving") : t("action.save")}
          </button>
        </>
      }
    >
      {picker}
      {!loaded ? (
        <div
          className={over ? "avatar-drop over" : "avatar-drop"}
          onDragOver={(e) => {
            e.preventDefault();
            setOver(true);
          }}
          onDragLeave={() => setOver(false)}
          onDrop={onDrop}
        >
          <Avatar name={name} src={current ?? null} size={96} />
          <button type="button" className="btn primary" onClick={() => fileInput.current?.click()}>
            <ImagePlus size={16} /> {t("avatar.choose")}
          </button>
          <p className="muted small">{t("avatar.dropHint")}</p>
        </div>
      ) : (
        <div className="avatar-editor" onDragOver={(e) => e.preventDefault()} onDrop={onDrop}>
          <div className="avatar-stage" style={{ width: view, height: view }}>
            <canvas
              ref={stage}
              tabIndex={0}
              role="img"
              aria-label={t("avatar.stage")}
              aria-describedby={helpId}
              style={{ width: view, height: view }}
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={onPointerUp}
              onWheel={onWheel}
              onKeyDown={onKey}
            />
            <span className="avatar-mask" aria-hidden="true" />
          </div>
          <div className="avatar-zoom">
            <button type="button" className="icon-btn" aria-label={t("avatar.zoomOut")} onClick={() => crop && setZoom(crop.zoom - 0.2)}>
              <ZoomOut size={18} />
            </button>
            <label htmlFor={zoomId} className="sr-only">
              {t("avatar.zoom")}
            </label>
            <input
              id={zoomId}
              type="range"
              min={MIN_ZOOM}
              max={MAX_ZOOM}
              step={0.01}
              value={crop?.zoom ?? 1}
              onChange={(e) => setZoom(Number(e.target.value))}
              aria-valuetext={`${Math.round((crop?.zoom ?? 1) * 100)} %`}
            />
            <button type="button" className="icon-btn" aria-label={t("avatar.zoomIn")} onClick={() => crop && setZoom(crop.zoom + 0.2)}>
              <ZoomIn size={18} />
            </button>
          </div>
          <div className="avatar-preview-row">
            <canvas ref={preview} className="avatar-preview" width={96} height={96} aria-label={t("avatar.preview")} role="img" />
            <div>
              <p id={helpId} className="muted small">
                {t("avatar.help")}
              </p>
              <button type="button" className="btn text small" onClick={() => fileInput.current?.click()}>
                {t("avatar.chooseOther")}
              </button>
            </div>
          </div>
        </div>
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
