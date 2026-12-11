// Privacy in the mail viewer: tracker shield, blocked remote images, sender
// warnings and confirmation before opening suspicious links.
import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { AlertOctagon, AlertTriangle, ChevronDown, ImageOff, Info, Reply, ShieldAlert, ShieldCheck, UserPlus } from "lucide-react";
import { useAuth } from "../../lib/auth";
import { useToast } from "../../lib/toast";
import { Dialog } from "../../lib/ui";
import { checkLink, type LinkCheck } from "./links";
import { privacyApi, type PrivacyReport, type PrivateMessage } from "./privacyApi";
import { useT } from "./privacy.i18n";
import "./privacy.css";

// ---------- Sender warnings ----------

const REASON_KEYS = {
  homoglyph: "reason.homoglyph",
  other_suffix: "reason.other_suffix",
  typo: "reason.typo",
  embedded: "reason.embedded",
} as const;

export function SenderWarnings({ m }: { m: PrivateMessage }) {
  const t = useT();
  const s = m.sender;
  const b = (c: ReactNode) => <strong>{c}</strong>;
  const items: { tone: "danger" | "warn" | "info"; icon: ReactNode; text: ReactNode }[] = [];
  const email = <strong>{m.from.email}</strong>;
  if (s?.spoofed_org) {
    items.push({
      tone: "danger",
      icon: <AlertOctagon size={18} />,
      text: t.rich("warn.spoofed", { email, b }),
    });
  } else if (s ? s.auth === "fail" : m.dmarc === "fail") {
    items.push({
      tone: "danger",
      icon: <AlertTriangle size={18} />,
      text: t.rich("warn.authFail", { email }),
    });
  }
  if (s?.lookalike) {
    items.push({
      tone: "warn",
      icon: <ShieldAlert size={18} />,
      text: t.rich(s.lookalike.org ? "warn.lookalikeOrg" : "warn.lookalikeContact", {
        domain: s.lookalike.domain,
        target: s.lookalike.target,
        reason: t(REASON_KEYS[s.lookalike.reason] ?? "reason.other"),
        b,
      }),
    });
  }
  if (s?.display_name) {
    const d = s.display_name;
    const key = d.kind === "address" ? "warn.displayAddress" : d.kind === "org" ? "warn.displayOrg" : "warn.displayBrand";
    items.push({
      tone: "warn",
      icon: <ShieldAlert size={18} />,
      text: t.rich(key, { name: d.name, claims: d.claims, email, b }),
    });
  }
  if (s?.punycode && !s.lookalike) {
    items.push({
      tone: "warn",
      icon: <ShieldAlert size={18} />,
      text: t.rich("warn.punycode", { unicode: s.punycode.unicode, ascii: s.punycode.ascii, b }),
    });
  }
  if (s?.reply_to) {
    items.push({
      tone: "info",
      icon: <Reply size={18} />,
      text: t.rich("warn.replyTo", { address: s.reply_to.address, b }),
    });
  }
  if (s?.first_time) {
    items.push({ tone: "info", icon: <UserPlus size={18} />, text: t("warn.firstTime") });
  }
  if (!items.length) return null;
  return (
    <div className="pv-warnings">
      {items.map((it, i) => (
        <div key={i} className={`pv-warn ${it.tone}`} role={it.tone === "info" ? "note" : "alert"}>
          <span className="pv-warn-icon" aria-hidden="true">
            {it.icon}
          </span>
          <span>{it.text}</span>
        </div>
      ))}
    </div>
  );
}

// ---------- Shield and images ----------

function Shield({ p }: { p: PrivacyReport }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const id = useId();
  const loaded = p.remote_images > 0 && !p.images_blocked;
  if (!p.trackers && !p.links_cleaned && !loaded) return null;
  const title = p.trackers ? t("shield.blocked", { count: p.trackers }) : t("shield.active");
  return (
    <div className={`pv-shield${open ? " open" : ""}`}>
      <button type="button" className="pv-shield-btn" aria-expanded={open} aria-controls={id} onClick={() => setOpen((o) => !o)}>
        <ShieldCheck size={16} aria-hidden="true" />
        <span>{title}</span>
        <ChevronDown size={16} className="pv-chevron" aria-hidden="true" />
      </button>
      {open && (
        <div id={id} className="pv-shield-details">
          {p.trackers > 0 && (
            <p>
              {p.tracker_domains.length > 0
                ? t.rich("shield.trackersFrom", { list: p.tracker_domains.join(", "), domains: (c) => <span className="pv-domains">{c}</span> })
                : t("shield.trackers")}
            </p>
          )}
          {p.links_cleaned > 0 && (
            <p>{t("shield.links", { count: p.links_cleaned })}</p>
          )}
          {loaded && (
            <p>{t("shield.images", { count: p.remote_images })}</p>
          )}
          <p>
            <Link to="/mail/settings/privacidad">{t("shield.settings")}</Link>
          </p>
        </div>
      )}
    </div>
  );
}

