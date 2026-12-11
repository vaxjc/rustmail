// Compartir: personas y grupos con su rol, y el enlace (desactivado / organización / cualquiera),
// con caducidad, contraseña y «solo ver» opcionales.
import { useCallback, useEffect, useRef, useState } from "react";
import { Building2, Check, Copy, Globe2, Lock, Users, X } from "lucide-react";
import { Avatar, Dialog, Spinner } from "../lib/ui";
import { useToast } from "../lib/toast";
import { driveApi, errText, type Audience, type Item, type Link, type Person, type Role, type Share } from "./driveApi";
import { FileIcon, ROLE_LABEL } from "./fileTypes";

type Data = Awaited<ReturnType<typeof driveApi.shares>>;

const AUDIENCE: Record<Audience, { label: string; hint: string; icon: JSX.Element }> = {
  off: { label: "Restringido", hint: "Solo las personas con acceso pueden abrirlo", icon: <Lock size={18} /> },
  org: { label: "Tu organización", hint: "Cualquiera de la organización con el enlace (con sesión iniciada)", icon: <Building2 size={18} /> },
  anyone: { label: "Cualquiera con el enlace", hint: "No hace falta iniciar sesión", icon: <Globe2 size={18} /> },
};

function toLocalInput(unix: number | null): string {
  if (!unix) return "";
  const d = new Date(unix * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function ShareDialog({ item, onClose, onChanged }: { item: Pick<Item, "id" | "name" | "kind" | "mime">; onClose: () => void; onChanged?: () => void }) {
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(() => {
    driveApi
      .shares(item.id)
      .then(setData)
      .catch((e) => setError(errText(e)));
  }, [item.id]);
  useEffect(load, [load]);

  const changed = () => {
    load();
    onChanged?.();
  };

  return (
    <Dialog
      title={`Compartir «${item.name}»`}
      onClose={onClose}
      width={560}
      footer={
        <>
          {data?.link_url && data.link && data.link.audience !== "off" && <CopyLink url={data.link_url} />}
          <button type="button" className="btn primary" onClick={onClose}>
            Hecho
          </button>
        </>
      }
    >
      {error && <p className="drv-error">{error}</p>}
      {!data && !error && (
        <div className="drv-center">
          <Spinner />
        </div>
      )}
      {data && (
        <div className="drv-share">
          {data.can_manage ? (
            <AddPeople itemId={item.id} onAdded={changed} />
          ) : (
            <p className="muted">Solo los editores pueden cambiar quién tiene acceso.</p>
          )}
          <h3 className="drv-share-h">Personas con acceso</h3>
          <ul className="drv-people">
            <li>
              <Avatar name={data.owner.name || data.owner.email} src={data.owner.avatar_url} email={data.owner.email} size={34} />
              <span className="drv-person">
                <span className="drv-person-name">{data.owner.name || data.owner.email}</span>
                <span className="muted small">{data.owner.email}</span>
              </span>
              <span className="drv-role-fixed">Propietario</span>
            </li>
            {data.shares.map((s) => (
              <ShareRow key={s.id} itemId={item.id} share={s} onChanged={changed} />
            ))}
          </ul>
          {data.can_manage && <LinkSettings itemId={item.id} link={data.link} onChanged={changed} />}
          {!data.can_manage && data.item && (
            <p className="drv-share-foot muted small">
              <FileIcon item={item} size={16} /> Tu acceso: {ROLE_LABEL[data.item.role ?? "viewer"]}
            </p>
          )}
        </div>
      )}
    </Dialog>
  );
}

function CopyLink({ url }: { url: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="btn outline drv-copy-link"
      onClick={() => {
        void navigator.clipboard?.writeText(url).then(() => {
          setDone(true);
          window.setTimeout(() => setDone(false), 2000);
        });
      }}
    >
      {done ? <Check size={16} /> : <Copy size={16} />} {done ? "Copiado" : "Copiar enlace"}
    </button>
  );
}

function RoleSelect({ value, onChange, allowRemove, label }: { value: Role; onChange: (r: Role | "remove") => void; allowRemove?: boolean; label: string }) {
  return (
    <select className="drv-role" aria-label={label} value={value} onChange={(e) => onChange(e.target.value as Role | "remove")}>
      <option value="viewer">Lector</option>
      <option value="commenter">Comentarista</option>
      <option value="editor">Editor</option>
      {allowRemove && <option value="remove">Quitar acceso</option>}
    </select>
  );
}

function ShareRow({ itemId, share, onChanged }: { itemId: string; share: Share; onChanged: () => void }) {
  const toast = useToast();
  return (
    <li>
      {share.kind === "group" ? (
        <span className="drv-group-avatar" aria-hidden="true">
          <Users size={18} />
        </span>
      ) : (
        <Avatar name={share.name || share.email} src={share.avatar_url} email={share.email} size={34} />
      )}
      <span className="drv-person">
        <span className="drv-person-name">{share.kind === "group" ? `Grupo ${share.email}` : share.name || share.email}</span>
        <span className="muted small">{share.email}</span>
      </span>
      <RoleSelect
        label={`Rol de ${share.email}`}
        value={share.role}
        allowRemove
        onChange={async (r) => {
          try {
            if (r === "remove") {
              await driveApi.removeShare(itemId, share.id);
              toast(`Se quitó el acceso a ${share.email}`);
            } else await driveApi.updateShare(itemId, share.id, r);
            onChanged();
          } catch (e) {
            toast(errText(e));
          }
        }}
      />
    </li>
  );
}

function AddPeople({ itemId, onAdded }: { itemId: string; onAdded: () => void }) {
  const toast = useToast();
  const [chips, setChips] = useState<string[]>([]);
  const [q, setQ] = useState("");
  const [role, setRole] = useState<Role>("viewer");
  const [suggest, setSuggest] = useState<Person[]>([]);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (q.trim().length < 1) {
      setSuggest([]);
      return;
    }
    const t = window.setTimeout(() => {
      driveApi
        .people(q)
        .then((r) => setSuggest(r.people.filter((p) => !chips.includes(p.email))))
        .catch(() => setSuggest([]));
    }, 150);
    return () => window.clearTimeout(t);
  }, [q, chips]);

  const add = (email: string) => {
    const v = email.trim().toLowerCase();
    if (v && !chips.includes(v)) setChips([...chips, v]);
    setQ("");
    setSuggest([]);
    input.current?.focus();
  };

  const submit = async () => {
    const all = q.trim() ? [...chips, q.trim().toLowerCase()] : chips;
    if (!all.length) return;
    setBusy(true);
    const failed: string[] = [];
    for (const email of all) {
      try {
        await driveApi.addShare(itemId, email, role);
      } catch (e) {
        failed.push(email);
        toast(`${email}: ${errText(e)}`);
      }
    }
    setBusy(false);
    setChips(failed);
    setQ("");
    if (failed.length < all.length) {
      toast(all.length - failed.length === 1 ? "Compartido" : `Compartido con ${all.length - failed.length} personas`);
      onAdded();
    }
  };

  return (
    <div className="drv-add">
      <div className="drv-add-row">
        <div className="drv-add-input chips" onClick={() => input.current?.focus()}>
          {chips.map((c) => (
            <span key={c} className="chip">
              {c}
              <button type="button" aria-label={`Quitar ${c}`} onClick={() => setChips(chips.filter((x) => x !== c))}>
                <X size={14} />
              </button>
            </span>
          ))}
          <input
            ref={input}
            value={q}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => {
              if ((e.key === "Enter" || e.key === "," || e.key === " ") && q.trim()) {
                e.preventDefault();
                if (suggest[0] && e.key === "Enter") add(suggest[0].email);
                else add(q);
              } else if (e.key === "Backspace" && !q && chips.length) setChips(chips.slice(0, -1));
            }}
            placeholder={chips.length ? "" : "Añadir personas o grupos"}
            aria-label="Añadir personas o grupos por correo"
          />
        </div>
        {(chips.length > 0 || q.trim()) && <RoleSelect label="Rol para las personas nuevas" value={role} onChange={(r) => r !== "remove" && setRole(r)} />}
      </div>
      {suggest.length > 0 && (
        <ul className="drv-suggest" role="listbox">
          {suggest.map((p) => (
            <li key={p.email}>
              <button type="button" role="option" aria-selected={false} onClick={() => add(p.email)}>
                {p.kind === "group" ? (
                  <span className="drv-group-avatar small" aria-hidden="true">
                    <Users size={14} />
                  </span>
                ) : (
                  <Avatar name={p.name || p.email} src={p.avatar_url} email={p.email} size={26} />
                )}
                <span className="drv-person">
                  <span className="drv-person-name">{p.kind === "group" ? "Grupo" : p.name}</span>
                  <span className="muted small">{p.email}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {(chips.length > 0 || q.trim()) && (
        <div className="drv-add-actions">
          <button type="button" className="btn primary small" disabled={busy} onClick={() => void submit()}>
            {busy ? "Compartiendo…" : "Compartir"}
          </button>
        </div>
      )}
    </div>
  );
}

function LinkSettings({ itemId, link, onChanged }: { itemId: string; link: Link | null; onChanged: () => void }) {
  const toast = useToast();
  const audience: Audience = link?.audience ?? "off";
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const set = async (input: Parameters<typeof driveApi.setLink>[1], msg?: string) => {
    setBusy(true);
    try {
      await driveApi.setLink(itemId, input);
      if (msg) toast(msg);
      onChanged();
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const a = AUDIENCE[audience];
  return (
    <section className="drv-link" aria-label="Acceso con enlace">
      <h3 className="drv-share-h">Acceso general</h3>
      <div className="drv-link-main">
        <span className={`drv-link-ic ${audience}`}>{a.icon}</span>
        <div className="drv-link-text">
          <select className="drv-audience" aria-label="Quién puede abrir el enlace" value={audience} disabled={busy} onChange={(e) => void set({ audience: e.target.value as Audience })}>
            <option value="off">{AUDIENCE.off.label}</option>
            <option value="org">{AUDIENCE.org.label}</option>
            <option value="anyone">{AUDIENCE.anyone.label}</option>
          </select>
          <span className="muted small">{a.hint}</span>
        </div>
        {audience !== "off" && link && (
          <select className="drv-role" aria-label="Rol con el enlace" value={link.role} disabled={busy} onChange={(e) => void set({ role: e.target.value as Role })}>
            <option value="viewer">Lector</option>
            <option value="commenter">Comentarista</option>
            {audience === "org" && <option value="editor">Editor</option>}
          </select>
        )}
      </div>
      {audience !== "off" && link && (
        <div className="drv-link-opts">
          <label className="drv-check">
            <input type="checkbox" checked={!link.allow_download} disabled={busy} onChange={(e) => void set({ allow_download: !e.target.checked })} />
            <span>
              Solo ver <span className="muted small">(sin descargar)</span>
            </span>
          </label>
          <label className="drv-opt">
            <span>Caduca el</span>
            <input
              type="date"
              value={toLocalInput(link.expires_at)}
              min={toLocalInput(Date.now() / 1000 + 86400)}
              disabled={busy}
              onChange={(e) => {
                const v = e.target.value;
                void set({ expires_at: v ? Math.floor(new Date(`${v}T23:59:59`).getTime() / 1000) : null }, v ? "Caducidad guardada" : "Sin caducidad");
              }}
            />
            {link.expires_at && (
              <button type="button" className="btn text small" onClick={() => void set({ expires_at: null }, "Sin caducidad")}>
                Quitar
              </button>
            )}
          </label>
          <form
            className="drv-opt"
            onSubmit={(e) => {
              e.preventDefault();
              if (pw.length >= 4) void set({ password: pw }, "Contraseña guardada").then(() => setPw(""));
            }}
          >
            <span>Contraseña</span>
            <input
              type="password"
              value={pw}
              autoComplete="new-password"
              placeholder={link.has_password ? "•••••• (cambiar)" : "Opcional, mín. 4 caracteres"}
              onChange={(e) => setPw(e.target.value)}
              aria-label="Contraseña del enlace"
            />
            {pw.length >= 4 && (
              <button type="submit" className="btn text small" disabled={busy}>
                Guardar
              </button>
            )}
            {link.has_password && !pw && (
              <button type="button" className="btn text small" onClick={() => void set({ password: "" }, "Contraseña quitada")}>
                Quitar
              </button>
            )}
          </form>
        </div>
      )}
    </section>
  );
}
