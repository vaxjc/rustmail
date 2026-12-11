// Privacidad en el visor de correo: escudo de rastreadores, imágenes remotas bloqueadas, avisos
// sobre el remitente y confirmación antes de abrir enlaces sospechosos.
import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { AlertOctagon, AlertTriangle, ChevronDown, ImageOff, Info, Reply, ShieldAlert, ShieldCheck, UserPlus } from "lucide-react";
import { useAuth } from "../../lib/auth";
import { useToast } from "../../lib/toast";
import { Dialog } from "../../lib/ui";
import { checkLink, type LinkCheck } from "./links";
import { privacyApi, type PrivacyReport, type PrivateMessage } from "./privacyApi";
import "./privacy.css";

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

// ---------- Avisos sobre el remitente ----------

const REASON: Record<string, string> = {
  homoglyph: "usa letras o números que se confunden a simple vista",
  other_suffix: "tiene el mismo nombre con otra terminación",
  typo: "cambia una o dos letras",
  embedded: "mete ese nombre dentro de otro dominio",
};

export function SenderWarnings({ m }: { m: PrivateMessage }) {
  const s = m.sender;
  const items: { tone: "danger" | "warn" | "info"; icon: ReactNode; text: ReactNode }[] = [];
  const email = <strong>{m.from.email}</strong>;
  if (s?.spoofed_org) {
    items.push({
      tone: "danger",
      icon: <AlertOctagon size={18} />,
      text: (
        <>
          <strong>Posible suplantación.</strong> Este mensaje dice venir de tu organización ({email}), pero no se ha podido verificar que lo enviara ella. No respondas, no abras adjuntos ni enlaces y avisa a quien administra RustMail.
        </>
      ),
    });
  } else if (s ? s.auth === "fail" : m.dmarc === "fail") {
    items.push({
      tone: "danger",
      icon: <AlertTriangle size={18} />,
      text: (
        <>
          Este mensaje no pasó la verificación del remitente (DMARC, o SPF y DKIM). Puede que no lo haya enviado {email}. Ten cuidado con enlaces, adjuntos y peticiones de pago.
        </>
      ),
    });
  }
  if (s?.lookalike) {
    items.push({
      tone: "warn",
      icon: <ShieldAlert size={18} />,
      text: (
        <>
          El dominio <strong>{s.lookalike.domain}</strong> se parece a <strong>{s.lookalike.target}</strong> ({s.lookalike.org ? "el de tu organización" : "uno de tus contactos habituales"}), pero no es el mismo: {REASON[s.lookalike.reason] ?? "es distinto"}.
        </>
      ),
    });
  }
  if (s?.display_name) {
    const d = s.display_name;
    const claims = d.kind === "address" ? <>la dirección <strong>{d.claims}</strong></> : d.kind === "org" ? <>tu organización ({d.claims})</> : <><strong>{d.claims}</strong></>;
    items.push({
      tone: "warn",
      icon: <ShieldAlert size={18} />,
      text: (
        <>
          El nombre «{d.name}» hace pensar en {claims}, pero el mensaje llega de {email}. Fíjate en la dirección, no en el nombre.
        </>
      ),
    });
  }
  if (s?.punycode && !s.lookalike) {
    items.push({
      tone: "warn",
      icon: <ShieldAlert size={18} />,
      text: (
        <>
          El dominio del remitente usa caracteres especiales: se escribe <strong>{s.punycode.unicode}</strong> ({s.punycode.ascii}). Comprueba que es quien crees.
        </>
      ),
    });
  }
  if (s?.reply_to) {
    items.push({
      tone: "info",
      icon: <Reply size={18} />,
      text: (
        <>
          Si respondes, la respuesta irá a <strong>{s.reply_to.address}</strong>, de otro dominio distinto al del remitente.
        </>
      ),
    });
  }
  if (s?.first_time) {
    items.push({ tone: "info", icon: <UserPlus size={18} />, text: <>Primera vez que recibes un correo de esta dirección.</> });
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

// ---------- Escudo e imágenes ----------

function Shield({ p }: { p: PrivacyReport }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const loaded = p.remote_images > 0 && !p.images_blocked;
  if (!p.trackers && !p.links_cleaned && !loaded) return null;
  const title = p.trackers
    ? `${plural(p.trackers, "Se bloqueó", "Se bloquearon")} ${p.trackers} ${plural(p.trackers, "rastreador", "rastreadores")}`
    : "Protección de privacidad activa";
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
              Se quitaron píxeles de seguimiento que avisan al remitente de cuándo y dónde abres el mensaje
              {p.tracker_domains.length > 0 && (
                <>
                  {" "}de: <span className="pv-domains">{p.tracker_domains.join(", ")}</span>
                </>
              )}
              .
            </p>
          )}
          {p.links_cleaned > 0 && (
            <p>
              {p.links_cleaned} {plural(p.links_cleaned, "enlace limpiado", "enlaces limpiados")}: sin parámetros de seguimiento (utm_…, fbclid, mc_eid…).
            </p>
          )}
          {loaded && (
            <p>
              {p.remote_images} {plural(p.remote_images, "imagen cargada", "imágenes cargadas")} a través del proxy de RustMail: el remitente no ve tu dirección IP ni tu navegador.
            </p>
          )}
          <p>
            <Link to="/mail/settings/privacidad">Configuración de privacidad</Link>
          </p>
        </div>
      )}
    </div>
  );
}

