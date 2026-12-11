// Settings → Aliases: random addresses ("Hide my email") that deliver to your mailbox.
import { useEffect, useState } from "react";
import { Copy, EyeOff, Pencil, Plus, Trash2 } from "lucide-react";
import { fullDate } from "../../lib/format";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton, Spinner } from "../../lib/ui";
import { refreshComposeData } from "../compose/store";
import { CreateAliasDialog } from "./ComposeSecurity";
import { loadAliasSettings, secApi, type AliasSettings, type HiddenAlias } from "./secApi";
import { useT } from "./protected.i18n";
import "./protected.css";

export function HiddenAliasesSettings() {
  const toast = useToast();
  const t = useT();
  const [list, setList] = useState<HiddenAlias[] | null>(null);
  const [settings, setSettings] = useState<AliasSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<HiddenAlias | null>(null);
  const [deleting, setDeleting] = useState<HiddenAlias | null>(null);

  const load = () =>
    secApi
      .aliases()
      .then((r) => {
        setList(r.aliases);
        setSettings(r.settings);
      })
      .catch((e) => setError(e instanceof Error ? e.message : t("aliases.loadFailed")));
  useEffect(() => {
    void load();
  }, []);

  const changed = (a: HiddenAlias) => {
    setList((l) => l?.map((x) => (x.id === a.id ? a : x)) ?? null);
    void refreshComposeData();
  };
  const patch = async (a: HiddenAlias, p: Partial<Pick<HiddenAlias, "note" | "enabled" | "on_disabled">>) => {
    try {
      changed((await secApi.updateAlias(a.id, p)).alias);
    } catch (e) {
      toast(e instanceof Error ? e.message : t("aliases.saveFailed"));
    }
  };

  if (error) return <p className="form-error">{error}</p>;
  if (!list || !settings) return <Spinner />;
  const atMax = list.length >= settings.max_per_user;

  return (
    <div className="mset-section">
      <div className="prot-al-intro">
        <EyeOff size={20} aria-hidden="true" />
        <div>
          <strong>{t("aliases.title")}</strong>
          <p className="muted small">{t("aliases.intro")}</p>
        </div>
      </div>
      {!settings.enabled && <p className="prot-note">{t("aliases.orgOff")}</p>}
      <div className="prot-al-actions">
        <button type="button" className="btn primary" disabled={!settings.enabled || atMax} onClick={() => setCreating(true)}>
          <Plus size={16} /> {t("alias.create")}
        </button>
        <span className="muted small">
          {t("aliases.count", { count: list.length, max: settings.max_per_user })}
        </span>
      </div>
      {list.length === 0 ? (
        <p className="muted prot-empty">{t("aliases.empty")}</p>
      ) : (
        <ul className="prot-al-list">
          {list.map((a) => (
            <li key={a.id} className={`prot-al-item${a.enabled ? "" : " off"}`}>
              <div className="prot-al-main">
                <div className="prot-al-addr">
                  <span className="prot-mono">{a.address}</span>
                  <IconButton
                    label={t("aliases.copy")}
                    onClick={() => {
                      void navigator.clipboard?.writeText(a.address).then(() => toast(t("aliases.copied")));
                    }}
                  >
                    <Copy size={15} />
                  </IconButton>
                </div>
                <div className="muted small prot-al-note">{a.note || t("aliases.noNote")}</div>
                <div className="prot-al-stats small">
                  <span>{t("aliases.received", { count: a.received })}</span>
                  <span>{t("aliases.blocked", { count: a.blocked })}</span>
                  <span>{a.last_used_at ? t("aliases.lastUsed", { date: fullDate(a.last_used_at) }) : t("aliases.unused")}</span>
                </div>
              </div>
              <div className="prot-al-ctrl">
                <label className="prot-switch">
                  <input type="checkbox" checked={a.enabled} onChange={(e) => void patch(a, { enabled: e.target.checked })} />
                  <span>{a.enabled ? t("aliases.active") : t("aliases.inactive")}</span>
                </label>
                <label className="prot-al-mode small">
                  <span>{t("aliases.ifOff")}</span>
                  <select value={a.on_disabled} onChange={(e) => void patch(a, { on_disabled: e.target.value as HiddenAlias["on_disabled"] })}>
                    <option value="reject">{t("aliases.reject")}</option>
                    <option value="drop">{t("aliases.drop")}</option>
                  </select>
                </label>
                <span className="prot-al-btns">
                  <IconButton label={t("aliases.editNote")} onClick={() => setEditing(a)}>
                    <Pencil size={16} />
                  </IconButton>
                  <IconButton label={t("aliases.delete")} onClick={() => setDeleting(a)}>
                    <Trash2 size={16} />
                  </IconButton>
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
      {creating && (
        <CreateAliasDialog
          onClose={() => setCreating(false)}
          onCreated={async (address) => {
            setCreating(false);
            await load();
            void refreshComposeData();
            void loadAliasSettings(true);
            toast(t("aliases.created", { address }));
          }}
        />
      )}
      {editing && <NoteDialog alias={editing} onClose={() => setEditing(null)} onSave={(note) => patch(editing, { note }).then(() => setEditing(null))} />}
      {deleting && (
        <Dialog
          title={t("aliases.deleteTitle")}
          onClose={() => setDeleting(null)}
          width={420}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => setDeleting(null)}>
                {t("action.cancel")}
              </button>
              <button
                type="button"
                className="btn primary prot-danger"
                onClick={async () => {
                  try {
                    await secApi.deleteAlias(deleting.id);
                    setList((l) => l?.filter((x) => x.id !== deleting.id) ?? null);
                    void refreshComposeData();
                    toast(t("aliases.deleted"));
                  } catch (e) {
                    toast(e instanceof Error ? e.message : t("aliases.deleteFailed"));
                  }
                  setDeleting(null);
                }}
              >
                {t("action.delete")}
              </button>
            </>
          }
        >
          <p>
            {t.rich("aliases.deleteText", { address: deleting.address, mono: (c) => <span className="prot-mono">{c}</span> })}
          </p>
        </Dialog>
      )}
    </div>
  );
}

function NoteDialog({ alias, onClose, onSave }: { alias: HiddenAlias; onClose: () => void; onSave: (note: string) => void }) {
  const t = useT();
  const [note, setNote] = useState(alias.note);
  return (
    <Dialog
      title={t("aliases.noteTitle")}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" onClick={() => onSave(note.trim())}>
            {t("action.save")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{alias.address}</span>
        <input value={note} maxLength={200} onChange={(e) => setNote(e.target.value)} onKeyDown={(e) => e.key === "Enter" && onSave(note.trim())} />
      </label>
    </Dialog>
  );
}
