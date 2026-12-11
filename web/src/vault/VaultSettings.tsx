// Settings → Security → Encryption: OpenPGP key, recovery phrase, Vault, migration and contact keys.
import { useEffect, useRef, useState, type FormEvent } from "react";
import * as openpgp from "openpgp";
import { AlertTriangle, Download, KeyRound, Lock, LockOpen, RefreshCw, ShieldCheck, Trash2, Upload as UploadIcon } from "lucide-react";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { Dialog } from "../lib/ui";
import { ConfirmDialog, StatusChip } from "../admin/common";
import { generateUserKey, groupFingerprint, newPhrase, readPublic, renewKey, wrapWithPhrase, type Enrolment } from "./crypto";
import { vaultApi, type ContactKey } from "./api";
import { clearLocalIndex, forgetKeys, indexInBackground, lock, refreshStatus, setRemember, setUnlocked, useVault, vaultState } from "./store";
import { migrate, type Progress } from "./migrate";
import { errText, PhraseStep, UnlockDialog } from "./VaultUi";
import "./vault.css";
import { formatDate } from "../lib/i18n";
import { useT } from "./i18n";

const day = (unix: number | null | undefined) => (unix ? formatDate(unix * 1000, { day: "numeric", month: "short", year: "numeric" }) : "—");

function download(name: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "application/pgp-keys" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function VaultSettings() {
  const { user } = useAuth();
  const tr = useT();
  const v = useVault(user?.id);
  const s = v.status;
  if (!user) return null;
  return (
    <section className="adm-card vlt-card" id="cifrado" aria-labelledby="vlt-title">
      <h2 id="vlt-title">{tr("settings.title")}</h2>
      <p className="muted adm-lead">{tr("settings.lead")}</p>
      {!s ? (
        <p className="muted">{tr("state.loading")}</p>
      ) : !s.policy.allow_pgp ? (
        <p className="vlt-warn">
          <AlertTriangle size={16} /> {tr("settings.noPgp")}
        </p>
      ) : !s.key ? (
        <CreateKey />
      ) : (
        <>
          <KeyPanel />
          <VaultPanel />
          <ContactsPanel />
        </>
      )}
      {v.status?.key && (
        <details className="vlt-details">
          <summary>{tr("settings.serverSees")}</summary>
          <ul>
            <li>{tr("settings.serverSees1")}</li>
            <li>{tr("settings.serverSees2")}</li>
            <li>{tr("settings.serverSees3")}</li>
            <li>{tr("settings.serverSees4")}</li>
          </ul>
        </details>
      )}
    </section>
  );
}

// ---------- key creation ----------

function CreateKey() {
  const { user } = useAuth();
  const toast = useToast();
  const tr = useT();
  const [open, setOpen] = useState(false);
  const [password, setPassword] = useState("");
  const [enrol, setEnrol] = useState<Enrolment | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const generate = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      setEnrol(await generateUserKey(user?.name ?? "", user?.email ?? "", password));
    } catch (err) {
      setError(errText(err, tr("create.failed")));
    } finally {
      setBusy(false);
    }
  };
  const save = async () => {
    if (!enrol) return;
    setBusy(true);
    setError(null);
    try {
      await vaultApi.putKey({ ...enrol.body, current_password: password });
      setUnlocked(enrol.unlocked);
      await refreshStatus();
      setOpen(false);
      toast(tr("create.done"));
    } catch (err) {
      setError(errText(err, tr("create.saveFailed")));
    } finally {
      setBusy(false);
    }
  };
  const close = () => {
    setOpen(false);
    setEnrol(null);
    setPassword("");
  };

  return (
    <div>
      <p>{tr("create.intro")}</p>
      <button type="button" className="btn primary" onClick={() => setOpen(true)}>
        <KeyRound size={16} /> {tr("create.button")}
      </button>
      {open && (
        <Dialog title={tr("create.dialogTitle")} onClose={close} width={600}>
          {!enrol ? (
            <form onSubmit={generate} className="vlt-form">
              <p className="muted">{tr("create.dialogIntro")}</p>
              <label className="field">
                <span>{tr("create.password")}</span>
                <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
              </label>
              {error && <p className="form-error">{error}</p>}
              <div className="adm-form-actions">
                <button className="btn primary" disabled={busy || !password}>
                  {busy ? tr("create.generating") : tr("create.generate")}
                </button>
              </div>
            </form>
          ) : (
            <>
              <PhraseStep phrase={enrol.phrase} onConfirmed={() => void save()} busy={busy} />
              {error && <p className="form-error">{error}</p>}
            </>
          )}
        </Dialog>
      )}
    </div>
  );
}

