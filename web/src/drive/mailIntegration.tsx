// Drive dentro del correo: «Insertar desde Drive» en Redactar y «Guardar en Drive» en los adjuntos.
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { HardDrive, HardDriveUpload } from "lucide-react";
import type { Upload } from "../api";
import { useToast } from "../lib/toast";
import { IconButton } from "../lib/ui";
import { driveApi, errText, type Item } from "./driveApi";
import { DrivePicker } from "./Picker";

type InsertMode = "attach" | "org" | "anyone";

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** Botón de Redactar: elige archivos de Drive y los adjunta (copia) o inserta su enlace. */
export function InsertFromDriveButton({ onAttach, onInsertHtml }: { onAttach: (up: Upload) => void; onInsertHtml: (html: string) => void }) {
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const [mode, setMode] = useState<InsertMode>("attach");

  const pick = async (files: Item[]) => {
    if (mode === "attach") {
      for (const f of files) {
        try {
          onAttach((await driveApi.toMail(f.id)).upload);
        } catch (e) {
          toast(`${f.name}: ${errText(e)}`);
        }
      }
    } else {
      const links: string[] = [];
      for (const f of files) {
        try {
          const s = await driveApi.shares(f.id);
          let url = s.link && s.link.audience !== "off" && (mode === "org" || s.link.audience === "anyone") ? s.link_url : null;
          if (!url) url = (await driveApi.setLink(f.id, { audience: mode })).link_url;
          if (url) links.push(`<a href="${esc(url)}">${esc(f.name)}</a>`);
        } catch (e) {
          toast(`${f.name}: ${errText(e)}`);
        }
      }
      if (links.length) onInsertHtml(`<div>${links.join("<br>")}</div>`);
    }
    setOpen(false);
  };

  return (
    <>
      <IconButton label="Insertar desde Drive" onClick={() => setOpen(true)}>
        <HardDrive size={18} />
      </IconButton>
      {open && (
        <DrivePicker
          title="Insertar desde Drive"
          mode="files"
          confirmLabel={mode === "attach" ? "Adjuntar" : "Insertar enlace"}
          onClose={() => setOpen(false)}
          onPick={(_folder, files) => pick(files)}
          extraFooter={
            <select className="drv-insert-mode" aria-label="Cómo insertarlo" value={mode} onChange={(e) => setMode(e.target.value as InsertMode)}>
              <option value="attach">Adjuntar una copia</option>
              <option value="org">Enlace para la organización</option>
              <option value="anyone">Enlace para cualquiera</option>
            </select>
          }
        />
      )}
    </>
  );
}

/** Botón de un adjunto recibido: lo guarda en una carpeta de Drive. */
export function SaveToDriveButton({ messageId, index, filename }: { messageId: string; index: number; filename: string }) {
  const toast = useToast();
  const nav = useNavigate();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        className="drv-save-att"
        aria-label={`Guardar «${filename}» en Drive`}
        title="Guardar en Drive"
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setOpen(true);
        }}
      >
        <HardDriveUpload size={16} />
      </button>
      {open && (
        <DrivePicker
          title={`Guardar «${filename}» en Drive`}
          mode="folder"
          confirmLabel="Guardar aquí"
          onClose={() => setOpen(false)}
          onPick={async (folderId) => {
            try {
              const r = await driveApi.fromMail(messageId, index, folderId);
              setOpen(false);
              toast(`«${r.item.name}» guardado en Drive`, {
                label: "Abrir",
                run: () => nav(folderId ? `/drive/folder/${encodeURIComponent(folderId)}` : "/drive"),
              });
            } catch (e) {
              toast(errText(e));
            }
          }}
        />
      )}
    </>
  );
}
