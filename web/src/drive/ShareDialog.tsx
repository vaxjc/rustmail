// Sharing: people and groups with their role, and the link (off / organization / anyone),
// with optional expiry, password and "view only".
import { useCallback, useEffect, useRef, useState, type JSX } from "react";
import { Building2, Check, Copy, Globe2, Lock, Users, X } from "lucide-react";
import { Avatar, Dialog, Spinner } from "../lib/ui";
import { useToast } from "../lib/toast";
import { driveApi, errText, type Audience, type Item, type Link, type Person, type Role, type Share } from "./driveApi";
import { FileIcon, roleLabel } from "./fileTypes";
import { useT } from "./i18n";

type Data = Awaited<ReturnType<typeof driveApi.shares>>;

const AUDIENCE: Record<Audience, { label: "share.off" | "share.org" | "share.anyone"; hint: "share.off.hint" | "share.org.hint" | "share.anyone.hint"; icon: JSX.Element }> = {
  off: { label: "share.off", hint: "share.off.hint", icon: <Lock size={18} /> },
  org: { label: "share.org", hint: "share.org.hint", icon: <Building2 size={18} /> },
  anyone: { label: "share.anyone", hint: "share.anyone.hint", icon: <Globe2 size={18} /> },
};

function toLocalInput(unix: number | null): string {
  if (!unix) return "";
  const d = new Date(unix * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function ShareDialog({ item, onClose, onChanged }: { item: Pick<Item, "id" | "name" | "kind" | "mime">; onClose: () => void; onChanged?: () => void }) {
  const t = useT();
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
      title={t("share.title", { name: item.name })}
      onClose={onClose}
      width={560}
      footer={
        <>
          {data?.link_url && data.link && data.link.audience !== "off" && <CopyLink url={data.link_url} />}
          <button type="button" className="btn primary" onClick={onClose}>
            {t("action.done")}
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
            <p className="muted">{t("share.onlyEditors")}</p>
          )}
          <h3 className="drv-share-h">{t("share.peopleWithAccess")}</h3>
          <ul className="drv-people">
            <li>
              <Avatar name={data.owner.name || data.owner.email} src={data.owner.avatar_url} email={data.owner.email} size={34} />
              <span className="drv-person">
                <span className="drv-person-name">{data.owner.name || data.owner.email}</span>
                <span className="muted small">{data.owner.email}</span>
              </span>
              <span className="drv-role-fixed">{t("role.owner")}</span>
            </li>
            {data.shares.map((s) => (
              <ShareRow key={s.id} itemId={item.id} share={s} onChanged={changed} />
            ))}
          </ul>
          {data.can_manage && <LinkSettings itemId={item.id} link={data.link} onChanged={changed} />}
          {!data.can_manage && data.item && (
            <p className="drv-share-foot muted small">
              <FileIcon item={item} size={16} /> {t("share.yourAccess", { role: roleLabel(data.item.role) })}
            </p>
          )}
        </div>
      )}
    </Dialog>
  );
}

function CopyLink({ url }: { url: string }) {
  const t = useT();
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
      {done ? <Check size={16} /> : <Copy size={16} />} {done ? t("state.copied") : t("share.copyLink")}
    </button>
  );
}

function RoleSelect({ value, onChange, allowRemove, label }: { value: Role; onChange: (r: Role | "remove") => void; allowRemove?: boolean; label: string }) {
  const t = useT();
  return (
    <select className="drv-role" aria-label={label} value={value} onChange={(e) => onChange(e.target.value as Role | "remove")}>
      <option value="viewer">{t("role.viewer")}</option>
      <option value="commenter">{t("role.commenter")}</option>
      <option value="editor">{t("role.editor")}</option>
      {allowRemove && <option value="remove">{t("share.removeAccess")}</option>}
    </select>
  );
}