// ---------- the key ----------

function KeyPanel() {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const toast = useToast();
  const tr = useT();
  const key = v.status!.key!;
  const [unlock, setUnlock] = useState(false);
  const [phrase, setPhrase] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [busy, setBusy] = useState(false);
  const soon = key.expires_at && key.expires_at - Date.now() / 1000 < 60 * 86400;

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    try {
      await fn();
    } catch (err) {
      toast(errText(err, tr("key.failed")));
    } finally {
      setBusy(false);
    }
  };

  const renew = () =>
    run(async () => {
      const u = vaultState().unlocked;
      if (!u) return setUnlock(true);
      const r = await renewKey(u);
      await vaultApi.renew(r.publicArmored, r.secret_blob);
      setUnlocked({ ...u, privateKey: r.privateKey, publicKey: r.privateKey.toPublic() });
      await refreshStatus();
      toast(tr("key.renewed"));
    });

  const savePhrase = () =>
    run(async () => {
      const u = vaultState().unlocked;
      if (!u || !phrase) return;
      await vaultApi.putRecovery(await wrapWithPhrase(u.k, phrase));
      setPhrase(null);
      await refreshStatus();
      toast(tr("key.phraseSaved"));
    });

  return (
    <div className="vlt-block">
      <h3>{tr("key.title")}</h3>
      <dl className="vlt-dl">
        <dt>{tr("key.fingerprint")}</dt>
        <dd>
          <code className="vlt-fpr">{groupFingerprint(key.fingerprint)}</code>
        </dd>
        <dt>{tr("key.created")}</dt>
        <dd>{day(key.created_at)}</dd>
        <dt>{tr("key.expires")}</dt>
        <dd>
          {key.expires_at ? day(key.expires_at) : tr("word.never")} {soon ? <StatusChip tone="warn">{tr("key.renewSoon")}</StatusChip> : null}
        </dd>
        <dt>{tr("word.status")}</dt>
        <dd>
          {v.unlocked ? <StatusChip tone="ok">{tr("key.unlockedHere")}</StatusChip> : <StatusChip tone="muted">{tr("key.locked")}</StatusChip>}{" "}
          {key.password_stale && <StatusChip tone="warn">{tr("key.pendingRecovery")}</StatusChip>}
          {!key.has_recovery && <StatusChip tone="warn">{tr("key.noRecovery")}</StatusChip>}
        </dd>
      </dl>
      <div className="vlt-actions">
        {v.unlocked ? (
          <button type="button" className="btn outline" onClick={lock}>
            <Lock size={16} /> {tr("key.lock")}
          </button>
        ) : (
          <button type="button" className="btn primary" onClick={() => setUnlock(true)}>
            <LockOpen size={16} /> {tr("unlock.unlock")}
          </button>
        )}
        <button type="button" className="btn outline" onClick={() => download(tr("key.publicFile", { email: user?.email ?? "" }), key.public_key)}>
          <Download size={16} /> {tr("key.exportPublic")}
        </button>
        <button type="button" className="btn outline" disabled={!v.unlocked} onClick={() => setExporting(true)}>
          <Download size={16} /> {tr("key.exportPrivate")}
        </button>
        <button type="button" className="btn outline" disabled={busy || !v.unlocked} onClick={() => void renew()}>
          <RefreshCw size={16} /> {tr("key.renew")}
        </button>
        <button type="button" className="btn outline" disabled={!v.unlocked} onClick={() => setPhrase(newPhrase())}>
          <KeyRound size={16} /> {tr("key.newPhrase")}
        </button>
      </div>
      <label className="vlt-check-row">
        <input type="checkbox" checked={v.remembered} disabled={!v.unlocked} onChange={(e) => void setRemember(e.target.checked).catch((err) => toast(errText(err, tr("key.rememberFailed"))))} />
        <span>
          {tr("key.remember")}
          <small className="muted">{tr("key.rememberHint")}</small>
        </span>
      </label>
      <Options />
      <p className="adm-hint">{tr("key.serverAccess")}</p>
      {!v.status?.vault.enabled && v.status?.counts.vault === 0 && (
        <button type="button" className="btn text danger" onClick={() => setDeleting(true)}>
          <Trash2 size={16} /> {tr("key.delete")}
        </button>
      )}
      {unlock && <UnlockDialog onClose={() => setUnlock(false)} />}
      {phrase && (
        <Dialog title={tr("key.newPhrase")} onClose={() => setPhrase(null)} width={600}>
          <PhraseStep phrase={phrase} onConfirmed={() => void savePhrase()} busy={busy} />
        </Dialog>
      )}
      {exporting && <ExportPrivate onClose={() => setExporting(false)} />}
      {deleting && <DeleteKey onClose={() => setDeleting(false)} />}
    </div>
  );
}

