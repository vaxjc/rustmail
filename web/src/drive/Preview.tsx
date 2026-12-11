// Vista previa a pantalla completa: imágenes, PDF, vídeo, audio y texto; el resto, icono y descarga.
// El contenido se sirve con CSP «sandbox» y nosniff (los PDF, con una CSP propia para el visor).
import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight, Download, Info, Share2, X } from "lucide-react";
import { IconButton, Spinner } from "../lib/ui";
import { FileIcon, humanSize, previewMode, typeLabel } from "./fileTypes";

export type PreviewItem = { id: string; kind: string; name: string; mime: string; size: number };

export function Preview({
  item,
  url,
  downloadUrl,
  onClose,
  onPrev,
  onNext,
  onShare,
  onInfo,
}: {
  item: PreviewItem;
  url: string;
  /** null = enlace de solo lectura (sin descarga). */
  downloadUrl: string | null;
  onClose: () => void;
  onPrev?: () => void;
  onNext?: () => void;
  onShare?: () => void;
  onInfo?: () => void;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowLeft" && onPrev) onPrev();
      else if (e.key === "ArrowRight" && onNext) onNext();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, onPrev, onNext]);

  const mode = previewMode(item);
  return (
    <div className="drv-preview" role="dialog" aria-modal="true" aria-label={`Vista previa de ${item.name}`}>
      <header className="drv-preview-bar">
        <IconButton label="Cerrar" onClick={onClose} className="dark">
          <X size={20} />
        </IconButton>
        <FileIcon item={item} size={20} />
        <span className="drv-preview-name" title={item.name}>
          {item.name}
        </span>
        <span className="drv-preview-actions">
          {onShare && (
            <IconButton label="Compartir" onClick={onShare} className="dark">
              <Share2 size={18} />
            </IconButton>
          )}
          {onInfo && (
            <IconButton label="Detalles" onClick={onInfo} className="dark">
              <Info size={18} />
            </IconButton>
          )}
          {downloadUrl && (
            <a className="icon-btn dark" href={downloadUrl} aria-label="Descargar" title="Descargar" download>
              <Download size={18} />
            </a>
          )}
        </span>
      </header>
      <div className="drv-preview-stage" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
        {onPrev && (
          <button type="button" className="drv-preview-nav prev" aria-label="Anterior" onClick={onPrev}>
            <ChevronLeft size={28} />
          </button>
        )}
        <PreviewBody key={item.id} item={item} url={url} mode={mode} downloadUrl={downloadUrl} />
        {onNext && (
          <button type="button" className="drv-preview-nav next" aria-label="Siguiente" onClick={onNext}>
            <ChevronRight size={28} />
          </button>
        )}
      </div>
    </div>
  );
}

function PreviewBody({ item, url, mode, downloadUrl }: { item: PreviewItem; url: string; mode: ReturnType<typeof previewMode>; downloadUrl: string | null }) {
  switch (mode) {
    case "image":
      return <img className="drv-preview-img" src={url} alt={item.name} />;
    case "pdf":
      // Sin atributo sandbox: el visor de PDF del navegador no funciona en iframes aislados. El servidor
      // lo sirve como application/pdf con nosniff y una CSP propia, así que no puede ejecutar nada.
      return <iframe className="drv-preview-frame" src={url} title={item.name} />;
    case "video":
      return <video className="drv-preview-media" src={url} controls autoPlay preload="metadata" />;
    case "audio":
      return (
        <div className="drv-preview-audio">
          <FileIcon item={item} size={64} />
          <audio src={url} controls autoPlay preload="metadata" />
        </div>
      );
    case "text":
      return <TextPreview url={url} size={item.size} />;
    default:
      return (
        <div className="drv-preview-none">
          <FileIcon item={item} size={72} />
          <p className="drv-preview-none-title">No hay vista previa disponible</p>
          <p>
            {typeLabel(item)} · {humanSize(item.size)}
          </p>
          {downloadUrl && (
            <a className="btn primary" href={downloadUrl} download>
              <Download size={16} /> Descargar
            </a>
          )}
        </div>
      );
  }
}

const TEXT_MAX = 512 * 1024;

function TextPreview({ url, size }: { url: string; size: number }) {
  const [text, setText] = useState<string | null>(null);
  const [err, setErr] = useState(false);
  useEffect(() => {
    const ctl = new AbortController();
    // Solo el principio si es muy grande: el servidor admite rangos.
    const headers: HeadersInit = size > TEXT_MAX ? { Range: `bytes=0-${TEXT_MAX - 1}` } : {};
    fetch(url, { credentials: "same-origin", headers, signal: ctl.signal })
      .then((r) => (r.ok ? r.text() : Promise.reject(new Error(String(r.status)))))
      .then(setText)
      .catch((e: unknown) => {
        if (!(e instanceof DOMException && e.name === "AbortError")) setErr(true);
      });
    return () => ctl.abort();
  }, [url, size]);
  if (err) return <div className="drv-preview-none">No se pudo cargar el archivo.</div>;
  if (text === null) return <Spinner />;
  return (
    <pre className="drv-preview-text">
      {text}
      {size > TEXT_MAX && "\n\n… (vista previa de los primeros 512 KB)"}
    </pre>
  );
}
