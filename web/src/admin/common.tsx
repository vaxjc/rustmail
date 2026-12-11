// Pieces shared by the Admin and My account pages.
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { AlertTriangle, Check, Copy, MoreVertical, RefreshCw } from "lucide-react";
import { useToast } from "../lib/toast";
import { Dialog, IconButton, Spinner } from "../lib/ui";
import { t as tr, useT } from "./common.i18n";

/** Message of an error (server messages are shown as they come); `fallback` defaults to a generic one. */
export function errMsg(e: unknown, fallback?: string): string {
  return e instanceof Error && e.message ? e.message : (fallback ?? tr("error.generic"));
}

/** Loads API data with loading and error states. `reload` fetches again without clearing what's there. */
export function useApi<T>(fn: () => Promise<T>, deps: unknown[] = []) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const seq = useRef(0);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const run = useCallback(fn, deps);
  const reload = useCallback(async () => {
    const n = ++seq.current;
    setLoading(true);
    try {
      const r = await run();
      if (n === seq.current) {
        setData(r);
        setError(null);
      }
    } catch (e) {
      if (n === seq.current) setError(errMsg(e, tr("error.load")));
    } finally {
      if (n === seq.current) setLoading(false);
    }
  }, [run]);
  useEffect(() => {
    void reload();
  }, [reload]);
  return { data, setData, error, loading, reload };
}

/** Tab title: "<page> · <module> · RustMail", or "<page> · RustMail" with a null `module`
 *  (pages that belong to no module: the account, Developers). Without `module`: Admin.
 *  Pass already translated text (`t("…")`); the title updates when the language changes. */
export function usePageTitle(title: string, module?: string | null) {
  const t = useT();
  const mod = module === undefined ? t("app.admin") : module;
  useEffect(() => {
    document.title = mod ? t("title.withModule", { title, module: mod }) : t("title.plain", { title });
  }, [title, mod, t]);
}

export function PageHead({ title, subtitle, actions }: { title: string; subtitle?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="adm-head">
      <div className="adm-head-text">
        <h1>{title}</h1>
        {subtitle && <p className="muted">{subtitle}</p>}
      </div>
      {actions && <div className="adm-head-actions">{actions}</div>}
    </div>
  );
}

export function RefreshButton({ onClick, loading }: { onClick: () => void; loading?: boolean }) {
  const t = useT();
  return (
    <button type="button" className="btn outline" onClick={onClick} disabled={loading}>
      <RefreshCw size={16} className={loading ? "adm-spin" : undefined} /> {t("action.refresh")}
    </button>
  );
}

export function Loading({ text }: { text?: string }) {
  const t = useT();
  return (
    <div className="adm-state">
      <Spinner />
      <span className="muted">{text ?? t("state.loading")}</span>
    </div>
  );
}

export function ErrorBox({ error, onRetry }: { error: string; onRetry?: () => void }) {
  const t = useT();
  return (
    <div className="adm-banner danger" role="alert">
      <AlertTriangle size={18} />
      <span className="grow">{error}</span>
      {onRetry && (
        <button type="button" className="btn outline small" onClick={onRetry}>
          {t("action.retry")}
        </button>
      )}
    </div>
  );
}

export function EmptyState({ icon, title, children }: { icon?: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="adm-empty">
      {icon && <div className="adm-empty-icon">{icon}</div>}
      <strong>{title}</strong>
      {children && <div className="muted">{children}</div>}
    </div>
  );
}

export type ChipTone = "ok" | "bad" | "warn" | "muted" | "info";
export function StatusChip({ tone, children }: { tone: ChipTone; children: ReactNode }) {
  return <span className={`adm-chip ${tone}`}>{children}</span>;
}

export function CopyButton({ text, label }: { text: string; label?: string }) {
  const t = useT();
  const toast = useToast();
  const [done, setDone] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setDone(true);
      window.setTimeout(() => setDone(false), 1500);
    } catch {
      toast(t("error.copy"));
    }
  };
  return (
    <IconButton label={label ?? t("action.copy")} onClick={() => void copy()} className={done ? "ok" : undefined}>
      {done ? <Check size={18} /> : <Copy size={18} />}
    </IconButton>
  );
}

/**
 * Generic confirmation. With `requireText`, the button only enables once that exact text is typed.
 * If `onConfirm` throws an error, it is shown inside the dialog.
 */