function ShareRow({ itemId, share, onChanged }: { itemId: string; share: Share; onChanged: () => void }) {
  const t = useT();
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
        <span className="drv-person-name">{share.kind === "group" ? t("share.group", { email: share.email }) : share.name || share.email}</span>
        <span className="muted small">{share.email}</span>
      </span>
      <RoleSelect
        label={t("share.roleOf", { email: share.email })}
        value={share.role}
        allowRemove
        onChange={async (r) => {
          try {
            if (r === "remove") {
              await driveApi.removeShare(itemId, share.id);
              toast(t("share.accessRemoved", { email: share.email }));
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
  const t = useT();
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
    const timer = window.setTimeout(() => {
      driveApi
        .people(q)
        .then((r) => setSuggest(r.people.filter((p) => !chips.includes(p.email))))
        .catch(() => setSuggest([]));
    }, 150);
    return () => window.clearTimeout(timer);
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
      toast(all.length - failed.length === 1 ? t("share.sharedOne") : t("share.sharedMany", { count: all.length - failed.length }));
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
              <button type="button" aria-label={t("share.remove", { name: c })} onClick={() => setChips(chips.filter((x) => x !== c))}>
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
            placeholder={chips.length ? "" : t("share.addPlaceholder")}
            aria-label={t("share.addLabel")}
          />
        </div>
        {(chips.length > 0 || q.trim()) && <RoleSelect label={t("share.newRole")} value={role} onChange={(r) => r !== "remove" && setRole(r)} />}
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
                  <span className="drv-person-name">{p.kind === "group" ? t("share.groupLabel") : p.name}</span>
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
            {busy ? t("share.sharing") : t("share.share")}
          </button>
        </div>
      )}
    </div>
  );
}

function LinkSettings({ itemId, link, onChanged }: { itemId: string; link: Link | null; onChanged: () => void }) {
  const t = useT();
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
    <section className="drv-link" aria-label={t("share.linkAccess")}>
      <h3 className="drv-share-h">{t("share.general")}</h3>
      <div className="drv-link-main">
        <span className={`drv-link-ic ${audience}`}>{a.icon}</span>
        <div className="drv-link-text">
          <select className="drv-audience" aria-label={t("share.whoCanOpen")} value={audience} disabled={busy} onChange={(e) => void set({ audience: e.target.value as Audience })}>
            <option value="off">{t(AUDIENCE.off.label)}</option>
            <option value="org">{t(AUDIENCE.org.label)}</option>
            <option value="anyone">{t(AUDIENCE.anyone.label)}</option>
          </select>
          <span className="muted small">{t(a.hint)}</span>
        </div>
        {audience !== "off" && link && (
          <select className="drv-role" aria-label={t("share.linkRole")} value={link.role} disabled={busy} onChange={(e) => void set({ role: e.target.value as Role })}>
            <option value="viewer">{t("role.viewer")}</option>
            <option value="commenter">{t("role.commenter")}</option>
            {audience === "org" && <option value="editor">{t("role.editor")}</option>}
          </select>
        )}
      </div>
      {audience !== "off" && link && (
        <div className="drv-link-opts">
          <label className="drv-check">
            <input type="checkbox" checked={!link.allow_download} disabled={busy} onChange={(e) => void set({ allow_download: !e.target.checked })} />
            <span>
              {t("share.viewOnly")} <span className="muted small">{t("share.noDownload")}</span>
            </span>
          </label>
          <label className="drv-opt">
            <span>{t("share.expires")}</span>
            <input
              type="date"
              value={toLocalInput(link.expires_at)}
              min={toLocalInput(Date.now() / 1000 + 86400)}
              disabled={busy}
              onChange={(e) => {
                const v = e.target.value;
                void set({ expires_at: v ? Math.floor(new Date(`${v}T23:59:59`).getTime() / 1000) : null }, v ? t("share.expirySaved") : t("share.noExpiry"));
              }}
            />
            {link.expires_at && (
              <button type="button" className="btn text small" onClick={() => void set({ expires_at: null }, t("share.noExpiry"))}>
                {t("action.remove")}
              </button>
            )}
          </label>
          <form
            className="drv-opt"
            onSubmit={(e) => {
              e.preventDefault();
              if (pw.length >= 4) void set({ password: pw }, t("share.passwordSaved")).then(() => setPw(""));
            }}
          >
            <span>{t("share.password")}</span>
            <input
              type="password"
              value={pw}
              autoComplete="new-password"
              placeholder={link.has_password ? t("share.passwordChange") : t("share.passwordOptional")}
              onChange={(e) => setPw(e.target.value)}
              aria-label={t("share.passwordLabel")}
            />
            {pw.length >= 4 && (
              <button type="submit" className="btn text small" disabled={busy}>
                {t("action.save")}
              </button>
            )}
            {link.has_password && !pw && (
              <button type="button" className="btn text small" onClick={() => void set({ password: "" }, t("share.passwordRemoved"))}>
                {t("action.remove")}
              </button>
            )}
          </form>
        </div>
      )}
    </section>
  );
}
