// Administración → Bóveda y PGP: política, quién la usa (sin claves) y cómo ayudar a recuperar el acceso.
import { useState } from "react";
import { AlertTriangle, Lock } from "lucide-react";
import { CopyButton, EmptyState, ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "../admin/common";
import { useToast } from "../lib/toast";
import { groupFingerprint } from "./crypto";
import { vaultApi, type Policy } from "./api";
import "./vault.css";

const day = (unix: number | null) => (unix ? new Date(unix * 1000).toLocaleDateString("es", { day: "numeric", month: "short", year: "numeric" }) : "—");

export function VaultAdminPage() {
  usePageTitle("Bóveda y PGP");
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => vaultApi.admin());
  const [busy, setBusy] = useState(false);
  if (error) return <ErrorBox error={error} onRetry={() => void reload()} />;
  if (!data || loading) return <Loading />;
  const save = async (p: Policy) => {
    setBusy(true);
    try {
      await vaultApi.adminPolicy(p);
      await reload();
      toast("Política guardada.");
    } catch (e) {
      toast(errMsg(e));
    } finally {
      setBusy(false);
    }
  };
  const withKey = data.users.filter((u) => u.has_key);
  return (
    <div className="adm-page">
      <div className="adm-inner">
        <PageHead title="Bóveda y PGP" subtitle="Cifrado de extremo a extremo opcional para cada persona: claves OpenPGP, Bóveda de correo y publicación WKD." />
        <section className="adm-card">
          <h2>Política</h2>
          <label className="vlt-check-row">
            <input type="checkbox" checked={data.policy.allow_pgp} disabled={busy} onChange={(e) => void save({ ...data.policy, allow_pgp: e.target.checked })} />
            <span>
              Permitir claves OpenPGP
              <small className="muted"> — cifrar y firmar mensajes, publicar claves por WKD, leer correo cifrado.</small>
            </span>
          </label>
          <label className="vlt-check-row">
            <input type="checkbox" checked={data.policy.allow_vault} disabled={busy} onChange={(e) => void save({ ...data.policy, allow_vault: e.target.checked })} />
            <span>
              Permitir la Bóveda
              <small className="muted"> — el correo de quien la active se guarda cifrado con su clave; el servidor y los administradores no pueden leerlo.</small>
            </span>
          </label>
          <p className="adm-hint">Desactivar la Bóveda no descifra nada: quien ya la tenga sigue igual, pero nadie nuevo puede activarla.</p>
        </section>

        <section className="adm-card">
          <h2>Quién la usa</h2>
          {withKey.length === 0 ? (
            <EmptyState icon={<Lock size={28} />} title="Nadie tiene clave todavía" />
          ) : (
            <div className="adm-table-wrap">
              <table className="adm-table">
                <thead>
                  <tr>
                    <th>Persona</th>
                    <th>Bóveda</th>
                    <th>Huella</th>
                    <th>Caduca</th>
                    <th>Estado</th>
                  </tr>
                </thead>
                <tbody>
                  {withKey.map((u) => (
                    <tr key={u.id}>
                      <td>
                        {u.name}
                        <div className="muted small">{u.email}</div>
                      </td>
                      <td>{u.vault_enabled ? <StatusChip tone="ok">Desde {day(u.vault_since)}</StatusChip> : <StatusChip tone="muted">No</StatusChip>}</td>
                      <td>
                        <code className="vlt-fpr small">{u.fingerprint ? groupFingerprint(u.fingerprint).slice(-24) : ""}</code>
                      </td>
                      <td>{day(u.expires_at)}</td>
                      <td>
                        {u.password_stale && <StatusChip tone="warn">Necesita su frase</StatusChip>} {!u.has_recovery && <StatusChip tone="warn">Sin frase</StatusChip>}{" "}
                        {u.publish_wkd && <StatusChip tone="info">WKD</StatusChip>}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <p className="adm-hint">Aquí no hay claves privadas ni nada que permita leer ese correo: solo el estado.</p>
        </section>

        <section className="adm-card">
          <h2>Si alguien pierde el acceso</h2>
          <ul className="vlt-list">
            <li>
              <AlertTriangle size={14} /> Restablecer la contraseña <strong>no</strong> recupera el correo de la Bóveda: la persona necesita su frase de
              recuperación de 24 palabras.
            </li>
            <li>Tras el restablecimiento, debe entrar con la contraseña nueva, ir a Configuración → Cifrado → Desbloquear y usar «Recuperar mi cuenta con la frase».</li>
            <li>Sin la frase y sin la contraseña anterior, ese correo no se puede leer. Puede salir de la Bóveda y crear una clave nueva para lo que llegue después.</li>
          </ul>
        </section>

        <WkdDnsCard records={data.dns} />
      </div>
    </div>
  );
}

export function WkdDnsCard({ records }: { records: { domain: string; records: { type: string; name: string; value: string; note: string }[]; check_url: string }[] }) {
  if (!records.length) return null;
  return (
    <section className="adm-card">
      <h2>Publicación de claves (WKD)</h2>
      <p className="muted adm-lead">
        RustMail publica las claves de quien lo permita en <code>/.well-known/openpgpkey/</code> de la web (método directo). Para el método avanzado, que
        usan GnuPG, Thunderbird y otros primero, crea este registro en cada dominio:
      </p>
      <div className="adm-table-wrap">
        <table className="adm-table">
          <thead>
            <tr>
              <th>Tipo</th>
              <th>Nombre</th>
              <th>Valor</th>
            </tr>
          </thead>
          <tbody>
            {records.flatMap((d) =>
              d.records.map((r) => (
                <tr key={d.domain + r.name}>
                  <td>{r.type}</td>
                  <td>
                    <code>{r.name}</code> <CopyButton text={r.name} />
                  </td>
                  <td>
                    <code>{r.value}</code> <CopyButton text={r.value} />
                    <div className="adm-note">{r.note}</div>
                  </td>
                </tr>
              )),
            )}
          </tbody>
        </table>
      </div>
    </section>
  );
}

/** Registro WKD de un dominio (en Administración → Dominios). */
export function DomainWkd({ domain }: { domain: string }) {
  const { data } = useApi(() => vaultApi.admin());
  const d = data?.dns.filter((x) => x.domain === domain) ?? [];
  if (!data?.policy.allow_pgp || !d.length) return null;
  return <WkdDnsCard records={d} />;
}

/** Aviso al restablecer la contraseña de alguien con clave o Bóveda. */
export function VaultResetWarning({ userId }: { userId: string }) {
  const { data } = useApi(() => vaultApi.admin());
  const u = data?.users.find((x) => x.id === userId);
  if (!u?.has_key) return null;
  return (
    <p className="vlt-warn" role="note">
      <AlertTriangle size={16} />
      {u.vault_enabled
        ? " Esta persona usa la Bóveda: con la contraseña nueva no podrá leer ese correo hasta usar su frase de recuperación. Nadie más puede abrirlo."
        : " Esta persona tiene clave OpenPGP: tendrá que desbloquearla con su frase de recuperación para leer el correo cifrado."}
    </p>
  );
}
