import { useEffect, useState, type FormEvent } from "react";
import { Link, useParams } from "react-router-dom";
import { ArrowLeft, Globe, Plus, RefreshCw, Trash2 } from "lucide-react";
import { api, type DnsRecord, type Domain } from "../api";
import { listDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import {
  ConfirmDialog, CopyButton, EmptyState, ErrorBox, Loading, PageHead, StatusChip, errMsg, isDomain, useApi, usePageTitle,
  type ChipTone,
} from "./common";
import { CloudflarePanel } from "./CloudflarePanel";
import { DomainWkd } from "../vault/AdminVault";
import { DomainMailTlsPanel } from "./MailTls";

export function DomainsPage() {
  usePageTitle("Dominios");
  const toast = useToast();
  const { data, setData, error, loading, reload } = useApi(() => api.adminDomains().then((r) => r.domains));
  const [adding, setAdding] = useState(false);
  const [deleting, setDeleting] = useState<Domain | null>(null);

  return (
    <>
      <PageHead
        title="Dominios"
        subtitle="Los dominios para los que este servidor recibe y envía correo."
        actions={
          <button type="button" className="btn primary" onClick={() => setAdding(true)}>
            <Plus size={18} /> Añadir dominio
          </button>
        }
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && data.length === 0 && (
        <EmptyState icon={<Globe size={28} />} title="Aún no hay dominios">
          Añade tu primer dominio para poder crear cuentas de correo.
        </EmptyState>
      )}
      {data && data.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table">
            <thead>
              <tr>
                <th>Dominio</th>
                <th className="num">Usuarios</th>
                <th className="num">Alias</th>
                <th>Recoge todo (catch-all)</th>
                <th>Añadido</th>
                <th className="adm-th-actions">
                  <span className="adm-sr-only">Acciones</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {data.map((d) => (
                <tr key={d.id}>
                  <td className="adm-td-main">
                    <Link to={`/admin/domains/${d.id}`} className="adm-strong-link">
                      {d.name}
                    </Link>
                  </td>
                  <td className="num" data-label="Usuarios">
                    {d.users}
                  </td>
                  <td className="num" data-label="Alias">
                    {d.aliases}
                  </td>
                  <td data-label="Catch-all" className="adm-td-wrap">{d.catch_all ? <span className="adm-mono adm-break">{d.catch_all}</span> : <span className="muted">—</span>}</td>
                  <td data-label="Añadido">{listDate(d.created_at)}</td>
                  <td className="adm-td-actions">
                    <Link to={`/admin/domains/${d.id}`} className="btn outline small">
                      DNS y ajustes
                    </Link>
                    <IconButton label={`Eliminar ${d.name}`} onClick={() => setDeleting(d)} className="danger">
                      <Trash2 size={18} />
                    </IconButton>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {adding && (
        <AddDomainDialog
          onClose={() => setAdding(false)}
          onCreated={(d) => {
            setData((list) => [...(list ?? []), d].sort((a, b) => a.name.localeCompare(b.name)));
            toast(`Dominio ${d.name} añadido. Configura ahora sus registros DNS.`);
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title="Eliminar dominio"
          confirmLabel="Eliminar"
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await api.adminDeleteDomain(deleting.id);
            setData((list) => (list ?? []).filter((x) => x.id !== deleting.id));
            toast(`Dominio ${deleting.name} eliminado.`);
          }}
        >
          <p>
            ¿Eliminar <strong>{deleting.name}</strong>? El servidor dejará de aceptar correo para este dominio.
          </p>
          {(deleting.users > 0 || deleting.aliases > 0) && (
            <p className="adm-hint danger">
              Tiene {deleting.users} usuario(s) y {deleting.aliases} alias. Hay que eliminarlos antes de poder borrar el dominio.
            </p>
          )}
        </ConfirmDialog>
      )}
    </>
  );
}

function AddDomainDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (d: Domain) => void }) {
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const clean = name.trim().toLowerCase().replace(/\.$/, "");
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!isDomain(clean)) return setError("Escribe un dominio válido, por ejemplo empresa.com.");
    setBusy(true);
    setError(null);
    try {
      const r = await api.adminCreateDomain(clean);
      onCreated(r.domain);
      onClose();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Añadir dominio"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="adm-add-domain" className="btn primary" disabled={busy || !clean}>
            {busy ? "Añadiendo…" : "Añadir"}
          </button>
        </>
      }
    >
      <form id="adm-add-domain" onSubmit={submit} noValidate>
        <label className="field">
          <span>Dominio</span>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="empresa.com" autoCapitalize="none" autoComplete="off" spellCheck={false} />
        </label>
        <p className="adm-hint">Después tendrás que añadir unos registros en el DNS del dominio para que el correo funcione.</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

const PURPOSE: Record<DnsRecord["purpose"], string> = {
  receive: "Recepción",
  spf: "SPF",
  dmarc: "DMARC",
  dkim: "DKIM",
  host: "Servidor",
  "mta-sts": "MTA-STS",
  "mta-sts-host": "MTA-STS (web)",
  tlsrpt: "TLS-RPT",
  dane: "DANE",
};
const STATUS: Record<DnsRecord["status"], { tone: ChipTone; text: string }> = {
  ok: { tone: "ok", text: "Correcto" },
  missing: { tone: "bad", text: "Falta" },
  mismatch: { tone: "warn", text: "Distinto" },
  manual: { tone: "muted", text: "Revisar a mano" },
  optional: { tone: "info", text: "Opcional" },
};

export function DomainDetail() {
  const { id = "" } = useParams<{ id: string }>();
  const toast = useToast();
  const domains = useApi(() => api.adminDomains().then((r) => r.domains), []);
  const users = useApi(() => api.adminUsers().then((r) => r.users), []);
  const dns = useApi(() => api.adminDomainDns(id), [id]);
  const domain = domains.data?.find((d) => d.id === id) ?? null;
  usePageTitle(domain ? domain.name : "Dominio");

  const [catchAll, setCatchAll] = useState<string>("");
  const [saving, setSaving] = useState(false);
  useEffect(() => setCatchAll(domain?.catch_all ?? ""), [domain?.catch_all]);

  const domainUsers = domain ? (users.data ?? []).filter((u) => u.email.toLowerCase().endsWith(`@${domain.name.toLowerCase()}`)) : [];

  const saveCatchAll = async () => {
    if (!domain) return;
    setSaving(true);
    try {
      const r = await api.adminUpdateDomain(domain.id, catchAll || null);
      domains.setData((list) => (list ?? []).map((d) => (d.id === r.domain.id ? r.domain : d)));
      toast(r.domain.catch_all ? `El correo a direcciones inexistentes irá a ${r.domain.catch_all}.` : "Catch-all desactivado.");
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setSaving(false);
    }
  };

  if (domains.error) return <ErrorBox error={domains.error} onRetry={() => void domains.reload()} />;
  if (!domains.data) return <Loading />;
  if (!domain)
    return (
      <EmptyState icon={<Globe size={28} />} title="No se encuentra el dominio">
        <Link to="/admin/domains">Volver a la lista de dominios</Link>
      </EmptyState>
    );

  const records = dns.data?.records ?? [];
  const pendingCount = records.filter((r) => r.status === "missing" || r.status === "mismatch").length;

  return (
    <>
      <Link to="/admin/domains" className="adm-back">
        <ArrowLeft size={16} /> Dominios
      </Link>
      <PageHead
        title={domain.name}
        subtitle={`${domain.users} usuario(s) · ${domain.aliases} alias · añadido el ${listDate(domain.created_at)}`}
      />

      <CloudflarePanel domainId={domain.id} domainName={domain.name} onChanged={() => void dns.reload()} />

      <section className="adm-card" aria-labelledby="dns-title">
        <div className="adm-card-head">
          <h2 id="dns-title">Registros DNS</h2>
          <button type="button" className="btn outline" onClick={() => void dns.reload()} disabled={dns.loading}>
            <RefreshCw size={16} className={dns.loading ? "adm-spin" : undefined} /> Volver a comprobar
          </button>
        </div>
        <p className="muted adm-lead">
          Añade estos registros en el panel DNS de quien te vende el dominio. El registro MX indica a Internet a qué servidor entregar tu
          correo; SPF, DKIM y DMARC demuestran que los mensajes que envías son legítimos y evitan que acaben en spam.
        </p>
        {dns.data && (
          <p className="adm-hint">
            Modo de recepción: <strong>{dns.data.mode === "cloudflare" ? "Cloudflare Email Routing" : "SMTP directo"}</strong>.{" "}
            {pendingCount === 0 ? "Todo lo que se puede comprobar está bien." : `${pendingCount} registro(s) por corregir.`} Los cambios de DNS
            pueden tardar unos minutos (a veces horas) en verse.
          </p>
        )}
        {dns.error && <ErrorBox error={dns.error} onRetry={() => void dns.reload()} />}
        {!dns.data && dns.loading && <Loading text="Comprobando el DNS…" />}
        {dns.data && records.length === 0 && <p className="muted">No hay registros que mostrar.</p>}
        {records.length > 0 && (
          <div className="adm-table-wrap flush">
            <table className="adm-table adm-dns">
              <thead>
                <tr>
                  <th>Estado</th>
                  <th>Tipo</th>
                  <th>Nombre (host)</th>
                  <th>Valor</th>
                </tr>
              </thead>
              <tbody>
                {records.map((r, i) => (
                  <tr key={`${r.kind}-${r.host}-${i}`}>
                    <td className="adm-td-main adm-dns-status">
                      <StatusChip tone={STATUS[r.status].tone}>{STATUS[r.status].text}</StatusChip>
                      <span className="adm-purpose">{PURPOSE[r.purpose]}</span>
                    </td>
                    <td data-label="Tipo">
                      <span className="adm-kind">{r.kind}</span>
                      {r.priority !== undefined && <span className="muted small"> prioridad {r.priority}</span>}
                    </td>
                    <td data-label="Nombre">
                      <div className="adm-code">
                        <code>{r.host}</code>
                        <CopyButton text={r.host} label={`Copiar nombre ${r.host}`} />
                      </div>
                    </td>
                    <td data-label="Valor" className="adm-dns-value">
                      <div className="adm-code">
                        <code>{r.value}</code>
                        <CopyButton text={r.value} label="Copiar valor" />
                      </div>
                      {r.status !== "ok" && r.found.length > 0 && (
                        <div className="adm-found">
                          Publicado ahora:{" "}
                          {r.found.map((f, j) => (
                            <code key={j}>{f}</code>
                          ))}
                        </div>
                      )}
                      {r.note && <div className="adm-note">{r.note}</div>}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <DomainMailTlsPanel domainId={domain.id} onChanged={() => void dns.reload()} />

      {/* Publicación de claves OpenPGP (WKD) del dominio (ver vault/). */}
      <DomainWkd domain={domain.name} />

      <section className="adm-card" aria-labelledby="catchall-title">
        <h2 id="catchall-title">Recoger todo (catch-all)</h2>
        <p className="muted adm-lead">
          El correo enviado a direcciones de <strong>{domain.name}</strong> que no existen se puede entregar a un usuario en lugar de
          rechazarse. Útil para no perder mensajes con erratas; a cambio, recibirás más spam.
        </p>
        {users.error && <ErrorBox error={users.error} onRetry={() => void users.reload()} />}
        <div className="adm-inline adm-wrap">
          <label className="field grow adm-no-mb">
            <span>Entregar a</span>
            <select value={catchAll} onChange={(e) => setCatchAll(e.target.value)} disabled={!users.data}>
              <option value="">Nadie (rechazar)</option>
              {domainUsers.map((u) => (
                <option key={u.id} value={u.email}>
                  {u.name ? `${u.name} <${u.email}>` : u.email}
                </option>
              ))}
              {catchAll && !domainUsers.some((u) => u.email === catchAll) && <option value={catchAll}>{catchAll}</option>}
            </select>
          </label>
          <button type="button" className="btn primary adm-align-end" onClick={() => void saveCatchAll()} disabled={saving || catchAll === (domain.catch_all ?? "")}>
            {saving ? "Guardando…" : "Guardar"}
          </button>
        </div>
        {users.data && domainUsers.length === 0 && (
          <p className="adm-hint">
            Este dominio aún no tiene usuarios. <Link to="/admin/users">Crea uno</Link> para poder usarlo como destino.
          </p>
        )}
      </section>
    </>
  );
}
