// Configuración → Seguridad → Cifrado: clave OpenPGP, frase de recuperación, Bóveda, migración y claves de contactos.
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

const day = (unix: number | null | undefined) => (unix ? new Date(unix * 1000).toLocaleDateString("es", { day: "numeric", month: "short", year: "numeric" }) : "—");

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
  const v = useVault(user?.id);
  const s = v.status;
  if (!user) return null;
  return (
    <section className="adm-card vlt-card" id="cifrado" aria-labelledby="vlt-title">
      <h2 id="vlt-title">Cifrado</h2>
      <p className="muted adm-lead">
        Tu clave OpenPGP se crea y se abre en este navegador. El servidor solo guarda la clave privada cifrada: sin tu contraseña o tu frase de
        recuperación nadie puede usarla, tampoco un administrador.
      </p>
      {!s ? (
        <p className="muted">Cargando…</p>
      ) : !s.policy.allow_pgp ? (
        <p className="vlt-warn">
          <AlertTriangle size={16} /> La organización no permite claves OpenPGP.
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
          <summary>Qué ve el servidor del correo de la Bóveda</summary>
          <ul>
            <li>Remitente, destinatarios, fecha, tamaño, carpeta, etiquetas, leído/destacado y la conversación a la que pertenece.</li>
            <li>Si tiene adjuntos (no sus nombres) y el resultado SPF/DKIM/DMARC de la entrega.</li>
            <li>No ve el asunto, el texto, los nombres ni el contenido de los adjuntos: van cifrados con tu clave.</li>
            <li>
              El correo que llega de fuera pasa en claro por el servidor un instante, mientras se cifra. Y lo que envías sin el candado de cifrado de extremo a
              extremo también sale en claro (como cualquier correo); solo se cifra la copia de Enviados.
            </li>
          </ul>
        </details>
      )}
    </section>
  );
}

// ---------- alta de la clave ----------

