/**
 * Diálogo para elegir, recortar y subir una foto de perfil (la propia o, en administración, la de otro).
 *
 * Todo en el navegador con <canvas> (sin dependencias): elegir, arrastrar o pegar una imagen; recorte
 * cuadrado con zoom (control deslizante, rueda o pellizco) y arrastre (ratón o dedo); teclado (flechas
 * para mover, + y − para el zoom, 0 para volver al centro); vista previa redonda. «Guardar» exporta
 * 512×512 en WebP (JPEG si el navegador no sabe) y llama a `onUpload`. El servidor la vuelve a codificar.
 */
import { useCallback, useEffect, useId, useRef, useState, type DragEvent, type KeyboardEvent, type PointerEvent, type WheelEvent } from "react";
import { ImagePlus, Trash2, ZoomIn, ZoomOut } from "lucide-react";
import { Avatar, Dialog } from "../lib/ui";
import { MAX_ZOOM, MIN_ZOOM, OUTPUT, centered, pan, sourceRect, zoomTo, type Crop } from "./avatarCrop";
import "./avatar.css";

const ACCEPT = ["image/png", "image/jpeg", "image/webp"];
/** Lo que se acepta del disco (se reduce aquí a 512 px antes de subir). */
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

/** Exporta el recorte a 512×512: WebP si el navegador lo genera, si no JPEG. */
async function exportCrop(l: Loaded, c: Crop, view: number): Promise<Blob> {
  const canvas = document.createElement("canvas");
  draw(canvas, l, c, view, OUTPUT);
  for (const [type, q] of [["image/webp", 0.9], ["image/jpeg", 0.9], ["image/jpeg", 0.75]] as const) {
    const b = await toBlob(canvas, type, q);
    if (b && b.type === type && b.size <= 2 * 1024 * 1024) return b;
  }
  throw new Error("No se pudo preparar la imagen");
}

export function AvatarEditor({
  name,
  current,
  title = "Foto de perfil",
  onUpload,
  onRemove,
  onClose,
}: {
  /** Nombre (para las iniciales cuando no hay foto). */
  name: string;
  /** Foto actual, si hay. */
  current?: string | null;
  title?: string;
  onUpload: (img: Blob) => Promise<void>;
  onRemove?: () => Promise<void>;
  onClose: () => void;
}) {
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

  // Liberar la URL del objeto al cambiar de imagen o cerrar.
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
        setError("Usa una imagen PNG, JPEG o WebP.");
        return;
      }
      if (file.size > MAX_INPUT_BYTES) {
        setError("La imagen es demasiado grande (máximo 25 MB).");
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
        setError("No se pudo leer la imagen.");
        return;
      }
      const w = img.naturalWidth;
      const h = img.naturalHeight;
      if (!w || !h || w > MAX_INPUT_SIDE || h > MAX_INPUT_SIDE) {
        URL.revokeObjectURL(url);
        setError("La imagen tiene unas dimensiones no admitidas.");
        return;
      }
      setLoaded({ img, w, h, url });
      setCrop(centered(w, h, view));
      window.setTimeout(() => stage.current?.focus(), 0);
    },
    [view],
  );

  // Pegar una imagen (Ctrl/Cmd+V) mientras el diálogo está abierto.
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
      setError(err instanceof Error ? err.message : "No se pudo guardar la foto");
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
      setError(err instanceof Error ? err.message : "No se pudo quitar la foto");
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
      aria-label="Elegir una imagen"
      onChange={(e) => {
        void openFile(e.target.files?.[0]);
        e.target.value = "";
      }}
    />
  );

  return (
    <Dialog
      title={title}
      onClose={onClose}
      width={420}
      footer={
        <>
          {current && onRemove && (
            <button type="button" className="btn text danger avatar-remove" onClick={() => void remove()} disabled={!!busy}>
              <Trash2 size={16} /> {busy === "remove" ? "Quitando…" : "Quitar foto"}
            </button>
          )}
          <button type="button" className="btn outline" onClick={onClose} disabled={!!busy}>
            Cancelar
          </button>
          <button type="button" className="btn primary" onClick={() => void save()} disabled={!loaded || !!busy}>
            {busy === "save" ? "Guardando…" : "Guardar"}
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
            <ImagePlus size={16} /> Elegir imagen
          </button>
          <p className="muted small">o arrástrala aquí, o pégala con Ctrl+V. PNG, JPEG o WebP.</p>
        </div>
      ) : (
        <div className="avatar-editor" onDragOver={(e) => e.preventDefault()} onDrop={onDrop}>
          <div className="avatar-stage" style={{ width: view, height: view }}>
            <canvas
              ref={stage}
              tabIndex={0}
              role="img"
              aria-label="Recorte de la foto. Arrastra para mover; flechas para mover, + y − para acercar o alejar, 0 para centrar."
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
            <button type="button" className="icon-btn" aria-label="Alejar" onClick={() => crop && setZoom(crop.zoom - 0.2)}>
              <ZoomOut size={18} />
            </button>
            <label htmlFor={zoomId} className="sr-only">
              Zoom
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
            <button type="button" className="icon-btn" aria-label="Acercar" onClick={() => crop && setZoom(crop.zoom + 0.2)}>
              <ZoomIn size={18} />
            </button>
          </div>
          <div className="avatar-preview-row">
            <canvas ref={preview} className="avatar-preview" width={96} height={96} aria-label="Vista previa" role="img" />
            <div>
              <p id={helpId} className="muted small">
                Arrastra la imagen para encuadrarla y usa el zoom. Así se verá en RustMail.
              </p>
              <button type="button" className="btn text small" onClick={() => fileInput.current?.click()}>
                Elegir otra imagen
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
