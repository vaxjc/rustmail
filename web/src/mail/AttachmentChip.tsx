import { useState, type MouseEvent } from "react";
import { AlertTriangle, Paperclip } from "lucide-react";
import type { Attachment } from "../api";
import { formatBytes } from "../lib/format";
import { Dialog } from "../lib/ui";

/**
 * Adjunto de un mensaje. Si el contenido no coincide con el tipo declarado o puede ejecutar código
 * (ver src/sniff.rs), se marca en ámbar/rojo con el aviso del servidor y la descarga pide confirmación.
 */
export function AttachmentChip({ a, href }: { a: Attachment; href: string }) {
  const [confirming, setConfirming] = useState(false);
  const name = a.filename || `adjunto-${a.index + 1}`;
  const flagged = Boolean(a.danger || a.type_mismatch);
  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (a.danger) {
      e.preventDefault();
      setConfirming(true);
    }
  };
  const download = () => {
    setConfirming(false);
    const link = document.createElement("a");
    link.href = href;
    link.download = name;
    link.rel = "noreferrer";
    document.body.appendChild(link);
    link.click();
    link.remove();
  };
  return (
    <>
      <a
        className={`attachment${a.danger ? " att-danger" : flagged ? " att-warn" : ""}`}
        href={href}
        target="_blank"
        rel="noreferrer"
        download={name}
        onClick={onClick}
        title={a.warning ?? undefined}
      >
        {flagged ? <AlertTriangle size={16} aria-hidden="true" /> : <Paperclip size={16} aria-hidden="true" />}
        <span className="att-name">{name}</span>
        <span className="muted small">{formatBytes(a.size)}</span>
      </a>
      {a.warning && (
        <span className={`att-warning small${a.danger ? " danger" : ""}`} role="note">
          {a.warning}
        </span>
      )}
      {confirming && (
        <Dialog
          title="¿Descargar este archivo?"
          onClose={() => setConfirming(false)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setConfirming(false)}>
                Cancelar
              </button>
              <button type="button" className="btn primary adm-danger" onClick={download}>
                Descargar de todos modos
              </button>
            </>
          }
        >
          <p>
            <strong>{name}</strong>
          </p>
          <p>{a.warning ?? "Este archivo puede ser peligroso."}</p>
          <p className="muted small">
            Los archivos que se hacen pasar por otro tipo, los ejecutables y las páginas web adjuntas son la forma más habitual de
            colar programas maliciosos. Ábrelo solo si esperabas este archivo y confías en quien te lo envía.
          </p>
        </Dialog>
      )}
    </>
  );
}
