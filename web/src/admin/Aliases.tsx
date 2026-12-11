import { useMemo, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { AtSign, Pencil, Plus, Search, Trash2 } from "lucide-react";
import { api, type AdminUser, type Alias } from "../api";
import { listDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { AddressInput, ConfirmDialog, EmptyState, ErrorBox, LOCAL_PART_RE, Loading, PageHead, errMsg, useApi, usePageTitle } from "./common";
import { AdminHiddenAliases } from "../mail/protected/AdminHiddenAliases";

export function AliasesPage() {
  usePageTitle("Alias y listas");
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
        title="Alias y listas"
        subtitle="Direcciones que reparten el correo a uno o varios usuarios, p. ej. ventas@ → todo el equipo."
        actions={
          <button type="button" className="btn primary" onClick={() => setEditing("new")}>
            <Plus size={18} /> Nuevo alias
          </button>
        }
      />
      {aliases.error && <ErrorBox error={aliases.error} onRetry={() => void aliases.reload()} />}
      {!aliases.data && aliases.loading && <Loading />}
      {aliases.data && list.length === 0 && (
        <EmptyState icon={<AtSign size={28} />} title="Aún no hay alias">
          Crea direcciones compartidas como info@ o ventas@ sin necesidad de cuentas nuevas.
        </EmptyState>
      )}
      {list.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table adm-actions-top">
            <thead>
              <tr>
                <th>Dirección</th>
                <th>Entrega a</th>
                <th>Creado</th>
                <th className="adm-th-actions">
                  <span className="adm-sr-only">Acciones</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {list.map((a) => (
                <tr key={a.id}>
                  <td className="adm-td-main">
                    <span className="adm-strong adm-break">{a.address}</span>
                  </td>
                  <td data-label="Entrega a" className="adm-td-block">
                    <span className="adm-chip-list">
                      {a.targets.length === 0 && <span className="muted">Nadie</span>}
                      {a.targets.map((t) => (
                        <span key={t} className="chip adm-target" title={nameOf.get(t.toLowerCase()) || t}>
                          {t}
                        </span>
                      ))}
                    </span>
                  </td>
                  <td data-label="Creado">{listDate(a.created_at)}</td>
                  <td className="adm-td-actions">
                    <IconButton label={`Editar ${a.address}`} onClick={() => setEditing(a)}>
                      <Pencil size={18} />
                    </IconButton>
                    <IconButton label={`Eliminar ${a.address}`} onClick={() => setDeleting(a)} className="danger">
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
            toast(created ? `Alias ${a.address} creado.` : `Alias ${a.address} actualizado.`);
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title="Eliminar alias"
          confirmLabel="Eliminar"
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await api.adminDeleteAlias(deleting.id);
            aliases.setData((l) => (l ?? []).filter((x) => x.id !== deleting.id));
            toast(`Alias ${deleting.address} eliminado.`);
          }}
        >
          <p>
            ¿Eliminar <strong>{deleting.address}</strong>? El correo que llegue a esta dirección dejará de entregarse. Los mensajes ya
            recibidos se quedan en los buzones.
          </p>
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
  const [local, setLocal] = useState("");
  const [domain, setDomain] = useState("");
  const [targets, setTargets] = useState<string[]>(alias?.targets ?? []);
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dom = domain || domains[0] || "";

  // Destinos guardados que ya no corresponden a ningún usuario: se muestran igualmente para poder quitarlos.
  const options = useMemo(() => {
    const known = new Set(users.map((u) => u.email.toLowerCase()));
    const extra = targets.filter((t) => !known.has(t.toLowerCase())).map((t) => ({ email: t, name: "" }));
    return [...users.map((u) => ({ email: u.email, name: u.name })), ...extra].sort((a, b) => a.email.localeCompare(b.email));
  }, [users, targets]);
  const f = filter.trim().toLowerCase();
  const shown = f ? options.filter((o) => o.email.toLowerCase().includes(f) || o.name.toLowerCase().includes(f)) : options;

  const toggle = (email: string) => setTargets((t) => (t.includes(email) ? t.filter((x) => x !== email) : [...t, email]));

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!alias && !LOCAL_PART_RE.test(local)) return setError("Escribe la parte de la dirección antes de la @.");
    if (targets.length === 0) return setError("Elige al menos un destinatario.");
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
      title={alias ? "Editar alias" : "Nuevo alias"}
      onClose={onClose}
      width={540}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="adm-alias" className="btn primary" disabled={busy || noDomains || loadingLists}>
            {busy ? "Guardando…" : alias ? "Guardar" : "Crear alias"}
          </button>
        </>
      }
    >
      {noDomains ? (
        <p>
          Primero necesitas un dominio. <Link to="/admin/domains">Añade uno en Dominios</Link>.
        </p>
      ) : (
        <form id="adm-alias" onSubmit={submit} noValidate>
          {alias ? (
            <div className="field">
              <span>Dirección</span>
              <strong className="adm-break">{alias.address}</strong>
            </div>
          ) : (
            <AddressInput label="Dirección" local={local} domain={dom} domains={domains} onLocal={setLocal} onDomain={setDomain} autoFocus />
          )}
          <fieldset className="adm-fieldset">
            <legend>
              Entregar a <span className="muted">({targets.length} seleccionado(s))</span>
            </legend>
            {targets.length > 0 && (
              <div className="adm-chip-list adm-selected">
                {targets.map((t) => (
                  <span key={t} className="chip">
                    {t}
                    <button type="button" aria-label={`Quitar ${t}`} onClick={() => toggle(t)}>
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
                    <input type="search" placeholder="Filtrar usuarios" value={filter} onChange={(e) => setFilter(e.target.value)} aria-label="Filtrar usuarios" />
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
                  {shown.length === 0 && <li className="muted small">Ningún usuario coincide.</li>}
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