function Options() {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const toast = useToast();
  const tr = useT();
  const key = v.status!.key!;
  const set = async (o: { publish_wkd?: boolean; attach_key?: boolean }) => {
    try {
      await vaultApi.options(o);
      await refreshStatus();
    } catch (err) {
      toast(errText(err, tr("options.saveFailed")));
    }
  };
  return (
    <div className="vlt-options">
      <label className="vlt-check-row">
        <input type="checkbox" checked={key.publish_wkd} onChange={(e) => void set({ publish_wkd: e.target.checked })} />
        <span>
          {tr("options.wkd")}
          <small className="muted">{tr("options.wkdHint")}</small>
        </span>
      </label>
      <label className="vlt-check-row">
        <input type="checkbox" checked={key.attach_key} onChange={(e) => void set({ attach_key: e.target.checked })} />
        <span>
          {tr("options.autocrypt")}
          <small className="muted">{tr("options.autocryptHint")}</small>
        </span>
      </label>
    </div>
  );
}

function ExportPrivate({ onClose }: { onClose: () => void }) {
  const { user } = useAuth();
  const tr = useT();
  const [pass, setPass] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const go = async (e: FormEvent) => {
    e.preventDefault();
    const u = vaultState().unlocked;
    if (!u) return;
    setBusy(true);
    try {
      const copy = await openpgp.readPrivateKey({ binaryKey: u.privateKey.write() });
      const locked = await openpgp.encryptKey({ privateKey: copy, passphrase: pass });
      download(tr("key.privateFile", { email: user?.email ?? "" }), locked.armor());
      onClose();
    } catch (err) {
      setError(errText(err, tr("export.failed")));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog title={tr("export.title")} onClose={onClose}>
      <form onSubmit={go} className="vlt-form">
        <p className="vlt-warn">
          <AlertTriangle size={16} /> {tr("export.warn")}
        </p>
        <label className="field">
          <span>{tr("export.password")}</span>
          <input type="password" autoComplete="new-password" value={pass} onChange={(e) => setPass(e.target.value)} />
        </label>
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || pass.length < 12}>
            {tr("action.download")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function DeleteKey({ onClose }: { onClose: () => void }) {
  const tr = useT();
  const [pw, setPw] = useState("");
  const [error, setError] = useState<string | null>(null);
  const go = async (e: FormEvent) => {
    e.preventDefault();
    try {
      await vaultApi.deleteKey(pw);
      lock();
      await refreshStatus();
      onClose();
    } catch (err) {
      setError(errText(err, tr("deleteKey.failed")));
    }
  };
  return (
    <Dialog title={tr("key.delete")} onClose={onClose}>
      <form onSubmit={go} className="vlt-form">
        <p>{tr("deleteKey.text")}</p>
        <label className="field">
          <span>{tr("word.password")}</span>
          <input type="password" autoComplete="current-password" value={pw} onChange={(e) => setPw(e.target.value)} />
        </label>
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn danger" disabled={!pw}>
            {tr("deleteKey.button")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

// ---------- Vault ----------

function VaultPanel() {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const toast = useToast();
  const tr = useT();
  const s = v.status!;
  const [confirm, setConfirm] = useState<"enable" | "disable" | null>(null);
  const [progress, setProgress] = useState<(Progress & { direction: "to" | "from" }) | null>(null);
  const [unlock, setUnlock] = useState(false);
  const abort = useRef<AbortController | null>(null);
  useEffect(() => () => abort.current?.abort(), []);

  const run = async (direction: "to" | "from") => {
    if (!vaultState().unlocked) return setUnlock(true);
    abort.current?.abort();
    const ac = new AbortController();
    abort.current = ac;
    setProgress({ done: 0, remaining: direction === "to" ? s.counts.plain : s.counts.vault, failed: 0, direction });
    try {
      const r = await migrate(direction, (p) => setProgress({ ...p, direction }), ac.signal);
      if (!ac.signal.aborted) toast(r.failed ? tr("vault.migrationErrors", { count: r.failed }) : tr("vault.migrationDone"));
    } catch (err) {
      toast(errText(err, tr("vault.migrationStopped")));
    } finally {
      setProgress(null);
      await refreshStatus();
      if (direction === "to") void indexInBackground();
    }
  };

  const enable = async () => {
    await vaultApi.enable();
    await refreshStatus();
    void indexInBackground();
    toast(tr("vault.enabledToast"));
  };
  const disable = async () => {
    await vaultApi.disable();
    await refreshStatus();
    await clearLocalIndex().catch(() => {});
    toast(tr("vault.disabledToast"));
  };

  return (
    <div className="vlt-block">
      <h3>
        <Lock size={18} /> {tr("app.vault")} {s.vault.enabled ? <StatusChip tone="ok">{tr("vault.on")}</StatusChip> : <StatusChip tone="muted">{tr("vault.off")}</StatusChip>}
      </h3>
      <p className="muted">{tr("vault.intro")}</p>
      <p className="adm-hint">
        {tr("vault.counts", { plain: s.counts.plain, vault: s.counts.vault })}
        {v.indexing && tr("vault.indexing", { done: v.indexing.done, total: v.indexing.total })}
      </p>
      {progress ? (
        <div className="vlt-progress" role="status">
          <progress max={progress.done + progress.remaining} value={progress.done} />
          <span>
            {tr(progress.direction === "to" ? "vault.encrypting" : "vault.decrypting", { done: progress.done, remaining: progress.remaining })}
            {progress.failed ? tr("vault.withErrors", { count: progress.failed }) : ""}
          </span>
          <button type="button" className="btn text" onClick={() => abort.current?.abort()}>
            {tr("vault.pause")}
          </button>
        </div>
      ) : (
        <div className="vlt-actions">
          {!s.vault.enabled && s.policy.allow_vault && (
            <button type="button" className="btn primary" disabled={!s.key?.has_recovery} onClick={() => setConfirm("enable")}>
              <ShieldCheck size={16} /> {tr("vault.enable")}
            </button>
          )}
          {!s.policy.allow_vault && !s.vault.enabled && <span className="muted">{tr("vault.notAllowed")}</span>}
          {s.vault.enabled && s.counts.plain > 0 && (
            <button type="button" className="btn outline" onClick={() => void run("to")}>
              <Lock size={16} /> {tr("vault.moveExisting", { count: s.counts.plain })}
            </button>
          )}
          {s.vault.enabled && (
            <button type="button" className="btn outline danger" onClick={() => setConfirm("disable")}>
              {tr("vault.leave")}
            </button>
          )}
          {!s.vault.enabled && s.counts.vault > 0 && (
            <button type="button" className="btn outline" onClick={() => void run("from")}>
              <LockOpen size={16} /> {tr("vault.decryptAll", { count: s.counts.vault })}
            </button>
          )}
        </div>
      )}
      {confirm === "enable" && (
        <ConfirmDialog title={tr("vault.enable")} confirmLabel={tr("vault.enableConfirm")} onConfirm={enable} onClose={() => setConfirm(null)}>
          <ul className="vlt-list">
            <li>{tr("vault.enable1")}</li>
            <li>{tr("vault.enable2")}</li>
            <li>{tr("vault.enable3")}</li>
            <li>{tr("vault.enable4")}</li>
          </ul>
          <p>{tr("vault.enableAfter")}</p>
        </ConfirmDialog>
      )}
      {confirm === "disable" && (
        <ConfirmDialog title={tr("vault.leave")} confirmLabel={tr("vault.leaveConfirm")} danger onConfirm={disable} onClose={() => setConfirm(null)}>
          <p>{tr("vault.leave1")}</p>
          <p>{tr("vault.leave2")}</p>
        </ConfirmDialog>
      )}
      {unlock && <UnlockDialog onClose={() => setUnlock(false)} />}
    </div>
  );
}

// ---------- contact keys ----------

function ContactsPanel() {
  const toast = useToast();
  const tr = useT();
  const [list, setList] = useState<ContactKey[] | null>(null);
  const [importing, setImporting] = useState(false);
  const [verifying, setVerifying] = useState<ContactKey | null>(null);
  const load = () => vaultApi.contacts().then((r) => setList(r.contacts)).catch(() => setList([]));
  useEffect(() => void load(), []);
  const source = { manual: tr("contacts.source.manual"), wkd: "WKD", autocrypt: "Autocrypt", org: tr("contacts.source.org") };
  return (
    <div className="vlt-block">
      <div className="vlt-row">
        <h3>{tr("contacts.title")}</h3>
        <button type="button" className="btn outline" onClick={() => setImporting(true)}>
          <UploadIcon size={16} /> {tr("contacts.import")}
        </button>
      </div>
      <p className="muted">{tr("contacts.intro")}</p>
      {list === null ? (
        <p className="muted">{tr("state.loading")}</p>
      ) : list.length === 0 ? (
        <p className="muted">{tr("contacts.empty")}</p>
      ) : (
        <ul className="vlt-contacts">
          {list.map((c) => (
            <li key={c.email}>
              <div>
                <strong>{c.email}</strong> <span className="muted small">{source[c.source]}</span>{" "}
                {c.verified ? <StatusChip tone="ok">{tr("contacts.verified")}</StatusChip> : <StatusChip tone="muted">{tr("contacts.unverified")}</StatusChip>}
                {c.expires_at && c.expires_at < Date.now() / 1000 && <StatusChip tone="bad">{tr("contacts.expired")}</StatusChip>}
                <div>
                  <code className="vlt-fpr small">{groupFingerprint(c.fingerprint)}</code>
                </div>
              </div>
              <span className="vlt-actions">
                {!c.verified && (
                  <button type="button" className="btn text" onClick={() => setVerifying(c)}>
                    {tr("contacts.verify")}
                  </button>
                )}
                <button
                  type="button"
                  className="btn text danger"
                  onClick={() =>
                    void vaultApi
                      .deleteContact(c.email)
                      .then(() => {
                        forgetKeys(c.email);
                        return load();
                      })
                      .catch((e) => toast(errText(e, tr("contacts.deleteFailed"))))
                  }
                >
                  {tr("action.remove")}
                </button>
              </span>
            </li>
          ))}
        </ul>
      )}
      {importing && <ImportContact onClose={() => setImporting(false)} onSaved={() => void load()} />}
      {verifying && <VerifyContact c={verifying} onClose={() => setVerifying(null)} onSaved={() => void load()} />}
    </div>
  );
}

function ImportContact({ onClose, onSaved }: { onClose: () => void; onSaved: () => void }) {
  const tr = useT();
  const [email, setEmail] = useState("");
  const [armored, setArmored] = useState("");
  const [info, setInfo] = useState<{ fingerprint: string; emails: string[] } | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setInfo(null);
    if (!armored.includes("BEGIN PGP PUBLIC KEY BLOCK")) return;
    readPublic(armored)
      .then((k) => {
        const emails = k.getUserIDs().map((u) => /<([^>]+)>/.exec(u)?.[1] ?? u);
        setInfo({ fingerprint: k.getFingerprint().toUpperCase(), emails });
        if (!email && emails[0]) setEmail(emails[0]);
      })
      .catch(() => setError(tr("import.invalid")));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [armored]);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    try {
      await vaultApi.putContact(email.trim(), armored);
      forgetKeys(email.trim());
      onSaved();
      onClose();
    } catch (err) {
      setError(errText(err, tr("import.failed")));
    }
  };
  const file = async (f: File | undefined) => f && setArmored(await f.text());
  return (
    <Dialog title={tr("import.title")} onClose={onClose} width={600}>
      <form onSubmit={save} className="vlt-form">
        <label className="field">
          <span>{tr("import.armored")}</span>
          <textarea rows={6} value={armored} onChange={(e) => setArmored(e.target.value)} spellCheck={false} placeholder="-----BEGIN PGP PUBLIC KEY BLOCK-----" />
        </label>
        <label className="field">
          <span>{tr("import.file")}</span>
          <input type="file" accept=".asc,.pgp,.gpg,.txt,application/pgp-keys" onChange={(e) => void file(e.target.files?.[0])} />
        </label>
        {info && (
          <p className="muted">
            {tr.rich("import.fingerprint", {
              fpr: groupFingerprint(info.fingerprint),
              emails: info.emails.join(", "),
              code: (chunk) => <code className="vlt-fpr">{chunk}</code>,
            })}
          </p>
        )}
        <label className="field">
          <span>{tr("import.address")}</span>
          <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
        </label>
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={!info || !email.trim()}>
            {tr("import.button")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function VerifyContact({ c, onClose, onSaved }: { c: ContactKey; onClose: () => void; onSaved: () => void }) {
  const tr = useT();
  const [typed, setTyped] = useState("");
  const [error, setError] = useState<string | null>(null);
  const clean = (s: string) => s.toUpperCase().replace(/[^0-9A-F]/g, "");
  const matches = clean(typed) === clean(c.fingerprint);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    try {
      await vaultApi.verifyContact(c.email, true, clean(typed));
      forgetKeys(c.email);
      onSaved();
      onClose();
    } catch (err) {
      setError(errText(err, tr("verify.failed")));
    }
  };
  return (
    <Dialog title={tr("verify.title", { email: c.email })} onClose={onClose} width={560}>
      <form onSubmit={save} className="vlt-form">
        <p>{tr("verify.intro")}</p>
        <p>
          <code className="vlt-fpr">{groupFingerprint(c.fingerprint)}</code>
        </p>
        <label className="field">
          <span>{tr("verify.typed")}</span>
          <input value={typed} onChange={(e) => setTyped(e.target.value)} spellCheck={false} autoComplete="off" aria-invalid={!!typed && !matches} />
        </label>
        {typed && !matches && <p className="form-error">{tr("verify.mismatch")}</p>}
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={!matches}>
            {tr("verify.button")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
