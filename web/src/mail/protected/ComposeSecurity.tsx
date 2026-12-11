// Redactar: «Caduca en…», «Proteger con contraseña» y «Crear alias» (Ocultar mi correo).
// Las opciones viven en memoria (la contraseña nunca sale del navegador) y se guardan en el servidor
// justo antes de enviar, ya cifradas: ver beforeSend().
import { useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { EyeOff, Lock, Timer, X } from "lucide-react";
import { composeApi, type Identity } from "../../api";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton } from "../../lib/ui";
import { htmlToText } from "../compose/html";
import { refreshComposeData } from "../compose/store";
import type { Draft } from "../compose/useDraftSync";
import type { RichEditorHandle } from "../compose/RichEditor";
import { protect, toB64, type ProtectedPayload } from "./crypto";
import { EXPIRY_CHOICES, LINK_CHOICES, loadAliasSettings, secApi, type AliasSettings } from "./secApi";
import "./protected.css";

type Protection = { password: string; hint: string; linkExpiresIn: number; needsPassword?: boolean };

const MIN_PASSWORD = 8;
/** Tope de adjuntos para la copia protegida (van cifrados dentro del mismo blob). */
const MAX_PROTECTED_BYTES = 20 * 1024 * 1024;

function choiceLabel(list: { s: number; label: string }[], s: number): string {
  return list.find((c) => c.s === s)?.label ?? `${Math.round(s / 3600)} h`;
}

