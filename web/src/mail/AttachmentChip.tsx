import { useState, type MouseEvent } from "react";
import { AlertTriangle, Paperclip } from "lucide-react";
import type { Attachment } from "../api";
import { formatBytes } from "../lib/format";
import { Dialog } from "../lib/ui";
import { useT } from "./i18n";

/**
 * A message attachment. If the content doesn't match the declared type or can run code
 * (see src/sniff.rs), it's marked amber/red with the server's warning and the download asks for confirmation.
 */
export function AttachmentChip({ a, href }: { a: Attachment; href: string }) {
  const t = useT();
  const [confirming, setConfirming] = useState(false);
  const name = a.filename || t("att.fallbackName", { n: a.index + 1 });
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
          title={t("att.confirmTitle")}
          onClose={() => setConfirming(false)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setConfirming(false)}>
                {t("action.cancel")}
              </button>
              <button type="button" className="btn primary adm-danger" onClick={download}>
                {t("att.downloadAnyway")}
              </button>
            </>
          }
        >
          <p>
            <strong>{name}</strong>
          </p>
          <p>{a.warning ?? t("att.dangerous")}</p>
          <p className="muted small">{t("att.dangerHelp")}</p>
        </Dialog>
      )}
    </>
  );
}
