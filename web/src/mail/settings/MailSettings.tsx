// Configuración del correo (/mail/settings/:tab): General, Etiquetas, Bandeja de entrada, Filtros y
// direcciones bloqueadas, Reenvío, Respuesta automática y Redactar.
import { useEffect, useRef, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { ArrowLeft } from "lucide-react";
import { AppShell } from "../../shell/AppShell";
import { MOBILE, useMedia } from "../../lib/useMedia";
import { usePageTitle } from "../../admin/common";
import { MailPrefsProvider, useMailPrefs } from "./prefs";
import type { MailPrefs } from "./mailboxApi";
import { Radios, SettingRow, useSavePref } from "./controls";
import { LabelsSettings } from "./LabelsSettings";
import { FiltersSettings } from "./FiltersSettings";
import { ForwardingSettings } from "./ForwardingSettings";
import { VacationSettings } from "./VacationSettings";
import ComposeSettings from "./ComposeSettings";
import { AiSettings } from "./AiSettings";
import { PrivacySettings } from "./PrivacySettings";
import { HiddenAliasesSettings } from "../protected/HiddenAliasesSettings";

export const SETTINGS_TABS = [
  { id: "general", name: "General" },
  { id: "etiquetas", name: "Etiquetas" },
  { id: "bandeja", name: "Bandeja de entrada" },
  { id: "filtros", name: "Filtros y direcciones bloqueadas" },
  { id: "reenvio", name: "Reenvío" },
  { id: "respuesta-automatica", name: "Respuesta automática" },
  { id: "redactar", name: "Redactar" },
  { id: "ia", name: "IA" },
  { id: "privacidad", name: "Privacidad" },
  { id: "alias", name: "Alias" },
] as const;
type TabId = (typeof SETTINGS_TABS)[number]["id"];

export function MailSettings() {
  return (
    <MailPrefsProvider>
      <SettingsInner />
    </MailPrefsProvider>
  );
}

function SettingsInner() {
  const params = useParams<{ tab?: string }>();
  const navigate = useNavigate();
  const mobile = useMedia(MOBILE);
  const tab: TabId = (SETTINGS_TABS.find((t) => t.id === params.tab)?.id ?? "general") as TabId;
  const current = SETTINGS_TABS.find((t) => t.id === tab)!;
  usePageTitle(`Configuración: ${current.name}`, "Correo");
  const tabsRef = useRef<HTMLDivElement>(null);

  // La pestaña activa siempre a la vista en la lista desplazable.
  useEffect(() => {
    tabsRef.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [tab]);

  const onTabKey = (e: React.KeyboardEvent) => {
    const i = SETTINGS_TABS.findIndex((t) => t.id === tab);
    let next = -1;
    if (e.key === "ArrowRight") next = (i + 1) % SETTINGS_TABS.length;
    else if (e.key === "ArrowLeft") next = (i - 1 + SETTINGS_TABS.length) % SETTINGS_TABS.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = SETTINGS_TABS.length - 1;
    if (next < 0) return;
    e.preventDefault();
    navigate(`/mail/settings/${SETTINGS_TABS[next].id}`, { replace: true });
    window.setTimeout(() => tabsRef.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus(), 0);
  };

  return (
    <AppShell app="mail">
      <div className="mset-page">
        <div className="mset-head">
          <Link to="/mail/inbox" className="icon-btn" aria-label="Volver al correo" title="Volver al correo">
            <ArrowLeft size={20} />
          </Link>
          <h1>Configuración</h1>
        </div>
        {mobile ? (
          <label className="mset-tab-select">
            <span className="mset-sr">Sección</span>
            <select value={tab} onChange={(e) => navigate(`/mail/settings/${e.target.value}`)} aria-label="Sección de la configuración">
              {SETTINGS_TABS.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          </label>
        ) : (
          <div className="mset-tabs" role="tablist" aria-label="Secciones de la configuración" ref={tabsRef} onKeyDown={onTabKey}>
            {SETTINGS_TABS.map((t) => (
              <Link
                key={t.id}
                to={`/mail/settings/${t.id}`}
                replace
                role="tab"
                id={`mset-tab-${t.id}`}
                aria-selected={t.id === tab}
                aria-controls="mset-panel"
                tabIndex={t.id === tab ? 0 : -1}
                className={`mset-tab${t.id === tab ? " on" : ""}`}
              >
                {t.name}
              </Link>
            ))}
          </div>
        )}
        <div className="mset-panel" id="mset-panel" role={mobile ? "region" : "tabpanel"} aria-labelledby={mobile ? undefined : `mset-tab-${tab}`} aria-label={mobile ? current.name : undefined}>
          {tab === "general" && <GeneralSettings />}
          {tab === "etiquetas" && <LabelsSettings />}
          {tab === "bandeja" && <InboxSettings />}
          {tab === "filtros" && <FiltersSettings />}
          {tab === "reenvio" && <ForwardingSettings />}
          {tab === "respuesta-automatica" && <VacationSettings />}
          {tab === "redactar" && <ComposeSettings />}
          {tab === "ia" && <AiSettings />}
          {tab === "privacidad" && <PrivacySettings />}
          {tab === "alias" && <HiddenAliasesSettings />}
        </div>
      </div>
    </AppShell>
  );
}

function SavedStatus({ text }: { text: string }) {
  return (
    <p className="mset-status muted small" role="status" aria-live="polite">
      {text}
    </p>
  );
}

function GeneralSettings() {
  const { prefs } = useMailPrefs();
  const { save, status } = useSavePref();
  const supported = typeof Notification !== "undefined";
  const [perm, setPerm] = useState<NotificationPermission | "unsupported">(supported ? Notification.permission : "unsupported");

  const setNotifications = async (on: boolean) => {
    if (on && supported && Notification.permission !== "granted") {
      const p = await Notification.requestPermission();
      setPerm(p);
      if (p !== "granted") return;
    }
    await save({ desktop_notifications: on });
  };

  return (
    <div className="mset-section">
      <SettingRow title="Tamaño máximo de página" hint="Conversaciones por página." id="mset-g-page">
        <select className="mset-select" value={prefs.page_size} onChange={(e) => void save({ page_size: Number(e.target.value) as MailPrefs["page_size"] })} aria-labelledby="mset-g-page">
          {[25, 50, 100].map((n) => (
            <option key={n} value={n}>
              {n} conversaciones
            </option>
          ))}
        </select>
      </SettingRow>
      <SettingRow title="Vista de conversación" hint="Agrupa los mensajes de un mismo asunto en una sola conversación." id="mset-g-conv">
        <Radios
          name="conversation_view"
          value={prefs.conversation_view ? "on" : "off"}
          options={[
            { value: "on", label: "Activada" },
            { value: "off", label: "Desactivada", hint: "Cada mensaje aparece por separado en la lista." },
          ]}
          onChange={(v) => void save({ conversation_view: v === "on" })}
        />
      </SettingRow>
      <SettingRow title="Densidad" id="mset-g-density">
        <Radios
          name="density"
          value={prefs.density}
          options={[
            { value: "default", label: "Predeterminada" },
            { value: "comfortable", label: "Cómoda" },
            { value: "compact", label: "Compacta" },
          ]}
          onChange={(v) => void save({ density: v })}
        />
      </SettingRow>
      <SettingRow title="Fragmentos" hint="Un trozo del mensaje junto al asunto en la lista." id="mset-g-snip">
        <Radios
          name="show_snippets"
          value={prefs.show_snippets ? "on" : "off"}
          options={[
            { value: "on", label: "Mostrar fragmentos" },
            { value: "off", label: "Sin fragmentos", hint: "Solo el asunto." },
          ]}
          onChange={(v) => void save({ show_snippets: v === "on" })}
        />
      </SettingRow>
      <SettingRow title="Combinaciones de teclas" hint={<>Pulsa <kbd>?</kbd> en el correo para ver la lista.</>} id="mset-g-keys">
        <Radios
          name="keyboard_shortcuts"
          value={prefs.keyboard_shortcuts ? "on" : "off"}
          options={[
            { value: "on", label: "Activadas" },
            { value: "off", label: "Desactivadas" },
          ]}
          onChange={(v) => void save({ keyboard_shortcuts: v === "on" })}
        />
      </SettingRow>
      <SettingRow title="Notificaciones de escritorio" hint="Un aviso del navegador cuando llega correo nuevo a Recibidos y RustMail está en segundo plano." id="mset-g-notif">
        <Radios
          name="desktop_notifications"
          value={prefs.desktop_notifications && perm === "granted" ? "on" : "off"}
          options={[
            { value: "on", label: "Activadas" },
            { value: "off", label: "Desactivadas" },
          ]}
          onChange={(v) => void setNotifications(v === "on")}
        />
        {perm === "denied" && (
          <p className="mset-note warn" role="alert">
            El navegador tiene bloqueadas las notificaciones de este sitio. Permítelas en los ajustes del sitio (el candado junto a la dirección) y vuelve a activarlas.
          </p>
        )}
        {perm === "unsupported" && <p className="mset-note">Este navegador no admite notificaciones de escritorio.</p>}
      </SettingRow>
      <SettingRow title="Formato de hora" id="mset-g-time">
        <Radios
          name="time_format"
          value={prefs.time_format}
          options={[
            { value: "24h", label: "24 horas (17:30)" },
            { value: "12h", label: "12 horas (5:30 p. m.)" },
          ]}
          onChange={(v) => void save({ time_format: v })}
        />
      </SettingRow>
      <SettingRow title="Idioma" id="mset-g-lang">
        <span>Español</span>
      </SettingRow>
      <SavedStatus text={status} />
    </div>
  );
}

function InboxSettings() {
  const { prefs } = useMailPrefs();
  const { save, status } = useSavePref();
  return (
    <div className="mset-section">
      <SettingRow title="Tipo de bandeja de entrada" hint="Cómo se ordena Recibidos." id="mset-i-type">
        <Radios
          name="inbox_type"
          value={prefs.inbox_type}
          options={[
            { value: "default", label: "Predeterminada", hint: "Lo más reciente primero." },
            { value: "important_first", label: "Importantes primero" },
            { value: "unread_first", label: "No leídos primero" },
            { value: "starred_first", label: "Destacados primero" },
          ]}
          onChange={(v) => void save({ inbox_type: v })}
        />
      </SettingRow>
      <SettingRow title="Pestañas" hint="Separa Principal y Promociones en Recibidos." id="mset-i-tabs">
        <label className="mset-check">
          <input type="checkbox" checked={prefs.inbox_tabs} onChange={(e) => void save({ inbox_tabs: e.target.checked })} />
          <span>Mostrar las pestañas Principal y Promociones</span>
        </label>
      </SettingRow>
      <SettingRow title="Marcadores de importancia" hint="Una marca junto a las conversaciones importantes." id="mset-i-imp">
        <Radios
          name="importance_markers"
          value={prefs.importance_markers ? "on" : "off"}
          options={[
            { value: "on", label: "Mostrar marcadores" },
            { value: "off", label: "No mostrar marcadores" },
          ]}
          onChange={(v) => void save({ importance_markers: v === "on" })}
        />
      </SettingRow>
      <SettingRow title="Panel de lectura" hint="Abre la conversación junto a la lista (en pantallas anchas)." id="mset-i-pane">
        <Radios
          name="reading_pane"
          value={prefs.reading_pane}
          options={[
            { value: "none", label: "Ninguno" },
            { value: "right", label: "A la derecha de la lista" },
            { value: "below", label: "Debajo de la lista" },
          ]}
          onChange={(v) => void save({ reading_pane: v })}
        />
      </SettingRow>
      <SavedStatus text={status} />
    </div>
  );
}