export function useComposeSecurity({
  draft,
  getDraft,
  set,
  identities,
  editor,
}: {
  draft: Draft;
  getDraft: () => Draft;
  set: (patch: Partial<Draft>) => void;
  identities: Identity[];
  editor: RefObject<RichEditorHandle | null>;
}) {
  const toast = useToast();
  const [expiresIn, setExpiresIn] = useState<number | null>(null);
  const [protection, setProtection] = useState<Protection | null>(null);
  const [serverHad, setServerHad] = useState(false);
  const [menu, setMenu] = useState(false);
  const [dialog, setDialog] = useState(false);
  const [aliasDialog, setAliasDialog] = useState(false);
  const [aliases, setAliases] = useState<AliasSettings | null>(null);
  const loadedFor = useRef<string | null>(null);
  const menuRef = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    void loadAliasSettings().then(setAliases);
  }, []);

  // Borrador ya guardado (reabierto o «Deshacer»): recupera sus opciones.
  useEffect(() => {
    const id = draft.id;
    if (!id || loadedFor.current === id) return;
    loadedFor.current = id;
    secApi
      .draftSecurity(id)
      .then((s) => {
        if (s.expires_in == null && !s.protected) return;
        setServerHad(true);
        setExpiresIn((x) => x ?? s.expires_in);
        if (s.protected) setProtection((p) => p ?? { password: "", hint: s.hint ?? "", linkExpiresIn: s.link_expires_in ?? 7 * 86400, needsPassword: true });
      })
      .catch(() => {});
  }, [draft.id]);

  // Respuesta a un mensaje recibido en un alias aleatorio: se responde desde el alias.
  const aliasChecked = useRef(false);
  useEffect(() => {
    if (aliasChecked.current || !draft.replyToMessageId || draft.id || draft.from) return;
    aliasChecked.current = true;
    secApi
      .aliasForMessage(draft.replyToMessageId)
      .then((r) => {
        if (r.alias?.enabled && !r.alias.deleted && !getDraft().from) set({ from: r.alias.address });
      })
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft.replyToMessageId]);

  useEffect(() => {
    if (!menu) return;
    const onDown = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setMenu(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [menu]);

  // Destinatarios externos (aproximado: dominios distintos de los míos). El servidor decide al enviar.
  const myDomains = useMemo(() => new Set(identities.map((i) => i.email.split("@")[1]?.toLowerCase()).filter(Boolean)), [identities]);
  const external = [...draft.to, ...draft.cc, ...draft.bcc].filter((a) => !myDomains.has(a.split("@")[1]?.toLowerCase() ?? ""));

  /** Guarda las opciones en el borrador (cifra la copia protegida). Lanza si falta algo. */
  const beforeSend = async (draftId: string) => {
    if (expiresIn == null && !protection && !serverHad) return;
    if (!protection) {
      await secApi.putDraftSecurity(draftId, { expires_in: expiresIn, protection: null });
      return;
    }
    if (protection.needsPassword || !protection.password) throw new Error("vuelve a escribir la contraseña de protección (🔒)");
    const d = getDraft();
    const html = editor.current?.getHtml() ?? d.html;
    const from = identities.find((i) => i.email === (d.from ?? identities.find((x) => x.primary)?.email)) ?? identities[0];
    const total = d.attachments.reduce((n, a) => n + a.size, 0);
    if (total > MAX_PROTECTED_BYTES) throw new Error("los adjuntos superan 20 MB: demasiado para un mensaje protegido");
    const attachments = await Promise.all(
      d.attachments.map(async (a) => {
        const r = await fetch(composeApi.uploadUrl(a.id), { credentials: "same-origin" });
        if (!r.ok) throw new Error(`no se pudo leer el adjunto «${a.filename}»`);
        return { filename: a.filename, content_type: a.content_type, size: a.size, data: toB64(await r.arrayBuffer()) };
      }),
    );
    const payload: ProtectedPayload = {
      v: 1,
      subject: d.subject,
      html,
      text: htmlToText(html),
      from: { name: from?.hidden ? null : (from?.name ?? null), email: from?.email ?? "" },
      sent_at: Math.floor(Date.now() / 1000),
      attachments,
    };
    const p = await protect(protection.password, payload);
    await secApi.putDraftSecurity(draftId, {
      expires_in: expiresIn,
      protection: { ...p, hint: protection.hint.trim() || null, expires_in: protection.linkExpiresIn },
    });
  };

  const button: ReactNode = (
    <>
      <span className="cmp-pop prot-pop" ref={menuRef}>
        <IconButton label="Caduca en…" active={expiresIn != null} onClick={() => setMenu((m) => !m)}>
          <Timer size={18} />
        </IconButton>
        {menu && (
          <div className="cmp-menu" role="menu" aria-label="Caducidad del mensaje">
            <div className="cmp-menu-empty">El mensaje se borra de los buzones de RustMail al caducar.</div>
            {EXPIRY_CHOICES.map((c) => (
              <button
                key={c.s}
                type="button"
                role="menuitemradio"
                aria-checked={expiresIn === c.s}
                className="menu-item"
                onClick={() => {
                  setExpiresIn(c.s);
                  setMenu(false);
                }}
              >
                <span className="cmp-check">{expiresIn === c.s ? "✓" : ""}</span>
                Caduca en {c.label}
              </button>
            ))}
            <div className="cmp-menu-sep" />
            <button
              type="button"
              role="menuitemradio"
              aria-checked={expiresIn == null}
              className="menu-item"
              onClick={() => {
                setExpiresIn(null);
                setMenu(false);
              }}
            >
              <span className="cmp-check">{expiresIn == null ? "✓" : ""}</span>
              Sin caducidad
            </button>
          </div>
        )}
      </span>
      <IconButton label="Proteger con contraseña" active={!!protection} onClick={() => setDialog(true)}>
        <Lock size={18} />
      </IconButton>
    </>
  );

  const panel: ReactNode =
    expiresIn != null || protection ? (
      <div className="prot-bar" aria-live="polite">
        {expiresIn != null && (
          <div className="prot-bar-row">
            <Timer size={16} aria-hidden="true" />
            <span className="prot-bar-text">
              <strong>Caduca en {choiceLabel(EXPIRY_CHOICES, expiresIn)}.</strong> Se borra de los buzones de RustMail (tuyo y de los destinatarios internos).
              {external.length > 0 && !protection && " A los destinatarios externos solo se les puede borrar si el mensaje va protegido con contraseña."}
            </span>
            <IconButton label="Quitar caducidad" onClick={() => setExpiresIn(null)}>
              <X size={16} />
            </IconButton>
          </div>
        )}
        {protection && (
          <div className={`prot-bar-row${protection.needsPassword ? " warn" : ""}`}>
            <Lock size={16} aria-hidden="true" />
            <span className="prot-bar-text">
              <strong>Protegido con contraseña</strong> · el enlace caduca en{" "}
              {expiresIn != null && expiresIn < protection.linkExpiresIn ? `${choiceLabel(EXPIRY_CHOICES, expiresIn)}, con el mensaje` : choiceLabel(LINK_CHOICES, protection.linkExpiresIn)}.{" "}
              {protection.needsPassword
                ? "Vuelve a escribir la contraseña antes de enviar."
                : external.length
                  ? `Los destinatarios externos (${external.join(", ")}) recibirán solo un enlace; los internos, el correo normal.`
                  : "Ahora mismo no hay destinatarios externos: se enviará como un correo normal."}
            </span>
            <button type="button" className="btn text small" onClick={() => setDialog(true)}>
              {protection.needsPassword ? "Escribir contraseña" : "Cambiar"}
            </button>
            <IconButton label="Quitar protección" onClick={() => setProtection(null)}>
              <X size={16} />
            </IconButton>
          </div>
        )}
        {dialog && <ProtectDialog initial={protection} external={external} onClose={() => setDialog(false)} onSave={(p) => (setProtection(p), setDialog(false))} />}
      </div>
    ) : dialog ? (
      <ProtectDialog initial={null} external={external} onClose={() => setDialog(false)} onSave={(p) => (setProtection(p), setDialog(false))} />
    ) : null;

  const aliasesOn = !!aliases?.enabled;
  const aliasButton: ReactNode = aliasesOn ? (
    <>
      <button type="button" className="btn text small prot-alias-btn" onClick={() => setAliasDialog(true)} title="Crear una dirección aleatoria que reenvía a tu buzón">
        <EyeOff size={14} /> Crear alias
      </button>
      {aliasDialog && (
        <CreateAliasDialog
          onClose={() => setAliasDialog(false)}
          onCreated={async (address) => {
            await refreshComposeData();
            set({ from: address });
            setAliasDialog(false);
            toast(`Alias ${address} creado. Se enviará desde él.`);
          }}
        />
      )}
    </>
  ) : null;

  return { button, panel, beforeSend, aliasesOn, aliasButton };
}

function ProtectDialog({
  initial,
  external,
  onClose,
  onSave,
}: {
  initial: Protection | null;
  external: string[];
  onClose: () => void;
  onSave: (p: Protection) => void;
}) {
  const [password, setPassword] = useState(initial?.needsPassword ? "" : (initial?.password ?? ""));
  const [confirm, setConfirm] = useState(initial?.needsPassword ? "" : (initial?.password ?? ""));
  const [hint, setHint] = useState(initial?.hint ?? "");
  const [link, setLink] = useState(initial?.linkExpiresIn ?? 7 * 86400);
  const [show, setShow] = useState(false);
  const tooShort = password.length > 0 && password.length < MIN_PASSWORD;
  const mismatch = confirm.length > 0 && confirm !== password;
  const hintLeaks = !!hint && !!password && hint.toLowerCase().includes(password.toLowerCase());
  const ok = password.length >= MIN_PASSWORD && confirm === password && !hintLeaks;
  return (
    <Dialog
      title="Proteger con contraseña"
      onClose={onClose}
      width={460}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={!ok} onClick={() => onSave({ password, hint, linkExpiresIn: link })}>
            Proteger
          </button>
        </>
      }
    >
      <form
        className="prot-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (ok) onSave({ password, hint, linkExpiresIn: link });
        }}
      >
        <p className="muted small prot-explain">
          Los destinatarios de fuera de RustMail recibirán un aviso con un enlace, sin el contenido. Lo abrirán con esta contraseña, que debes darles por otro
          medio. El mensaje se cifra en tu navegador: RustMail no conoce la contraseña.
          {external.length > 0 && (
            <>
              {" "}
              Externos ahora: <strong>{external.join(", ")}</strong>.
            </>
          )}
        </p>
        <label className="field">
          <span>Contraseña (mínimo {MIN_PASSWORD} caracteres)</span>
          <input
            type={show ? "text" : "password"}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="new-password"
            aria-invalid={tooShort}
          />
        </label>
        <label className="field">
          <span>Repite la contraseña</span>
          <input type={show ? "text" : "password"} value={confirm} onChange={(e) => setConfirm(e.target.value)} autoComplete="new-password" aria-invalid={mismatch} />
        </label>
        <label className="prot-check">
          <input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} /> Mostrar la contraseña
        </label>
        <label className="field">
          <span>Pista (opcional; la verán los destinatarios)</span>
          <input value={hint} maxLength={200} onChange={(e) => setHint(e.target.value)} />
        </label>
        <label className="field">
          <span>El enlace caduca en</span>
          <select value={link} onChange={(e) => setLink(Number(e.target.value))}>
            {LINK_CHOICES.map((c) => (
              <option key={c.s} value={c.s}>
                {c.label}
              </option>
            ))}
          </select>
        </label>
        {(tooShort || mismatch || hintLeaks) && (
          <p className="form-error" role="alert">
            {tooShort ? `La contraseña debe tener al menos ${MIN_PASSWORD} caracteres.` : mismatch ? "Las contraseñas no coinciden." : "La pista no puede contener la contraseña."}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

export function CreateAliasDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (address: string) => void | Promise<void> }) {
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const create = async () => {
    setBusy(true);
    setErr(null);
    try {
      const r = await secApi.createAlias(note.trim());
      await onCreated(r.alias.address);
    } catch (e) {
      setErr(e instanceof Error ? e.message : "No se pudo crear el alias");
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Ocultar mi correo"
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void create()}>
            {busy ? "Creando…" : "Crear alias"}
          </button>
        </>
      }
    >
      <p className="muted small prot-explain">
        Se crea una dirección aleatoria (por ejemplo, <span className="prot-mono">nube.parque.42@…</span>) que entrega en tu buzón. Puedes desactivarla cuando
        quieras desde Configuración → Alias.
      </p>
      <label className="field">
        <span>Nota (para recordar dónde la usas)</span>
        <input value={note} maxLength={200} placeholder="p. ej., tienda online" onChange={(e) => setNote(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void create()} />
      </label>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </Dialog>
  );
}
