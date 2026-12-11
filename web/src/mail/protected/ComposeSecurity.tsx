// Compose: "Expires in…", "Protect with password" and "Create alias" (Hide my email).
// The options live in memory (the password never leaves the browser) and are saved on the server
// right before sending, already encrypted: see beforeSend().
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
import { EXPIRY_CHOICES, LINK_CHOICES, loadAliasSettings, secApi, type AliasSettings, type DurationChoice } from "./secApi";
import { t as tr, useT } from "./protected.i18n";
import "./protected.css";

type Protection = { password: string; hint: string; linkExpiresIn: number; needsPassword?: boolean };

const MIN_PASSWORD = 8;
/** Attachment cap for the protected copy (they're encrypted inside the same blob). */
const MAX_PROTECTED_BYTES = 20 * 1024 * 1024;

function choiceLabel(list: DurationChoice[], s: number): string {
  const c = list.find((x) => x.s === s);
  return c ? tr(c.labelKey) : `${Math.round(s / 3600)} h`;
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
  const t = useT();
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

  // Draft already saved (reopened or "Undo"): restores its options.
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

  // Reply to a message received on a random alias: reply from the alias.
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

  // External recipients (approximate: domains other than mine). The server decides when sending.
  const myDomains = useMemo(() => new Set(identities.map((i) => i.email.split("@")[1]?.toLowerCase()).filter(Boolean)), [identities]);
  const external = [...draft.to, ...draft.cc, ...draft.bcc].filter((a) => !myDomains.has(a.split("@")[1]?.toLowerCase() ?? ""));

  /** Saves the options in the draft (encrypts the protected copy). Throws if something is missing. */
  const beforeSend = async (draftId: string) => {
    if (expiresIn == null && !protection && !serverHad) return;
    if (!protection) {
      await secApi.putDraftSecurity(draftId, { expires_in: expiresIn, protection: null });
      return;
    }
    if (protection.needsPassword || !protection.password) throw new Error(t("compose.retypePassword"));
    const d = getDraft();
    const html = editor.current?.getHtml() ?? d.html;
    const from = identities.find((i) => i.email === (d.from ?? identities.find((x) => x.primary)?.email)) ?? identities[0];
    const total = d.attachments.reduce((n, a) => n + a.size, 0);
    if (total > MAX_PROTECTED_BYTES) throw new Error(t("compose.tooLarge"));
    const attachments = await Promise.all(
      d.attachments.map(async (a) => {
        const r = await fetch(composeApi.uploadUrl(a.id), { credentials: "same-origin" });
        if (!r.ok) throw new Error(t("compose.attachmentRead", { name: a.filename }));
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
        <IconButton label={t("compose.expiresIn")} active={expiresIn != null} onClick={() => setMenu((m) => !m)}>
          <Timer size={18} />
        </IconButton>
        {menu && (
          <div className="cmp-menu" role="menu" aria-label={t("compose.expiryMenu")}>
            <div className="cmp-menu-empty">{t("compose.expiryNote")}</div>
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
                {t("compose.expiresInChoice", { duration: t(c.labelKey) })}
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
              {t("compose.noExpiry")}
            </button>
          </div>
        )}
      </span>
      <IconButton label={t("compose.protect")} active={!!protection} onClick={() => setDialog(true)}>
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
              {t.rich(external.length > 0 && !protection ? "compose.expiresBarExternal" : "compose.expiresBar", {
                duration: choiceLabel(EXPIRY_CHOICES, expiresIn),
                b: (c) => <strong>{c}</strong>,
              })}
            </span>
            <IconButton label={t("compose.removeExpiry")} onClick={() => setExpiresIn(null)}>
              <X size={16} />
            </IconButton>
          </div>
        )}
        {protection && (
          <div className={`prot-bar-row${protection.needsPassword ? " warn" : ""}`}>
            <Lock size={16} aria-hidden="true" />
            <span className="prot-bar-text">
              {t.rich("compose.protectedLink", {
                duration:
                  expiresIn != null && expiresIn < protection.linkExpiresIn
                    ? t("compose.withMessage", { duration: choiceLabel(EXPIRY_CHOICES, expiresIn) })
                    : choiceLabel(LINK_CHOICES, protection.linkExpiresIn),
                b: (c) => <strong>{c}</strong>,
              })}{" "}
              {protection.needsPassword
                ? t("compose.retypeBefore")
                : external.length
                  ? t("compose.externalOnlyLink", { list: external.join(", ") })
                  : t("compose.noExternal")}
            </span>
            <button type="button" className="btn text small" onClick={() => setDialog(true)}>
              {protection.needsPassword ? t("compose.typePassword") : t("compose.change")}
            </button>
            <IconButton label={t("compose.removeProtection")} onClick={() => setProtection(null)}>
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
      <button type="button" className="btn text small prot-alias-btn" onClick={() => setAliasDialog(true)} title={t("compose.aliasTitle")}>
        <EyeOff size={14} /> {t("compose.createAlias")}
      </button>
      {aliasDialog && (
        <CreateAliasDialog
          onClose={() => setAliasDialog(false)}
          onCreated={async (address) => {
            await refreshComposeData();
            set({ from: address });
            setAliasDialog(false);
            toast(t("compose.aliasCreatedFrom", { address }));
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
  const t = useT();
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
      title={t("protect.title")}
      onClose={onClose}
      width={460}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={!ok} onClick={() => onSave({ password, hint, linkExpiresIn: link })}>
            {t("protect.submit")}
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
          {t("protect.explain")}
          {external.length > 0 && (
            <>
              {" "}
              {t.rich("protect.externalNow", { list: external.join(", "), b: (c) => <strong>{c}</strong> })}
            </>
          )}
        </p>
        <label className="field">
          <span>{t("protect.password", { min: MIN_PASSWORD })}</span>
          <input
            type={show ? "text" : "password"}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="new-password"
            aria-invalid={tooShort}
          />
        </label>
        <label className="field">
          <span>{t("protect.repeat")}</span>
          <input type={show ? "text" : "password"} value={confirm} onChange={(e) => setConfirm(e.target.value)} autoComplete="new-password" aria-invalid={mismatch} />
        </label>
        <label className="prot-check">
          <input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} /> {t("protect.show")}
        </label>
        <label className="field">
          <span>{t("protect.hint")}</span>
          <input value={hint} maxLength={200} onChange={(e) => setHint(e.target.value)} />
        </label>
        <label className="field">
          <span>{t("protect.linkExpires")}</span>
          <select value={link} onChange={(e) => setLink(Number(e.target.value))}>
            {LINK_CHOICES.map((c) => (
              <option key={c.s} value={c.s}>
                {t(c.labelKey)}
              </option>
            ))}
          </select>
        </label>
        {(tooShort || mismatch || hintLeaks) && (
          <p className="form-error" role="alert">
            {tooShort ? t("protect.tooShort", { min: MIN_PASSWORD }) : mismatch ? t("protect.mismatch") : t("protect.hintLeaks")}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

export function CreateAliasDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (address: string) => void | Promise<void> }) {
  const t = useT();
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
      setErr(e instanceof Error ? e.message : t("alias.createFailed"));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("alias.dialogTitle")}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void create()}>
            {busy ? t("alias.creating") : t("alias.create")}
          </button>
        </>
      }
    >
      <p className="muted small prot-explain">
        {t.rich("alias.dialogExplain", { mono: (c) => <span className="prot-mono">{c}</span> })}
      </p>
      <label className="field">
        <span>{t("alias.note")}</span>
        <input value={note} maxLength={200} placeholder={t("alias.notePlaceholder")} onChange={(e) => setNote(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void create()} />
      </label>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </Dialog>
  );
}