export function ConfirmDialog({
  title,
  children,
  confirmLabel,
  danger,
  requireText,
  onConfirm,
  onClose,
}: {
  title: string;
  children: ReactNode;
  confirmLabel: string;
  danger?: boolean;
  requireText?: string;
  onConfirm: () => Promise<void>;
  onClose: () => void;
}) {
  const t = useT();
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ok = !requireText || typed.trim().toLowerCase() === requireText.toLowerCase();
  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      await onConfirm();
      onClose();
    } catch (e) {
      setError(errMsg(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={title}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className={`btn primary${danger ? " adm-danger" : ""}`} disabled={!ok || busy} onClick={() => void run()}>
            {busy ? t("state.oneMoment") : confirmLabel}
          </button>
        </>
      }
    >
      <div className="adm-confirm">{children}</div>
      {requireText && (
        <label className="field">
          <span>{t.rich("confirm.typeToConfirm", { text: requireText, b: (c) => <strong className="adm-mono">{c}</strong> })}</span>
          <input value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" autoCapitalize="none" spellCheck={false} />
        </label>
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}

/** Address with local part + domain picker. */
export function AddressInput({
  local,
  domain,
  domains,
  onLocal,
  onDomain,
  label,
  autoFocus,
}: {
  local: string;
  domain: string;
  domains: string[];
  onLocal: (v: string) => void;
  onDomain: (v: string) => void;
  label: string;
  autoFocus?: boolean;
}) {
  const t = useT();
  const id = useId();
  return (
    <div className="field">
      <span id={id}>{label}</span>
      <div className="adm-address" role="group" aria-labelledby={id}>
        <input
          aria-label={t("address.localLabel")}
          value={local}
          onChange={(e) => onLocal(e.target.value.replace(/\s|@/g, "").toLowerCase())}
          autoCapitalize="none"
          autoComplete="off"
          spellCheck={false}
          autoFocus={autoFocus}
          placeholder={t("address.localPlaceholder")}
        />
        <span className="adm-at">@</span>
        <select aria-label={t("address.domain")} value={domain} onChange={(e) => onDomain(e.target.value)}>
          {domains.map((d) => (
            <option key={d} value={d}>
              {d}
            </option>
          ))}
        </select>
      </div>
    </div>
  );
}

export const LOCAL_PART_RE = /^[a-z0-9](?:[a-z0-9._+-]*[a-z0-9])?$/i;

const DOMAIN_RE = /^(?=.{3,253}$)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+(?:[a-z]{2,63}|xn--[a-z0-9-]{1,59})$/;
export function isDomain(s: string): boolean {
  return DOMAIN_RE.test(s.trim().toLowerCase());
}

/** Strong random password (without easily confused characters: 0/O, 1/l/I). */
export function generatePassword(length = 18): string {
  const chars = "abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789-_.!@#%+";
  const out: string[] = [];
  const buf = new Uint32Array(1);
  while (out.length < length) {
    crypto.getRandomValues(buf);
    // Rejection sampling to avoid modulo bias.
    if (buf[0] >= Math.floor(0x100000000 / chars.length) * chars.length) continue;
    out.push(chars[buf[0] % chars.length]);
  }
  return out.join("");
}

/** Password field with a "Generate" button: shows the generated one in clear so it can be copied. */
export function PasswordGenField({
  value,
  onChange,
  label,
  autoFocus,
}: {
  value: string;
  onChange: (v: string) => void;
  label: string;
  autoFocus?: boolean;
}) {
  const t = useT();
  const [visible, setVisible] = useState(false);
  const id = useId();
  return (
    <div className="field">
      <span id={id}>{label}</span>
      <div className="adm-inline">
        <input
          aria-labelledby={id}
          type={visible ? "text" : "password"}
          value={value}
          onChange={(e) => {
            onChange(e.target.value);
          }}
          autoComplete="new-password"
          spellCheck={false}
          autoFocus={autoFocus}
          minLength={8}
          className="grow adm-mono-input"
        />
        <button
          type="button"
          className="btn outline"
          onClick={() => {
            onChange(generatePassword());
            setVisible(true);
          }}
        >
          {t("password.generate")}
        </button>
        {value && <CopyButton text={value} label={t("password.copy")} />}
      </div>
      <label className="adm-check small">
        <input type="checkbox" checked={visible} onChange={(e) => setVisible(e.target.checked)} /> {t("password.show")}
      </label>
      {value && value.length < 8 && <span className="adm-hint danger">{t("error.minPassword")}</span>}
    </div>
  );
}

export type MenuAction = { label: string; icon?: ReactNode; onSelect: () => void; disabled?: boolean; danger?: boolean; title?: string };

/** Per-row actions menu. Rendered in a portal with fixed position so scrolling tables don't clip it. */
export function ActionMenu({ label, actions }: { label: string; actions: MenuAction[] }) {
  const [open, setOpen] = useState(false);
  const btnRef = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ top: number; left: number } | null>(null);

  const close = useCallback((focusBack = true) => {
    setOpen(false);
    if (focusBack) btnRef.current?.querySelector("button")?.focus();
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    const b = btnRef.current?.getBoundingClientRect();
    const m = menuRef.current;
    if (!b || !m) return;
    const w = m.offsetWidth;
    const h = m.offsetHeight;
    let left = b.right - w;
    left = Math.max(8, Math.min(left, window.innerWidth - w - 8));
    let top = b.bottom + 4;
    if (top + h > window.innerHeight - 8) top = Math.max(8, b.top - h - 4);
    setPos({ top, left });
    m.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node) && !btnRef.current?.contains(e.target as Node)) close(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const items = Array.from(menuRef.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? []);
        const i = items.indexOf(document.activeElement as HTMLButtonElement);
        const next = e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
        items[next]?.focus();
      }
    };
    const onScroll = () => close(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", onScroll);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", onScroll);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [open, close]);

  return (
    <div ref={btnRef} className="adm-menu-anchor">
      <IconButton label={label} onClick={() => setOpen((o) => !o)} active={open}>
        <MoreVertical size={18} />
      </IconButton>
      {open &&
        createPortal(
          <div
            ref={menuRef}
            className="popover menu adm-menu"
            role="menu"
            aria-label={label}
            style={{ position: "fixed", top: pos?.top ?? -9999, left: pos?.left ?? -9999, right: "auto" }}
          >
            {actions.map((a) => (
              <button
                key={a.label}
                type="button"
                role="menuitem"
                className={`menu-item${a.danger ? " danger-text" : ""}`}
                disabled={a.disabled}
                title={a.title}
                onClick={() => {
                  close();
                  a.onSelect();
                }}
              >
                {a.icon}
                {a.label}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </div>
  );
}

/** Long value (DNS record, secret) in monospace with a copy button. */
export function CodeValue({ value, copyLabel }: { value: string; copyLabel: string }) {
  return (
    <div className="adm-code">
      <code>{value}</code>
      <CopyButton text={value} label={copyLabel} />
    </div>
  );
}
