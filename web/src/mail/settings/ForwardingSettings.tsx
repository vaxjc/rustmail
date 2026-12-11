// "Forwarding" tab: addresses confirmed with a code and automatic forwarding of all mail.
import { useState } from "react";
import { Forward, Plus, Trash2 } from "lucide-react";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton } from "../../lib/ui";
import { ConfirmDialog, ErrorBox, Loading, StatusChip, errMsg, useApi } from "../../admin/common";
import { Radios, SettingRow } from "./controls";
import { mbox, type Disposition, type Forwarding, type ForwardingAddress } from "./mailboxApi";
import { useT } from "./settings.i18n";

export function ForwardingSettings() {
  const { data, error, reload, setData } = useApi(() => mbox.forwarding(), []);
  const [adding, setAdding] = useState(false);
  const [verifying, setVerifying] = useState<ForwardingAddress | null>(null);
  const [removing, setRemoving] = useState<ForwardingAddress | null>(null);
  const [status, setStatus] = useState("");
  const toast = useToast();
  const t = useT();

  if (error && !data) return <ErrorBox error={error} onRetry={() => void reload()} />;
  if (!data) return <Loading />;
  const verified = data.addresses.filter((a) => a.status === "verified");

  const save = async (patch: Partial<Pick<Forwarding, "enabled" | "address" | "disposition">>) => {
    const body = { enabled: data.enabled, address: data.address, disposition: data.disposition, ...patch };
    if (body.enabled && !body.address) body.address = verified[0]?.address ?? null;
    setStatus(t("status.saving"));
    try {
      setData(await mbox.saveForwarding(body));
      setStatus(t("status.saved"));
    } catch (e) {
      setStatus("");
      toast(errMsg(e, t("error.save")));
    }
  };

  const resend = async (a: ForwardingAddress) => {
    try {
      setData(await mbox.resendForwardingCode(a.id));
      toast(t("fwd.codeResent", { address: a.address }));
    } catch (e) {
      toast(errMsg(e, t("fwd.resendFailed")));
    }
  };

  return (
    <div className="mset-section">
      <div className="mset-section-head">
        <div>
          <h2>{t("fwd.title")}</h2>
          <p className="muted small">{t("fwd.lead")}</p>
        </div>
        <button type="button" className="btn outline" onClick={() => setAdding(true)}>
          <Plus size={16} /> {t("fwd.add")}
        </button>
      </div>

      {data.addresses.length > 0 && (
        <ul className="mset-list" aria-label={t("fwd.listAria")}>
          {data.addresses.map((a) => (
            <li key={a.id} className="mset-list-row">
              <div className="mset-label-name">
                <Forward size={16} aria-hidden="true" />
                <span className="mset-ellipsis">{a.address}</span>
                {a.status === "verified" ? <StatusChip tone="ok">{t("fwd.confirmed")}</StatusChip> : <StatusChip tone="warn">{t("fwd.pending")}</StatusChip>}
              </div>
              <div className="mset-list-actions">
                {a.status === "pending" && (
                  <>
                    <button type="button" className="btn text small" onClick={() => setVerifying(a)}>
                      {t("fwd.enterCode")}
                    </button>
                    <button type="button" className="btn text small" onClick={() => void resend(a)}>
                      {t("fwd.resendCode")}
                    </button>
                  </>
                )}
                <IconButton label={t("fwd.removeAria", { address: a.address })} onClick={() => setRemoving(a)}>
                  <Trash2 size={18} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}

      <SettingRow title={t("fwd.auto")} hint={t("fwd.autoHint")} id="mset-f-on">
        {verified.length === 0 ? (
          <p className="muted small">{t("fwd.needAddress")}</p>
        ) : (
          <div className="mset-form">
            <Radios
              name="fwd_enabled"
              value={data.enabled ? "on" : "off"}
              options={[
                { value: "off", label: t("fwd.off") },
                { value: "on", label: t("fwd.on") },
              ]}
              onChange={(v) => void save({ enabled: v === "on" })}
            />
            <label className="field">
              <span>{t("fwd.forwardTo")}</span>
              <select className="mset-select" value={data.address ?? verified[0].address} onChange={(e) => void save({ address: e.target.value })}>
                {verified.map((a) => (
                  <option key={a.id} value={a.address}>
                    {a.address}
                  </option>
                ))}
              </select>
            </label>
            <label className="field">
              <span>{t("fwd.disposition")}</span>
              <select className="mset-select" value={data.disposition} onChange={(e) => void save({ disposition: e.target.value as Disposition })}>
                <option value="keep">{t("fwd.keep")}</option>
                <option value="read">{t("fwd.read")}</option>
                <option value="archive">{t("fwd.archive")}</option>
                <option value="trash">{t("fwd.trash")}</option>
              </select>
            </label>
          </div>
        )}
      </SettingRow>
      <p className="mset-status muted small" role="status" aria-live="polite">
        {status}
      </p>
      <p className="muted small">{t("fwd.filterTip")}</p>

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
            toast(t("fwd.addressConfirmed", { address: verifying.address }));
          }}
        />
      )}
      {removing && (
        <ConfirmDialog
          title={t("fwd.removeTitle")}
          confirmLabel={t("action.remove")}
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => {
            setData(await mbox.deleteForwardingAddress(removing.id));
            toast(t("fwd.removed"));
          }}
        >
          <p>
            {data.enabled && data.address === removing.address
              ? t("fwd.removeConfirmActive", { address: removing.address })
              : t("fwd.removeConfirm", { address: removing.address })}
          </p>
        </ConfirmDialog>
      )}
    </div>
  );
}

function AddAddressDialog({ onClose, onAdded }: { onClose: () => void; onAdded: (f: Forwarding, address: string) => void }) {
  const t = useT();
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
      setErr(errMsg(e2, t("fwd.addFailed")));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("fwd.add")}
      onClose={onClose}
      width={440}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !addr.trim()} onClick={() => void go()}>
            {busy ? t("fwd.sending") : t("action.next")}
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void go(e)}>
        <label className="field">
          <span>{t("fwd.emailAddress")}</span>
          <input type="email" value={addr} onChange={(e) => setAddr(e.target.value)} autoComplete="email" />
        </label>
        <p className="muted small">{t("fwd.codeHint")}</p>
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
  const t = useT();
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
      setErr(errMsg(e2, t("fwd.wrongCode")));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("fwd.confirmTitle")}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("fwd.later")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !valid} onClick={() => void go()}>
            {busy ? t("fwd.checking") : t("action.confirm")}
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void go(e)}>
        <p className="mset-dialog-text">
          {t.rich("fwd.codeSent", { address: address.address, b: (c) => <strong>{c}</strong> })}
        </p>
        <label className="field">
          <span>{t("fwd.code")}</span>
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
