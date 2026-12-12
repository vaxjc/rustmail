// Mail settings (/mail/settings/:tab): General, Labels, Inbox, Filters and
// blocked addresses, Forwarding, Auto-reply and Compose.
import { useEffect, useRef, useState } from "react";
import { Link, Navigate, useNavigate, useParams } from "react-router-dom";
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
import { PushSettings } from "./PushSettings";
import { HiddenAliasesSettings } from "../protected/HiddenAliasesSettings";
import { LOCALE_NAMES, useLocale } from "../../lib/i18n";
import { useT } from "./settings.i18n";
import { StorageSettings } from "../features/StorageSettings";
import { SenderCategoriesSection } from "../features/CategoryDialog";

export const SETTINGS_TABS = [
  { id: "general", nameKey: "tab.general" },
  { id: "etiquetas", nameKey: "tab.labels" },
  { id: "bandeja", nameKey: "tab.inbox" },
  { id: "filtros", nameKey: "tab.filters" },
  { id: "reenvio", nameKey: "tab.forwarding" },
  { id: "respuesta-automatica", nameKey: "tab.vacation" },
  { id: "redactar", nameKey: "tab.compose" },
  { id: "ia", nameKey: "tab.ai" },
  { id: "privacidad", nameKey: "tab.privacy" },
  { id: "alias", nameKey: "tab.aliases" },
  { id: "almacenamiento", nameKey: "tab.storage" },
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
  // The address book used to be a settings tab: it has its own page now.
  if (params.tab === "contactos") return <Navigate to="/contacts" replace />;
  return <SettingsTabs />;
}

