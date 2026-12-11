// Pestaña «Reenvío»: direcciones confirmadas con código y reenvío automático de todo el correo.
import { useState } from "react";
import { Forward, Plus, Trash2 } from "lucide-react";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton } from "../../lib/ui";
import { ConfirmDialog, ErrorBox, Loading, StatusChip, errMsg, useApi } from "../../admin/common";
import { Radios, SettingRow } from "./controls";
import { mbox, type Disposition, type Forwarding, type ForwardingAddress } from "./mailboxApi";

export function ForwardingSettings() {
  const { data, error, reload, setData } = useApi(() => mbox.forwarding(), []);
  const [adding, setAdding] = useState(false);
  const [verifying, setVerifying] = useState<ForwardingAddress | null>(null);
  const [removing, setRemoving] = useState<ForwardingAddress | null>(null);
  const [status, setStatus] = useState("");
  const toast = useToast();

  if (error && !data) return <ErrorBox error={error} onRetry={() => void reload()} />;
  if (!data) return <Loading />;
  const verified = data.addresses.filter((a) => a.status === "verified");

  const save = async (patch: Partial<Pick<Forwarding, "enabled" | "address" | "disposition">>) => {
    const body = { enabled: data.enabled, address: data.address, disposition: data.disposition, ...patch };
    if (body.enabled && !body.address) body.address = verified[0]?.address ?? null;
    setStatus("Guardando…");
    try {
      setData(await mbox.saveForwarding(body));
      setStatus("Cambios guardados");
    } catch (e) {
      setStatus("");
      toast(errMsg(e, "No se pudo guardar"));
    }
  };

  const resend = async (a: ForwardingAddress) => {
    try {
      setData(await mbox.resendForwardingCode(a.id));
      toast(`Código reenviado a ${a.address}`);
    } catch (e) {
      toast(errMsg(e, "No se pudo reenviar el código"));
    }
  };

  return (
    <div className="mset-section">
      <div className="mset-section-head">
        <div>
          <h2>Reenvío</h2>
          <p className="muted small">
            Para evitar que se reenvíe correo a quien no debe, cada dirección tiene que confirmarse con el código que le enviamos.
          </p>
        </div>
        <button type="button" className="btn outline" onClick={() => setAdding(true)}>
          <Plus size={16} /> Añadir dirección de reenvío
        </button>
      </div>

      {data.addresses.length > 0 && (
        <ul className="mset-list" aria-label="Direcciones de reenvío">
          {data.addresses.map((a) => (
            <li key={a.id} className="mset-list-row">
              <div className="mset-label-name">
                <Forward size={16} aria-hidden="true" />
                <span className="mset-ellipsis">{a.address}</span>
                {a.status === "verified" ? <StatusChip tone="ok">Confirmada</StatusChip> : <StatusChip tone="warn">Pendiente</StatusChip>}
              </div>
              <div className="mset-list-actions">
                {a.status === "pending" && (
                  <>
                    <button type="button" className="btn text small" onClick={() => setVerifying(a)}>
                      Introducir código
                    </button>
                    <button type="button" className="btn text small" onClick={() => void resend(a)}>
                      Reenviar código
                    </button>
                  </>
                )}
                <IconButton label={`Quitar ${a.address}`} onClick={() => setRemoving(a)}>
                  <Trash2 size={18} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}

      <SettingRow title="Reenviar automáticamente" hint="Envía una copia de todo el correo entrante (salvo Spam y Papelera)." id="mset-f-on">
        {verified.length === 0 ? (
          <p className="muted small">Añade y confirma una dirección para poder activarlo.</p>
        ) : (
          <div className="mset-form">
            <Radios
              name="fwd_enabled"
              value={data.enabled ? "on" : "off"}
              options={[
                { value: "off", label: "Desactivado" },
                { value: "on", label: "Reenviar una copia del correo entrante" },
              ]}
              onChange={(v) => void save({ enabled: v === "on" })}
            />
            <label className="field">
              <span>Reenviar a</span>
              <select className="mset-select" value={data.address ?? verified[0].address} onChange={(e) => void save({ address: e.target.value })}>
                {verified.map((a) => (
                  <option key={a.id} value={a.address}>
                    {a.address}
                  </option>
                ))}
              </select>
            </label>
            <label className="field">
              <span>Y con la copia de RustMail</span>
              <select className="mset-select" value={data.disposition} onChange={(e) => void save({ disposition: e.target.value as Disposition })}>
                <option value="keep">Conservarla en Recibidos</option>
                <option value="read">Marcarla como leída</option>
                <option value="archive">Archivarla</option>
                <option value="trash">Eliminarla (a la papelera)</option>
              </select>
            </label>
          </div>
        )}
      </SettingRow>
      <p className="mset-status muted small" role="status" aria-live="polite">
        {status}
      </p>
      <p className="muted small">También puedes reenviar solo algunos mensajes con un filtro (pestaña «Filtros y direcciones bloqueadas»).</p>

      {adding && (
        <AddAddressDialog
          onClose={() => setAdding(false)}
          onAdded={(f, address) => {
            setData(f);
            setAdding(false);
            const added = f.addresses.find((a) => a.address === address.toLowerCase());
            if (added?.status === "pending") setVerifying(added);
          }}
        />
      )}
      {verifying && (
        <VerifyDialog
          address={verifying}
          onClose={() => setVerifying(null)}
          onVerified={(f) => {
            setData(f);
            setVerifying(null);
            toast(`${verifying.address} confirmada`);
          }}
        />
      )}
      {removing && (
        <ConfirmDialog
          title="Quitar dirección"
          confirmLabel="Quitar"
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => {
            setData(await mbox.deleteForwardingAddress(removing.id));
            toast("Dirección quitada");
          }}
        >
          <p>
            ¿Quitar {removing.address}?{data.enabled && data.address === removing.address ? " El reenvío automático se desactivará." : ""}
          </p>
        </ConfirmDialog>
      )}
    </div>
  );
}

function AddAddressDialog({ onClose, onAdded }: { onClose: () => void; onAdded: (f: Forwarding, address: string) => void }) {
  const [addr, setAddr] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const go = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!addr.trim()) return;
    setBusy(true);
    setErr(null);
    try {
      onAdded(await mbox.addForwardingAddress(addr.trim()), addr.trim());
    } catch (e2) {
      setErr(errMsg(e2, "No se pudo añadir"));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Añadir dirección de reenvío"
      onClose={onClose}
      width={440}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy || !addr.trim()} onClick={() => void go()}>
            {busy ? "Enviando…" : "Siguiente"}
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void go(e)}>
        <label className="field">
          <span>Dirección de correo</span>
          <input type="email" value={addr} onChange={(e) => setAddr(e.target.value)} autoComplete="email" />
        </label>
        <p className="muted small">Le enviaremos un código de confirmación de 6 cifras. Caduca en 7 días.</p>
        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

function VerifyDialog({ address, onClose, onVerified }: { address: ForwardingAddress; onClose: () => void; onVerified: (f: Forwarding) => void }) {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const valid = /^\d{6}$/.test(code.trim());
  const go = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!valid) return;
    setBusy(true);
    setErr(null);
    try {
      onVerified(await mbox.verifyForwardingAddress(address.id, code.trim()));
    } catch (e2) {
      setErr(errMsg(e2, "Código incorrecto"));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Confirmar dirección"
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Más tarde
          </button>
          <button type="button" className="btn primary" disabled={busy || !valid} onClick={() => void go()}>
            {busy ? "Comprobando…" : "Confirmar"}
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void go(e)}>
        <p className="mset-dialog-text">
          Hemos enviado un código a <strong>{address.address}</strong>. Escríbelo aquí para empezar a reenviar a esa dirección.
        </p>
        <label className="field">
          <span>Código de confirmación</span>
          <input
            value={code}
            onChange={(e) => setCode(e.target.value.replace(/\D/g, "").slice(0, 6))}
            inputMode="numeric"
            autoComplete="one-time-code"
            className="mset-code"
            aria-invalid={!!err || undefined}
          />
        </label>
        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
