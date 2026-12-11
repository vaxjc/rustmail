// Configuración → Alias: direcciones aleatorias («Ocultar mi correo») que entregan en tu buzón.
import { useEffect, useState } from "react";
import { Copy, EyeOff, Pencil, Plus, Trash2 } from "lucide-react";
import { fullDate } from "../../lib/format";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton, Spinner } from "../../lib/ui";
import { refreshComposeData } from "../compose/store";
import { CreateAliasDialog } from "./ComposeSecurity";
import { loadAliasSettings, secApi, type AliasSettings, type HiddenAlias } from "./secApi";
import "./protected.css";

export function HiddenAliasesSettings() {
  const toast = useToast();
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
      .catch((e) => setError(e instanceof Error ? e.message : "No se pudieron cargar los alias"));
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
      toast(e instanceof Error ? e.message : "No se pudo guardar");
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
          <strong>Ocultar mi correo</strong>
          <p className="muted small">
            Crea direcciones aleatorias para registrarte en sitios o boletines sin dar tu dirección real. Lo que llegue a un alias entra en tu buzón con una
            insignia; si responden, contestas desde el alias. Si empieza a llegar spam, desactívalo.
          </p>
        </div>
      </div>
      {!settings.enabled && <p className="prot-note">La organización ha desactivado la creación de alias aleatorios. Los que ya tienes siguen funcionando.</p>}
      <div className="prot-al-actions">
        <button type="button" className="btn primary" disabled={!settings.enabled || atMax} onClick={() => setCreating(true)}>
          <Plus size={16} /> Crear alias
        </button>
        <span className="muted small">
          {list.length} de {settings.max_per_user} alias
        </span>
      </div>
      {list.length === 0 ? (
        <p className="muted prot-empty">Todavía no tienes alias.</p>
      ) : (
        <ul className="prot-al-list">
          {list.map((a) => (
            <li key={a.id} className={`prot-al-item${a.enabled ? "" : " off"}`}>
              <div className="prot-al-main">
                <div className="prot-al-addr">
                  <span className="prot-mono">{a.address}</span>
                  <IconButton
                    label="Copiar dirección"
                    onClick={() => {
                      void navigator.clipboard?.writeText(a.address).then(() => toast("Dirección copiada."));
                    }}
                  >
                    <Copy size={15} />
                  </IconButton>
                </div>
                <div className="muted small prot-al-note">{a.note || "Sin nota"}</div>
                <div className="prot-al-stats small">
                  <span>{a.received} recibidos</span>
                  <span>{a.blocked} bloqueados</span>
                  <span>{a.last_used_at ? `Último uso: ${fullDate(a.last_used_at)}` : "Sin usar"}</span>
                </div>
              </div>
              <div className="prot-al-ctrl">
                <label className="prot-switch">
                  <input type="checkbox" checked={a.enabled} onChange={(e) => void patch(a, { enabled: e.target.checked })} />
                  <span>{a.enabled ? "Activo" : "Desactivado"}</span>
                </label>
                <label className="prot-al-mode small">
                  <span>Si está desactivado</span>
                  <select value={a.on_disabled} onChange={(e) => void patch(a, { on_disabled: e.target.value as HiddenAlias["on_disabled"] })}>
                    <option value="reject">Rechazar (el remitente recibe un error)</option>
                    <option value="drop">Descartar sin avisar</option>
                  </select>
                </label>
                <span className="prot-al-btns">
                  <IconButton label="Editar nota" onClick={() => setEditing(a)}>
                    <Pencil size={16} />
                  </IconButton>
                  <IconButton label="Borrar alias" onClick={() => setDeleting(a)}>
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
            toast(`Alias ${address} creado.`);
          }}
        />
      )}
      {editing && <NoteDialog alias={editing} onClose={() => setEditing(null)} onSave={(note) => patch(editing, { note }).then(() => setEditing(null))} />}
      {deleting && (
        <Dialog
          title="¿Borrar el alias?"
          onClose={() => setDeleting(null)}
          width={420}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => setDeleting(null)}>
                Cancelar
              </button>
              <button
                type="button"
                className="btn primary prot-danger"
                onClick={async () => {
                  try {
                    await secApi.deleteAlias(deleting.id);
                    setList((l) => l?.filter((x) => x.id !== deleting.id) ?? null);
                    void refreshComposeData();
                    toast("Alias borrado.");
                  } catch (e) {
                    toast(e instanceof Error ? e.message : "No se pudo borrar");
                  }
                  setDeleting(null);
                }}
              >
                Borrar
              </button>
            </>
          }
        >
          <p>
            <span className="prot-mono">{deleting.address}</span> dejará de existir: lo que se envíe a esa dirección se rechazará. Los mensajes que ya recibiste
            se quedan en tu buzón. Si solo quieres pausarlo, desactívalo.
          </p>
        </Dialog>
      )}
    </div>
  );
}

function NoteDialog({ alias, onClose, onSave }: { alias: HiddenAlias; onClose: () => void; onSave: (note: string) => void }) {
  const [note, setNote] = useState(alias.note);
  return (
    <Dialog
      title="Nota del alias"
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" onClick={() => onSave(note.trim())}>
            Guardar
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
