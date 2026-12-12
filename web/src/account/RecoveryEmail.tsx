import { useState, type FormEvent } from "react";
import { Mail } from "lucide-react";
import { errMsg } from "../admin/common";
import { accountsApi } from "../lib/accountsApi";
import { useT } from "../lib/accounts.i18n";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { Dialog } from "../lib/ui";

/** Account settings → Security: the address where password reset links are sent. */
export function RecoveryEmailRow({ email, onChanged }: { email: string | null; onChanged: () => Promise<void> }) {
  const t = useT();
  const [open, setOpen] = useState<"edit" | "remove" | null>(null);
  return (
    <li className="sec-row">
      <span className="sec-icon" aria-hidden="true">
        <Mail size={20} />
      </span>
      <div className="sec-row-text">
        <strong>{t("recovery.title")}</strong>
        <span className="muted sec-break">{email ? t.rich("recovery.current", { email, b: (c) => <strong>{c}</strong> }) : t("recovery.none")}</span>
      </div>
      <div className="sec-row-actions">
        {email && (
          <button type="button" className="btn text danger small" onClick={() => setOpen("remove")}>
            {t("action.remove")}
          </button>
        )}
        <button type="button" className="btn outline small" onClick={() => setOpen("edit")}>
          {email ? t("recovery.change") : t("recovery.add")}
        </button>
      </div>
      {open && (
        <RecoveryEmailDialog
          current={email}
          remove={open === "remove"}
          onClose={() => setOpen(null)}
          onDone={async () => {
            setOpen(null);
            await onChanged();
          }}
        />
      )}
    </li>
  );
}

function RecoveryEmailDialog({
  current,
  remove,
  onClose,
  onDone,
}: {
  current: string | null;
  remove: boolean;
  onClose: () => void;
  onDone: () => Promise<void>;
}) {
  const t = useT();
  const toast = useToast();
  const { user } = useAuth();
  const [email, setEmail] = useState(remove ? "" : (current ?? ""));
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!password) return setError(t("recovery.passwordRequired"));
    setBusy(true);
    setError(null);
    try {
      const r = await accountsApi.setRecoveryEmail(remove ? null : email.trim(), password);
      toast(r.recovery_email ? t("recovery.saved") : t("recovery.removed"));
      await onDone();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={remove ? t("recovery.removeTitle") : t("recovery.title")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button
            type="submit"
            form="sec-recovery-email"
            className={`btn primary${remove ? " adm-danger" : ""}`}
            disabled={busy || !password || (!remove && !email.trim())}
          >
            {busy ? t("state.oneMoment") : remove ? t("action.remove") : t("action.save")}
          </button>
        </>
      }
    >
      <form id="sec-recovery-email" onSubmit={(e) => void submit(e)} noValidate>
        {remove ? (
          <p className="adm-confirm">{t("recovery.removeText")}</p>
        ) : (
          <label className="field">
            <span>{t("recovery.address")}</span>
            <input
              type="email"
              inputMode="email"
              autoComplete="email"
              autoCapitalize="none"
              spellCheck={false}
              value={email}
              onChange={(e) => {
                setEmail(e.target.value);
                setError(null);
              }}
            />
            <small className="adm-hint">{t("recovery.hint")}</small>
          </label>
        )}
        <input type="email" autoComplete="username" value={user?.email ?? ""} readOnly hidden />
        <label className="field">
          <span>{t("recovery.password")}</span>
          <input
            type="password"
            value={password}
            onChange={(e) => {
              setPassword(e.target.value);
              setError(null);
            }}
            autoComplete="current-password"
          />
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}
