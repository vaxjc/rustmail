// Drive inside mail: "Insert from Drive" in Compose and "Save to Drive" on attachments.
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { HardDrive, HardDriveUpload } from "lucide-react";
import type { Upload } from "../api";
import { useToast } from "../lib/toast";
import { IconButton } from "../lib/ui";
import { driveApi, errText, type Item } from "./driveApi";
import { DrivePicker } from "./Picker";
import { useT } from "./i18n";

type InsertMode = "attach" | "org" | "anyone";

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** Compose button: picks Drive files and attaches them (copy) or inserts their link. */
export function InsertFromDriveButton({ onAttach, onInsertHtml }: { onAttach: (up: Upload) => void; onInsertHtml: (html: string) => void }) {
  const t = useT();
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
      <IconButton label={t("mail.insert")} onClick={() => setOpen(true)}>
        <HardDrive size={18} />
      </IconButton>
      {open && (
        <DrivePicker
          title={t("mail.insert")}
          mode="files"
          confirmLabel={mode === "attach" ? t("mail.attach") : t("mail.insertLink")}
          onClose={() => setOpen(false)}
          onPick={(_folder, files) => pick(files)}
          extraFooter={
            <select className="drv-insert-mode" aria-label={t("mail.how")} value={mode} onChange={(e) => setMode(e.target.value as InsertMode)}>
              <option value="attach">{t("mail.attachCopy")}</option>
              <option value="org">{t("mail.orgLink")}</option>
              <option value="anyone">{t("mail.anyoneLink")}</option>
            </select>
          }
        />
      )}
    </>
  );
}

/** Button on a received attachment: saves it to a Drive folder. */
export function SaveToDriveButton({ messageId, index, filename }: { messageId: string; index: number; filename: string }) {
  const t = useT();
  const toast = useToast();
  const nav = useNavigate();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        className="drv-save-att"
        aria-label={t("mail.saveNamed", { name: filename })}
        title={t("mail.save")}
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
          title={t("mail.saveNamed", { name: filename })}
          mode="folder"
          confirmLabel={t("mail.saveHere")}
          onClose={() => setOpen(false)}
          onPick={async (folderId) => {
            try {
              const r = await driveApi.fromMail(messageId, index, folderId);
              setOpen(false);
              toast(t("mail.saved", { name: r.item.name }), {
                label: t("mail.open"),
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