/** HTML body with its privacy report. `render` renders the HTML (the viewer's iframe). */
export function PrivacyBody({ m, render }: { m: PrivateMessage; render: (html: string) => ReactNode }) {
  const toast = useToast();
  const t = useT();
  const [over, setOver] = useState<{ html: string; privacy: PrivacyReport | null } | null>(null);
  const [busy, setBusy] = useState(false);
  const p = over?.privacy ?? m.privacy ?? null;
  const html = over?.html ?? m.html_body ?? "";

  const load = async (always: boolean) => {
    setBusy(true);
    try {
      if (always) await privacyApi.allowSender(m.from.email);
      const r = await privacyApi.body(m.id, true);
      setOver({ html: r.html_body ?? "", privacy: r.privacy });
      if (always) toast(t("images.alwaysToast", { email: m.from.email }));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("images.loadFailed"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {p && <Shield p={p} />}
      {p?.images_blocked && (
        <div className="pv-images" role="note">
          <ImageOff size={16} aria-hidden="true" />
          <span className="pv-images-text">
            {p.can_show ? t("images.blocked", { count: p.remote_images }) : t("images.off")}
          </span>
          <span className="pv-images-actions">
            {p.can_show && (
              <button type="button" className="btn text small" disabled={busy} onClick={() => void load(false)}>
                {t("images.show")}
              </button>
            )}
            <button type="button" className="btn text small" disabled={busy} onClick={() => void load(true)}>
              {t("images.always")}
            </button>
          </span>
        </div>
      )}
      {render(html)}
    </>
  );
}

// ---------- Links ----------

function openSafe(href: string) {
  window.open(href, "_blank", "noopener,noreferrer");
}

/**
 * Intercepts clicks on links in the message iframe (same origin, no scripts of its own):
 * opens in a new tab without `Referer` or `opener` and, if the link is suspicious (or the user asked
 * to always confirm), asks first "You're about to open: <real domain>".
 */
export function useLinkGuard() {
  const { user } = useAuth();
  const t = useT();
  const [pending, setPending] = useState<LinkCheck | null>(null);
  const confirmAll = useRef(false);
  const org = useRef<string[]>([]);
  org.current = user?.email.includes("@") ? [user.email.split("@")[1].toLowerCase()] : [];

  useEffect(() => {
    privacyApi
      .prefs()
      .then((p) => (confirmAll.current = p.confirm_links))
      .catch(() => {});
  }, []);

  const attach = useCallback((doc: Document | null | undefined) => {
    if (!doc) return () => {};
    const onClick = (e: MouseEvent) => {
      if (e.button > 1) return;
      const target = e.target as (Element & { closest?: (s: string) => Element | null }) | null;
      const a = target?.closest?.("a[href]") as HTMLAnchorElement | null;
      if (!a) return;
      const href = a.getAttribute("href") ?? "";
      if (/^(mailto|tel):/i.test(href)) return;
      e.preventDefault();
      e.stopPropagation();
      const c = checkLink(href, a.textContent ?? "", org.current);
      if (!c) return;
      if (c.reasons.length || confirmAll.current) setPending(c);
      else openSafe(c.href);
    };
    doc.addEventListener("click", onClick, true);
    doc.addEventListener("auxclick", onClick, true);
    return () => {
      doc.removeEventListener("click", onClick, true);
      doc.removeEventListener("auxclick", onClick, true);
    };
  }, []);

  const close = useCallback(() => setPending(null), []);
  const dialog = pending ? (
    <Dialog
      title={t("link.title", { host: pending.host })}
      onClose={close}
      footer={
        <>
          <button type="button" className="btn outline" onClick={close}>
            {t("action.cancel")}
          </button>
          <button
            type="button"
            className={`btn ${pending.reasons.length ? "outline pv-danger-btn" : "primary"}`}
            onClick={() => {
              openSafe(pending.href);
              close();
            }}
          >
            {t("link.open")}
          </button>
        </>
      }
    >
      <div className="pv-link-dialog">
        {pending.reasons.length > 0 ? (
          <ul className="pv-link-reasons">
            {pending.reasons.map((r) => (
              <li key={r}>
                <AlertTriangle size={16} aria-hidden="true" />
                <span>{r}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted">
            <Info size={14} aria-hidden="true" className="pv-inline-icon" /> {t("link.leaving")}
          </p>
        )}
        <p className="pv-link-label">{t("link.realDomain")}</p>
        <p className="pv-link-host">{pending.host}</p>
        <p className="pv-link-label">{t("link.fullAddress")}</p>
        <p className="pv-link-url">{pending.href}</p>
      </div>
    </Dialog>
  ) : null;

  return { attach, dialog };
}