function CreateKey() {
  const { user } = useAuth();
  const toast = useToast();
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
      setError(errText(err, "No se pudo crear la clave"));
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
      toast("Clave creada. Ya puedes activar la Bóveda o cifrar mensajes.");
    } catch (err) {
      setError(errText(err, "No se pudo guardar la clave"));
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
      <p>Con una clave puedes recibir y enviar correo cifrado con OpenPGP (compatible con Thunderbird, GnuPG, Proton y otros) y activar la Bóveda.</p>
      <button type="button" className="btn primary" onClick={() => setOpen(true)}>
        <KeyRound size={16} /> Crear mi clave
      </button>
      {open && (
        <Dialog title="Crear mi clave de cifrado" onClose={close} width={600}>
          {!enrol ? (
            <form onSubmit={generate} className="vlt-form">
              <p className="muted">Se genera en este navegador (Curve25519, caduca en 2 años y se puede renovar). Escribe tu contraseña para protegerla.</p>
              <label className="field">
                <span>Contraseña de RustMail</span>
                <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
              </label>
              {error && <p className="form-error">{error}</p>}
              <div className="adm-form-actions">
                <button className="btn primary" disabled={busy || !password}>
                  {busy ? "Generando…" : "Generar"}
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

// ---------- la clave ----------

function KeyPanel() {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const toast = useToast();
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
      toast(errText(err, "No se pudo completar"));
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
      toast("Caducidad renovada dos años más (misma clave y huella).");
    });

  const savePhrase = () =>
    run(async () => {
      const u = vaultState().unlocked;
      if (!u || !phrase) return;
      await vaultApi.putRecovery(await wrapWithPhrase(u.k, phrase));
      setPhrase(null);
      await refreshStatus();
      toast("Nueva frase guardada. La anterior ya no sirve.");
    });

  return (
    <div className="vlt-block">
      <h3>Tu clave</h3>
      <dl className="vlt-dl">
        <dt>Huella</dt>
        <dd>
          <code className="vlt-fpr">{groupFingerprint(key.fingerprint)}</code>
        </dd>
        <dt>Creada</dt>
        <dd>{day(key.created_at)}</dd>
        <dt>Caduca</dt>
        <dd>
          {key.expires_at ? day(key.expires_at) : "Nunca"} {soon ? <StatusChip tone="warn">Renuévala pronto</StatusChip> : null}
        </dd>
        <dt>Estado</dt>
        <dd>
          {v.unlocked ? <StatusChip tone="ok">Desbloqueada en este navegador</StatusChip> : <StatusChip tone="muted">Bloqueada</StatusChip>}{" "}
          {key.password_stale && <StatusChip tone="warn">Pendiente de recuperar con la frase</StatusChip>}
          {!key.has_recovery && <StatusChip tone="warn">Sin frase de recuperación</StatusChip>}
        </dd>
      </dl>
      <div className="vlt-actions">
        {v.unlocked ? (
          <button type="button" className="btn outline" onClick={lock}>
            <Lock size={16} /> Bloquear
          </button>
        ) : (
          <button type="button" className="btn primary" onClick={() => setUnlock(true)}>
            <LockOpen size={16} /> Desbloquear
          </button>
        )}
        <button type="button" className="btn outline" onClick={() => download(`clave-publica-${user?.email}.asc`, key.public_key)}>
          <Download size={16} /> Exportar clave pública
        </button>
        <button type="button" className="btn outline" disabled={!v.unlocked} onClick={() => setExporting(true)}>
          <Download size={16} /> Exportar clave privada
        </button>
        <button type="button" className="btn outline" disabled={busy || !v.unlocked} onClick={() => void renew()}>
          <RefreshCw size={16} /> Renovar caducidad
        </button>
        <button type="button" className="btn outline" disabled={!v.unlocked} onClick={() => setPhrase(newPhrase())}>
          <KeyRound size={16} /> Nueva frase de recuperación
        </button>
      </div>
      <label className="vlt-check-row">
        <input type="checkbox" checked={v.remembered} disabled={!v.unlocked} onChange={(e) => void setRemember(e.target.checked).catch((err) => toast(errText(err, "No se pudo")))} />
        <span>
          Recordar en este dispositivo
          <small className="muted"> — la clave se guarda en este navegador envuelta con una clave no exportable. Úsalo solo en equipos tuyos.</small>
        </span>
      </label>
      <Options />
      <p className="adm-hint">
        Lo que lee tu correo desde el servidor (API, CLI, MCP) solo ve los metadatos y el mensaje cifrado de la Bóveda: para leerlo hace falta tu clave
        privada (por ejemplo, GnuPG o Thunderbird con la clave exportada).
      </p>
      {!v.status?.vault.enabled && v.status?.counts.vault === 0 && (
        <button type="button" className="btn text danger" onClick={() => setDeleting(true)}>
          <Trash2 size={16} /> Borrar mi clave
        </button>
      )}
      {unlock && <UnlockDialog onClose={() => setUnlock(false)} />}
      {phrase && (
        <Dialog title="Nueva frase de recuperación" onClose={() => setPhrase(null)} width={600}>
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
  const key = v.status!.key!;
  const set = async (o: { publish_wkd?: boolean; attach_key?: boolean }) => {
    try {
      await vaultApi.options(o);
      await refreshStatus();
    } catch (err) {
      toast(errText(err, "No se pudo guardar"));
    }
  };
  return (
    <div className="vlt-options">
      <label className="vlt-check-row">
        <input type="checkbox" checked={key.publish_wkd} onChange={(e) => void set({ publish_wkd: e.target.checked })} />
        <span>
          Publicar mi clave pública (WKD)
          <small className="muted"> — otros programas la encuentran solos a partir de tu dirección.</small>
        </span>
      </label>
      <label className="vlt-check-row">
        <input type="checkbox" checked={key.attach_key} onChange={(e) => void set({ attach_key: e.target.checked })} />
        <span>
          Incluir mi clave pública en lo que envío (cabecera Autocrypt)
          <small className="muted"> — así quien te responde puede cifrar sin buscarla.</small>
        </span>
      </label>
    </div>
  );
}

function ExportPrivate({ onClose }: { onClose: () => void }) {
  const { user } = useAuth();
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
      download(`clave-privada-${user?.email}.asc`, locked.armor());
      onClose();
    } catch (err) {
      setError(errText(err, "No se pudo exportar"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog title="Exportar clave privada" onClose={onClose}>
      <form onSubmit={go} className="vlt-form">
        <p className="vlt-warn">
          <AlertTriangle size={16} /> Quien tenga este archivo y su contraseña puede leer todo tu correo cifrado. Guárdalo en un lugar seguro.
        </p>
        <label className="field">
          <span>Contraseña para el archivo (mínimo 12 caracteres)</span>
          <input type="password" autoComplete="new-password" value={pass} onChange={(e) => setPass(e.target.value)} />
        </label>
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || pass.length < 12}>
            Descargar
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function DeleteKey({ onClose }: { onClose: () => void }) {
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
      setError(errText(err, "No se pudo borrar"));
    }
  };
  return (
    <Dialog title="Borrar mi clave" onClose={onClose}>
      <form onSubmit={go} className="vlt-form">
        <p>Se borra tu clave del servidor y deja de publicarse. Quien te escriba cifrado con ella ya no podrá hacerlo.</p>
        <label className="field">
          <span>Contraseña</span>
          <input type="password" autoComplete="current-password" value={pw} onChange={(e) => setPw(e.target.value)} />
        </label>
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn danger" disabled={!pw}>
            Borrar clave
          </button>
        </div>
      </form>
    </Dialog>
  );
}

// ---------- Bóveda ----------

function VaultPanel() {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const toast = useToast();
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
      if (!ac.signal.aborted) toast(r.failed ? `Terminado con ${r.failed} mensaje(s) sin mover; vuelve a intentarlo.` : "Migración terminada.");
    } catch (err) {
      toast(errText(err, "La migración se detuvo"));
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
    toast("Bóveda activada: el correo nuevo se guarda cifrado con tu clave.");
  };
  const disable = async () => {
    await vaultApi.disable();
    await refreshStatus();
    await clearLocalIndex().catch(() => {});
    toast("Bóveda desactivada. Descifra el correo antiguo para volver a usar la búsqueda y la IA del servidor.");
  };

  return (
    <div className="vlt-block">
      <h3>
        <Lock size={18} /> Bóveda {s.vault.enabled ? <StatusChip tone="ok">Activada</StatusChip> : <StatusChip tone="muted">Desactivada</StatusChip>}
      </h3>
      <p className="muted">
        Con la Bóveda, el correo que te llega se cifra con tu clave nada más llegar y el servidor solo guarda el mensaje cifrado y los datos mínimos para
        entregarlo. A cambio: la búsqueda funciona solo en este navegador (índice local cifrado), la IA no lee tu correo (el asistente sigue con calendario
        y tareas), los filtros solo pueden usar remitente, destinatario, adjuntos y tamaño, y los avisos no muestran asunto ni texto.
      </p>
      <p className="adm-hint">
        Correo en claro: {s.counts.plain} · en la Bóveda: {s.counts.vault}
        {v.indexing && ` · indexando para buscar ${v.indexing.done}/${v.indexing.total}`}
      </p>
      {progress ? (
        <div className="vlt-progress" role="status">
          <progress max={progress.done + progress.remaining} value={progress.done} />
          <span>
            {progress.direction === "to" ? "Cifrando" : "Descifrando"} {progress.done} · quedan {progress.remaining}
            {progress.failed ? ` · ${progress.failed} con error` : ""}
          </span>
          <button type="button" className="btn text" onClick={() => abort.current?.abort()}>
            Pausar
          </button>
        </div>
      ) : (
        <div className="vlt-actions">
          {!s.vault.enabled && s.policy.allow_vault && (
            <button type="button" className="btn primary" disabled={!s.key?.has_recovery} onClick={() => setConfirm("enable")}>
              <ShieldCheck size={16} /> Activar la Bóveda
            </button>
          )}
          {!s.policy.allow_vault && !s.vault.enabled && <span className="muted">La organización no permite la Bóveda.</span>}
          {s.vault.enabled && s.counts.plain > 0 && (
            <button type="button" className="btn outline" onClick={() => void run("to")}>
              <Lock size={16} /> Mover mi correo existente a la Bóveda ({s.counts.plain})
            </button>
          )}
          {s.vault.enabled && (
            <button type="button" className="btn outline danger" onClick={() => setConfirm("disable")}>
              Salir de la Bóveda
            </button>
          )}
          {!s.vault.enabled && s.counts.vault > 0 && (
            <button type="button" className="btn outline" onClick={() => void run("from")}>
              <LockOpen size={16} /> Descifrar el correo de la Bóveda ({s.counts.vault})
            </button>
          )}
        </div>
      )}
      {confirm === "enable" && (
        <ConfirmDialog title="Activar la Bóveda" confirmLabel="Activar" onConfirm={enable} onClose={() => setConfirm(null)}>
          <ul className="vlt-list">
            <li>Si pierdes tu contraseña y tu frase de recuperación, ese correo no se puede recuperar.</li>
            <li>Si un administrador te restablece la contraseña, necesitarás la frase para volver a leerlo.</li>
            <li>Se apagan la clasificación, los resúmenes y la redacción con IA sobre tu correo; la búsqueda pasa a este navegador.</li>
            <li>La API, la CLI y MCP solo verán metadatos y mensajes cifrados.</li>
          </ul>
          <p>Después podrás mover tu correo actual a la Bóveda (se cifra en este navegador, por tandas, y puedes pausarlo).</p>
        </ConfirmDialog>
      )}
      {confirm === "disable" && (
        <ConfirmDialog title="Salir de la Bóveda" confirmLabel="Salir" danger onConfirm={disable} onClose={() => setConfirm(null)}>
          <p>El correo nuevo volverá a guardarse en claro en el servidor (con el cifrado en reposo si está activado).</p>
          <p>El correo ya cifrado sigue cifrado hasta que pulses «Descifrar el correo de la Bóveda»: entonces se descifra en este navegador y se sube en claro.</p>
        </ConfirmDialog>
      )}
      {unlock && <UnlockDialog onClose={() => setUnlock(false)} />}
    </div>
  );
}

// ---------- claves de contactos ----------

function ContactsPanel() {
  const toast = useToast();
  const [list, setList] = useState<ContactKey[] | null>(null);
  const [importing, setImporting] = useState(false);
  const [verifying, setVerifying] = useState<ContactKey | null>(null);
  const load = () => vaultApi.contacts().then((r) => setList(r.contacts)).catch(() => setList([]));
  useEffect(() => void load(), []);
  const source = { manual: "Importada", wkd: "WKD", autocrypt: "Autocrypt", org: "Organización" } as const;
  return (
    <div className="vlt-block">
      <div className="vlt-row">
        <h3>Claves de tus contactos</h3>
        <button type="button" className="btn outline" onClick={() => setImporting(true)}>
          <UploadIcon size={16} /> Importar clave
        </button>
      </div>
      <p className="muted">
        Para cifrar a alguien hace falta su clave pública. RustMail la busca sola (compañeros de la organización, WKD de su dominio, cabecera Autocrypt de sus
        correos firmados). Compara la huella con la persona por otro canal y márcala como verificada.
      </p>
      {list === null ? (
        <p className="muted">Cargando…</p>
      ) : list.length === 0 ? (
        <p className="muted">Todavía no hay claves guardadas.</p>
      ) : (
        <ul className="vlt-contacts">
          {list.map((c) => (
            <li key={c.email}>
              <div>
                <strong>{c.email}</strong> <span className="muted small">{source[c.source]}</span>{" "}
                {c.verified ? <StatusChip tone="ok">Verificada</StatusChip> : <StatusChip tone="muted">Sin verificar</StatusChip>}
                {c.expires_at && c.expires_at < Date.now() / 1000 && <StatusChip tone="bad">Caducada</StatusChip>}
                <div>
                  <code className="vlt-fpr small">{groupFingerprint(c.fingerprint)}</code>
                </div>
              </div>
              <span className="vlt-actions">
                {!c.verified && (
                  <button type="button" className="btn text" onClick={() => setVerifying(c)}>
                    Verificar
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
                      .catch((e) => toast(errText(e, "No se pudo borrar")))
                  }
                >
                  Quitar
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
      .catch(() => setError("No es una clave pública OpenPGP válida"));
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
      setError(errText(err, "No se pudo importar"));
    }
  };
  const file = async (f: File | undefined) => f && setArmored(await f.text());
  return (
    <Dialog title="Importar la clave de un contacto" onClose={onClose} width={600}>
      <form onSubmit={save} className="vlt-form">
        <label className="field">
          <span>Clave pública (armadura ASCII)</span>
          <textarea rows={6} value={armored} onChange={(e) => setArmored(e.target.value)} spellCheck={false} placeholder="-----BEGIN PGP PUBLIC KEY BLOCK-----" />
        </label>
        <label className="field">
          <span>O un archivo .asc</span>
          <input type="file" accept=".asc,.pgp,.gpg,.txt,application/pgp-keys" onChange={(e) => void file(e.target.files?.[0])} />
        </label>
        {info && (
          <p className="muted">
            Huella <code className="vlt-fpr">{groupFingerprint(info.fingerprint)}</code> · {info.emails.join(", ")}
          </p>
        )}
        <label className="field">
          <span>Dirección</span>
          <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
        </label>
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={!info || !email.trim()}>
            Importar
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function VerifyContact({ c, onClose, onSaved }: { c: ContactKey; onClose: () => void; onSaved: () => void }) {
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
      setError(errText(err, "No se pudo verificar"));
    }
  };
  return (
    <Dialog title={`Verificar la clave de ${c.email}`} onClose={onClose} width={560}>
      <form onSubmit={save} className="vlt-form">
        <p>Pide a la persona su huella por teléfono, en persona o por otro canal de confianza y escríbela aquí. Debe coincidir con:</p>
        <p>
          <code className="vlt-fpr">{groupFingerprint(c.fingerprint)}</code>
        </p>
        <label className="field">
          <span>Huella que te ha dado</span>
          <input value={typed} onChange={(e) => setTyped(e.target.value)} spellCheck={false} autoComplete="off" aria-invalid={!!typed && !matches} />
        </label>
        {typed && !matches && <p className="form-error">No coincide. No la marques como verificada.</p>}
        {error && <p className="form-error">{error}</p>}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={!matches}>
            Marcar como verificada
          </button>
        </div>
      </form>
    </Dialog>
  );
}