/** Cuerpo HTML con su informe de privacidad. `render` pinta el HTML (el iframe del visor). */
export function PrivacyBody({ m, render }: { m: PrivateMessage; render: (html: string) => ReactNode }) {
  const toast = useToast();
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
      if (always) toast(`Se mostrarán siempre las imágenes de ${m.from.email}`);
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudieron cargar las imágenes");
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
            {p.can_show
              ? `${plural(p.remote_images, "Hay 1 imagen remota bloqueada", `Hay ${p.remote_images} imágenes remotas bloqueadas`)} para proteger tu privacidad.`
              : "Las imágenes remotas están desactivadas en Configuración → Privacidad."}
          </span>
          <span className="pv-images-actions">
            {p.can_show && (
              <button type="button" className="btn text small" disabled={busy} onClick={() => void load(false)}>
                Mostrar imágenes
              </button>
            )}
            <button type="button" className="btn text small" disabled={busy} onClick={() => void load(true)}>
              Mostrar siempre las de este remitente
            </button>
          </span>
        </div>
      )}
      {render(html)}
    </>
  );
}

// ---------- Enlaces ----------

function openSafe(href: string) {
  window.open(href, "_blank", "noopener,noreferrer");
}

/**
 * Intercepta los clics en enlaces del iframe del mensaje (mismo origen, sin scripts propios):
 * abre en pestaña nueva sin `Referer` ni `opener` y, si el enlace es sospechoso (o el usuario pidió
 * confirmar siempre), pregunta antes «Vas a abrir: <dominio real>».
 */
export function useLinkGuard() {
  const { user } = useAuth();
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
      title={`Vas a abrir: ${pending.host}`}
      onClose={close}
      footer={
        <>
          <button type="button" className="btn outline" onClick={close}>
            Cancelar
          </button>
          <button
            type="button"
            className={`btn ${pending.reasons.length ? "outline pv-danger-btn" : "primary"}`}
            onClick={() => {
              openSafe(pending.href);
              close();
            }}
          >
            Abrir enlace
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
            <Info size={14} aria-hidden="true" className="pv-inline-icon" /> Vas a salir de RustMail.
          </p>
        )}
        <p className="pv-link-label">Dominio real</p>
        <p className="pv-link-host">{pending.host}</p>
        <p className="pv-link-label">Dirección completa</p>
        <p className="pv-link-url">{pending.href}</p>
      </div>
    </Dialog>
  ) : null;

  return { attach, dialog };
}