function SettingsTabs() {
  const params = useParams<{ tab?: string }>();
  const navigate = useNavigate();
  const t = useT();
  const mobile = useMedia(MOBILE);
  const tab: TabId = (SETTINGS_TABS.find((x) => x.id === params.tab)?.id ?? "general") as TabId;
  const current = SETTINGS_TABS.find((x) => x.id === tab)!;
  const currentName = t(current.nameKey);
  usePageTitle(t("page.titleTab", { tab: currentName }), t("app.mail"));
  const tabsRef = useRef<HTMLDivElement>(null);

  // The active tab always in view in the scrollable list.
  useEffect(() => {
    tabsRef.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [tab]);

  const onTabKey = (e: React.KeyboardEvent) => {
    const i = SETTINGS_TABS.findIndex((x) => x.id === tab);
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
          <Link to="/mail/inbox" className="icon-btn" aria-label={t("page.back")} title={t("page.back")}>
            <ArrowLeft size={20} />
          </Link>
          <h1>{t("page.title")}</h1>
        </div>
        {mobile ? (
          <label className="mset-tab-select">
            <span className="mset-sr">{t("page.section")}</span>
            <select value={tab} onChange={(e) => navigate(`/mail/settings/${e.target.value}`)} aria-label={t("page.sectionAria")}>
              {SETTINGS_TABS.map((x) => (
                <option key={x.id} value={x.id}>
                  {t(x.nameKey)}
                </option>
              ))}
            </select>
          </label>
        ) : (
          <div className="mset-tabs" role="tablist" aria-label={t("page.sectionsAria")} ref={tabsRef} onKeyDown={onTabKey}>
            {SETTINGS_TABS.map((x) => (
              <Link
                key={x.id}
                to={`/mail/settings/${x.id}`}
                replace
                role="tab"
                id={`mset-tab-${x.id}`}
                aria-selected={x.id === tab}
                aria-controls="mset-panel"
                tabIndex={x.id === tab ? 0 : -1}
                className={`mset-tab${x.id === tab ? " on" : ""}`}
              >
                {t(x.nameKey)}
              </Link>
            ))}
          </div>
        )}
        <div className="mset-panel" id="mset-panel" role={mobile ? "region" : "tabpanel"} aria-labelledby={mobile ? undefined : `mset-tab-${tab}`} aria-label={mobile ? currentName : undefined}>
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
          {tab === "almacenamiento" && <StorageSettings />}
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
  const t = useT();
  const locale = useLocale();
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
      <SettingRow title={t("general.pageSize")} hint={t("general.pageSizeHint")} id="mset-g-page">
        <select className="mset-select" value={prefs.page_size} onChange={(e) => void save({ page_size: Number(e.target.value) as MailPrefs["page_size"] })} aria-labelledby="mset-g-page">
          {[25, 50, 100].map((n) => (
            <option key={n} value={n}>
              {t("general.pageSizeOption", { n })}
            </option>
          ))}
        </select>
      </SettingRow>
      <SettingRow title={t("general.conversationView")} hint={t("general.conversationViewHint")} id="mset-g-conv">
        <Radios
          name="conversation_view"
          value={prefs.conversation_view ? "on" : "off"}
          options={[
            { value: "on", label: t("general.onFem") },
            { value: "off", label: t("general.offFem"), hint: t("general.conversationOffHint") },
          ]}
          onChange={(v) => void save({ conversation_view: v === "on" })}
        />
      </SettingRow>
      <SettingRow title={t("general.density")} id="mset-g-density">
        <Radios
          name="density"
          value={prefs.density}
          options={[
            { value: "default", label: t("general.densityDefault") },
            { value: "comfortable", label: t("general.densityComfortable") },
            { value: "compact", label: t("general.densityCompact") },
          ]}
          onChange={(v) => void save({ density: v })}
        />
      </SettingRow>
      <SettingRow title={t("general.snippets")} hint={t("general.snippetsHint")} id="mset-g-snip">
        <Radios
          name="show_snippets"
          value={prefs.show_snippets ? "on" : "off"}
          options={[
            { value: "on", label: t("general.snippetsOn") },
            { value: "off", label: t("general.snippetsOff"), hint: t("general.snippetsOffHint") },
          ]}
          onChange={(v) => void save({ show_snippets: v === "on" })}
        />
      </SettingRow>
      <SettingRow title={t("general.shortcuts")} hint={t.rich("general.shortcutsHint", { kbd: (c) => <kbd>{c}</kbd> })} id="mset-g-keys">
        <Radios
          name="keyboard_shortcuts"
          value={prefs.keyboard_shortcuts ? "on" : "off"}
          options={[
            { value: "on", label: t("general.onPlural") },
            { value: "off", label: t("general.offPlural") },
          ]}
          onChange={(v) => void save({ keyboard_shortcuts: v === "on" })}
        />
      </SettingRow>
      <SettingRow title={t("general.notifications")} hint={t("general.notificationsHint")} id="mset-g-notif">
        <Radios
          name="desktop_notifications"
          value={prefs.desktop_notifications && perm === "granted" ? "on" : "off"}
          options={[
            { value: "on", label: t("general.onPlural") },
            { value: "off", label: t("general.offPlural") },
          ]}
          onChange={(v) => void setNotifications(v === "on")}
        />
        {perm === "denied" && (
          <p className="mset-note warn" role="alert">
            {t("general.notificationsDenied")}
          </p>
        )}
        {perm === "unsupported" && <p className="mset-note">{t("general.notificationsUnsupported")}</p>}
      </SettingRow>
      <PushSettings />
      <SettingRow title={t("general.timeFormat")} id="mset-g-time">
        <Radios
          name="time_format"
          value={prefs.time_format}
          options={[
            { value: "auto", label: t("general.timeAuto") },
            { value: "24h", label: t("general.time24") },
            { value: "12h", label: t("general.time12") },
          ]}
          onChange={(v) => void save({ time_format: v })}
        />
      </SettingRow>
      <SettingRow title={t("general.language")} hint={t.rich("general.languageHint", { link: (c) => <Link to="/settings">{c}</Link> })} id="mset-g-lang">
        <span>{LOCALE_NAMES[locale]}</span>
      </SettingRow>
      <SavedStatus text={status} />
    </div>
  );
}

function InboxSettings() {
  const { prefs } = useMailPrefs();
  const { save, status } = useSavePref();
  const t = useT();
  return (
    <div className="mset-section">
      <SettingRow title={t("inbox.type")} hint={t("inbox.typeHint")} id="mset-i-type">
        <Radios
          name="inbox_type"
          value={prefs.inbox_type}
          options={[
            { value: "default", label: t("inbox.default"), hint: t("inbox.defaultHint") },
            { value: "important_first", label: t("inbox.importantFirst") },
            { value: "unread_first", label: t("inbox.unreadFirst") },
            { value: "starred_first", label: t("inbox.starredFirst") },
          ]}
          onChange={(v) => void save({ inbox_type: v })}
        />
      </SettingRow>
      <SettingRow title={t("inbox.tabs")} hint={t("inbox.tabsHint")} id="mset-i-tabs">
        <label className="mset-check">
          <input type="checkbox" checked={prefs.inbox_tabs} onChange={(e) => void save({ inbox_tabs: e.target.checked })} />
          <span>{t("inbox.tabsShow")}</span>
        </label>
        <label className="mset-check">
          <input
            type="checkbox"
            checked={prefs.notifications_tab}
            disabled={!prefs.inbox_tabs}
            onChange={(e) => void save({ notifications_tab: e.target.checked })}
          />
          <span>{t("inbox.notifTabShow")}</span>
        </label>
      </SettingRow>
      <SettingRow title={t("inbox.markers")} hint={t("inbox.markersHint")} id="mset-i-imp">
        <Radios
          name="importance_markers"
          value={prefs.importance_markers ? "on" : "off"}
          options={[
            { value: "on", label: t("inbox.markersShow") },
            { value: "off", label: t("inbox.markersHide") },
          ]}
          onChange={(v) => void save({ importance_markers: v === "on" })}
        />
      </SettingRow>
      <SettingRow title={t("inbox.pane")} hint={t("inbox.paneHint")} id="mset-i-pane">
        <Radios
          name="reading_pane"
          value={prefs.reading_pane}
          options={[
            { value: "none", label: t("inbox.paneNone") },
            { value: "right", label: t("inbox.paneRight") },
            { value: "below", label: t("inbox.paneBelow") },
          ]}
          onChange={(v) => void save({ reading_pane: v })}
        />
      </SettingRow>
      <SavedStatus text={status} />
      <SenderCategoriesSection />
    </div>
  );
}
