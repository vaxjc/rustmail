import { useMemo, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { AtSign, Pencil, Plus, Search, Trash2 } from "lucide-react";
import { api, type AdminUser, type Alias } from "../api";
import { listDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { AddressInput, ConfirmDialog, EmptyState, ErrorBox, LOCAL_PART_RE, Loading, PageHead, errMsg, useApi, usePageTitle } from "./common";
import { AdminHiddenAliases } from "../mail/protected/AdminHiddenAliases";
import { useT } from "./i18n";

export function AliasesPage() {
  const t = useT();
  usePageTitle(t("nav.aliases"));
  const toast = useToast();
  const aliases = useApi(() => api.adminAliases().then((r) => r.aliases));
  const users = useApi(() => api.adminUsers().then((r) => r.users));
  const domains = useApi(() => api.adminDomains().then((r) => r.domains));
  const [editing, setEditing] = useState<Alias | "new" | null>(null);
  const [deleting, setDeleting] = useState<Alias | null>(null);

  const list = useMemo(() => [...(aliases.data ?? [])].sort((a, b) => a.address.localeCompare(b.address)), [aliases.data]);
  const nameOf = useMemo(() => new Map((users.data ?? []).map((u) => [u.email.toLowerCase(), u.name])), [users.data]);

  return (
    <>
      <PageHead
        title={t("nav.aliases")}
        subtitle={t("aliases.subtitle")}
        actions={
          <button type="button" className="btn primary" onClick={() => setEditing("new")}>
            <Plus size={18} /> {t("aliases.new")}
          </button>
        }
      />
      {aliases.error && <ErrorBox error={aliases.error} onRetry={() => void aliases.reload()} />}
      {!aliases.data && aliases.loading && <Loading />}
      {aliases.data && list.length === 0 && (
        <EmptyState icon={<AtSign size={28} />} title={t("aliases.empty")}>
          {t("aliases.emptyHint")}
        </EmptyState>
      )}
      {list.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table adm-actions-top">
            <thead>
              <tr>
                <th>{t("aliases.col.address")}</th>
                <th>{t("aliases.col.deliversTo")}</th>
                <th>{t("users.col.created")}</th>
                <th className="adm-th-actions">
                  <span className="adm-sr-only">{t("word.actions")}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {list.map((a) => (
                <tr key={a.id}>
                  <td className="adm-td-main">
                    <span className="adm-strong adm-break">{a.address}</span>
                  </td>
                  <td data-label={t("aliases.col.deliversTo")} className="adm-td-block">
                    <span className="adm-chip-list">
                      {a.targets.length === 0 && <span className="muted">{t("aliases.nobody")}</span>}
                      {a.targets.map((x) => (
                        <span key={x} className="chip adm-target" title={nameOf.get(x.toLowerCase()) || x}>
                          {x}
                        </span>
                      ))}
                    </span>
                  </td>
                  <td data-label={t("users.col.created")}>{listDate(a.created_at)}</td>
                  <td className="adm-td-actions">
                    <IconButton label={t("aliases.editNamed", { address: a.address })} onClick={() => setEditing(a)}>
                      <Pencil size={18} />
                    </IconButton>
                    <IconButton label={t("domains.deleteNamed", { name: a.address })} onClick={() => setDeleting(a)} className="danger">
                      <Trash2 size={18} />
                    </IconButton>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {editing && (
        <AliasDialog
          alias={editing === "new" ? null : editing}
          users={users.data ?? []}
          usersError={users.error}
          domains={(domains.data ?? []).map((d) => d.name)}
          loadingLists={(!users.data && users.loading) || (!domains.data && domains.loading)}
          onClose={() => setEditing(null)}
          onSaved={(a, created) => {
            aliases.setData((l) => (created ? [...(l ?? []), a] : (l ?? []).map((x) => (x.id === a.id ? a : x))));
            toast(created ? t("aliases.created", { address: a.address }) : t("aliases.updated", { address: a.address }));
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={t("aliases.deleteTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await api.adminDeleteAlias(deleting.id);
            aliases.setData((l) => (l ?? []).filter((x) => x.id !== deleting.id));
            toast(t("aliases.deleted", { address: deleting.address }));
          }}
        >
          <p>{t.rich("aliases.deleteBody", { address: deleting.address, b: (c) => <strong>{c}</strong> })}</p>
        </ConfirmDialog>
      )}
      <AdminHiddenAliases />
    </>
  );
}

function AliasDialog({
  alias,
  users,
  usersError,
  domains,
  loadingLists,
  onClose,
  onSaved,
}: {
  alias: Alias | null;
  users: AdminUser[];
  usersError: string | null;
  domains: string[];
  loadingLists: boolean;
  onClose: () => void;
  onSaved: (a: Alias, created: boolean) => void;
}) {
  const t = useT();
  const [local, setLocal] = useState("");
  const [domain, setDomain] = useState("");
  const [targets, setTargets] = useState<string[]>(alias?.targets ?? []);
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dom = domain || domains[0] || "";

  // Saved destinations that no longer match any user: shown anyway so they can be removed.
  const options = useMemo(() => {
    const known = new Set(users.map((u) => u.email.toLowerCase()));
    const extra = targets.filter((x) => !known.has(x.toLowerCase())).map((x) => ({ email: x, name: "" }));
    return [...users.map((u) => ({ email: u.email, name: u.name })), ...extra].sort((a, b) => a.email.localeCompare(b.email));
  }, [users, targets]);
  const f = filter.trim().toLowerCase();
  const shown = f ? options.filter((o) => o.email.toLowerCase().includes(f) || o.name.toLowerCase().includes(f)) : options;

  const toggle = (email: string) => setTargets((ts) => (ts.includes(email) ? ts.filter((x) => x !== email) : [...ts, email]));

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!alias && !LOCAL_PART_RE.test(local)) return setError(t("aliases.errLocal"));
    if (targets.length === 0) return setError(t("aliases.errTargets"));
    setBusy(true);
    setError(null);
    try {
      const r = alias ? await api.adminUpdateAlias(alias.id, targets) : await api.adminCreateAlias(`${local}@${dom}`, targets);
      onSaved(r.alias, !alias);
      onClose();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };

  const noDomains = !alias && !loadingLists && domains.length === 0;

  return (
    <Dialog
      title={alias ? t("aliases.edit") : t("aliases.new")}
      onClose={onClose}
      width={540}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="adm-alias" className="btn primary" disabled={busy || noDomains || loadingLists}>
            {busy ? t("action.saving") : alias ? t("action.save") : t("aliases.create")}
          </button>
        </>
      }
    >
      {noDomains ? (
        <p>{t.rich("users.needDomain", { a: (c) => <Link to="/admin/domains">{c}</Link> })}</p>
      ) : (
        <form id="adm-alias" onSubmit={submit} noValidate>
          {alias ? (
            <div className="field">
              <span>{t("aliases.col.address")}</span>
              <strong className="adm-break">{alias.address}</strong>
            </div>
          ) : (
            <AddressInput label={t("aliases.col.address")} local={local} domain={dom} domains={domains} onLocal={setLocal} onDomain={setDomain} autoFocus />
          )}
          <fieldset className="adm-fieldset">
            <legend>{t.rich("aliases.selected", { count: targets.length, muted: (c) => <span className="muted">{c}</span> })}</legend>
            {targets.length > 0 && (
              <div className="adm-chip-list adm-selected">
                {targets.map((x) => (
                  <span key={x} className="chip">
                    {x}
                    <button type="button" aria-label={t("aliases.removeTarget", { email: x })} onClick={() => toggle(x)}>
                      ×
                    </button>
                  </span>
                ))}
              </div>
            )}
            {usersError && <ErrorBox error={usersError} />}
            {loadingLists ? (
              <Loading />
            ) : (
              <>
                {options.length > 6 && (
                  <label className="adm-search adm-search-sm">
                    <Search size={16} aria-hidden="true" />
                    <input type="search" placeholder={t("aliases.filter")} value={filter} onChange={(e) => setFilter(e.target.value)} aria-label={t("aliases.filter")} />
                  </label>
                )}
                <ul className="adm-checklist">
                  {shown.map((o) => (
                    <li key={o.email}>
                      <label className="adm-check">
                        <input type="checkbox" checked={targets.includes(o.email)} onChange={() => toggle(o.email)} />
                        <span className="adm-check-text">
                          <span>{o.name || o.email}</span>
                          {o.name && <span className="muted small adm-break">{o.email}</span>}
                        </span>
                      </label>
                    </li>
                  ))}
                  {shown.length === 0 && <li className="muted small">{t("aliases.noMatch")}</li>}
                </ul>
              </>
            )}
          </fieldset>
          {error && (
            <p className="form-error" role="alert">
              {error}
            </p>
          )}
        </form>
      )}
    </Dialog>
  );
}
