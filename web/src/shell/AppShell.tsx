import { useEffect, useRef, useState, type ReactNode } from "react";
import { Link, useLocation } from "react-router-dom";
import { CalendarDays, Code2, Grip, LogIn, LogOut, Mail, Menu, Settings, ShieldCheck, Video } from "lucide-react";
import { useAuth } from "../lib/auth";
import { clearAvatars, primeAvatars } from "../lib/avatars";
import { Avatar, IconButton, Logo, Wordmark } from "../lib/ui";
import { SourceLink } from "../lib/about";
import { MOBILE, useMedia } from "../lib/useMedia";
import { AssistantButton } from "../assistant/AssistantProvider";
import { MailSearch } from "../mail/ai/organize/AiSearch";
import { BookUser, ListTodo } from "lucide-react";
import { HardDrive } from "lucide-react";
import { FileText } from "lucide-react";
import { Presentation } from "lucide-react";
import { FileSpreadsheet } from "lucide-react";
import { TaskReminders, TasksPanelButton, TasksSidePanel } from "../tasks/TasksPanel";
import type { CommonKey } from "../lib/i18n";
import { useT } from "./i18n";

export type AppId = "mail" | "calendar" | "meet" | "admin" | "account" | "developers" | "tasks" | "contacts" | "drive" | "docs" | "sheets" | "slides";
/** `name`: key of the common catalogue (translated when rendering). */
type AppDef = { id: AppId; name: CommonKey; to: string; icon: ReactNode; adminOnly?: boolean };
const APPS: AppDef[] = [
  { id: "mail", name: "app.mail", to: "/mail/inbox", icon: <Mail size={22} /> },
  { id: "calendar", name: "app.calendar", to: "/calendar", icon: <CalendarDays size={22} /> },
  { id: "tasks", name: "app.tasks", to: "/tasks", icon: <ListTodo size={22} /> },
  { id: "contacts", name: "app.contacts", to: "/contacts", icon: <BookUser size={22} /> },
  { id: "drive", name: "app.drive", to: "/drive", icon: <HardDrive size={22} /> },
  // RustMail editors (see web/src/office/ and docs/office-internals.md). Each editor adds its entry here:
  { id: "sheets", name: "app.sheets", to: "/sheets", icon: <FileSpreadsheet size={22} /> },
  { id: "slides", name: "app.slides", to: "/slides", icon: <Presentation size={22} /> },
  { id: "docs", name: "app.docs", to: "/docs", icon: <FileText size={22} /> },
  { id: "meet", name: "app.meet", to: "/meet", icon: <Video size={22} /> },
  { id: "admin", name: "app.admin", to: "/admin", icon: <ShieldCheck size={22} />, adminOnly: true },
];
// Pages that don't appear in the app switcher.
const PAGES: AppDef[] = [
  { id: "account", name: "app.account", to: "/settings", icon: <Settings size={22} /> },
  { id: "developers", name: "app.developers", to: "/developers", icon: <Code2 size={22} /> },
];

/** Apps visible to the current user (Admin only for admins). */
function useApps(): AppDef[] {
  const { user } = useAuth();
  // Without a session (public pages like /developers) the apps aren't offered.
  if (!user) return [];
  return APPS.filter((a) => !a.adminOnly || user.is_admin);
}

function AppSwitcherIfUser() {
  const { user } = useAuth();
  return user ? <AppSwitcher /> : null;
}

export function AppShell({
  app,
  sidebar,
  children,
  headerCenter,
  headerActions,
}: {
  app: AppId;
  sidebar?: ReactNode;
  children: ReactNode;
  headerCenter?: ReactNode;
  /** The app's own buttons next to the app switcher (e.g. mail settings). */
  headerActions?: ReactNode;
}) {
  const t = useT();
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem("rustmail.sidebar") === "collapsed");
  useEffect(() => localStorage.setItem("rustmail.sidebar", collapsed ? "collapsed" : "open"), [collapsed]);
  const current = [...APPS, ...PAGES].find((a) => a.id === app)!;
  const isModule = APPS.some((a) => a.id === app);
  const apps = useApps();
  // On mobile the sidebar is an overlaying drawer; it closes on navigation.
  const mobile = useMedia(MOBILE);
  const [drawer, setDrawer] = useState(false);
  const location = useLocation();
  useEffect(() => setDrawer(false), [location.pathname, location.search, location.hash, mobile]);
  useEffect(() => {
    if (!drawer) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setDrawer(false);
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [drawer]);

  return (
    <div className={`shell${!mobile && collapsed ? " sidebar-collapsed" : ""}${mobile ? " is-mobile" : ""}${drawer ? " drawer-open" : ""}${headerCenter ? " has-center" : ""}`}>
      <header className="topbar">
        <div className="topbar-left">
          {sidebar && (
            <IconButton label={t("shell.mainMenu")} onClick={() => (mobile ? setDrawer((d) => !d) : setCollapsed((c) => !c))}>
              <Menu size={22} />
            </IconButton>
          )}
          {/* Mail is the main product: it shows the full "RustMail" logo, same as
              outside the modules (Account, Developers). In the other modules, the mark and only
              the module name ("Calendar", "Drive"…). */}
          <Link to={current.to} className="brand" aria-label={isModule && app !== "mail" ? t("shell.brandModule", { module: t(current.name) }) : "RustMail"}>
            {isModule && app !== "mail" ? (
              <>
                <Logo size={32} />
                <span className="brand-name">{t(current.name)}</span>
              </>
            ) : (
              <Wordmark size={32} />
            )}
          </Link>
        </div>
        <div className="topbar-center">{headerCenter ?? (app === "mail" ? <MailSearch /> : null)}</div>
        <div className="topbar-right">
          <AssistantButton />
          {(app === "mail" || app === "calendar") && <TasksPanelButton />}
          {headerActions}
          {!(mobile && sidebar) && <AppSwitcherIfUser />}
          <UserMenu />
        </div>
      </header>
      {sidebar && mobile && drawer && <div className="drawer-backdrop" onClick={() => setDrawer(false)} aria-hidden="true" />}
      {sidebar && (
        <nav className="sidebar" aria-label={t("shell.navigation")} aria-hidden={mobile && !drawer ? true : undefined} inert={mobile && !drawer ? true : undefined}>
          {sidebar}
          {mobile && apps.length > 0 && (
            <div className="drawer-apps" aria-label={t("shell.apps")}>
              {apps.map((a) => (
                <Link key={a.id} to={a.to} className={`drawer-app${a.id === app ? " on" : ""}`}>
                  <span className={`app-icon app-${a.id}`}>{a.icon}</span>
                  {t(a.name)}
                </Link>
              ))}
            </div>
          )}
        </nav>
      )}
      <main className="content">{children}</main>
      {(app === "mail" || app === "calendar") && <TasksSidePanel />}
      <TaskReminders />
    </div>
  );
}

function usePopover() {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return { open, setOpen, ref };
}

function AppSwitcher() {
  const t = useT();
  const { open, setOpen, ref } = usePopover();
  const apps = useApps();
  return (
    <div className="popover-anchor" ref={ref}>
      <IconButton label={t("shell.apps")} onClick={() => setOpen(!open)} active={open}>
        <Grip size={22} />
      </IconButton>
      {open && (
        <div className="popover app-grid" role="menu">
          {apps.map((a) => (
            <Link key={a.id} to={a.to} className="app-tile" role="menuitem" onClick={() => setOpen(false)}>
              <span className={`app-icon app-${a.id}`}>{a.icon}</span>
              <span>{t(a.name)}</span>
            </Link>
          ))}
        </div>
      )}
    </div>
  );
}

function UserMenu() {
  const t = useT();
  const { user, logout } = useAuth();
  const { open, setOpen, ref } = usePopover();
  const location = useLocation();
  // Organization profile photos: only with a session (see lib/avatars.ts).
  const userId = user?.id;
  useEffect(() => {
    if (userId) primeAvatars();
    else clearAvatars();
  }, [userId]);
  if (!user)
    return (
      <Link to={`/login?next=${encodeURIComponent(location.pathname + location.hash)}`} className="btn outline small dev-login-btn">
        <LogIn size={16} /> {t("action.signIn")}
      </Link>
    );
  return (
    <div className="popover-anchor" ref={ref}>
      <button type="button" className="avatar-btn" aria-label={t("shell.accountMenu", { email: user.email })} onClick={() => setOpen(!open)}>
        <Avatar name={user.name || user.email} src={user.avatar_url ?? null} size={32} />
      </button>
      {open && (
        <div className="popover user-menu" role="menu">
          <Avatar name={user.name || user.email} src={user.avatar_url ?? null} size={64} />
          <div className="user-name">{user.name}</div>
          <div className="muted">{user.email}</div>
          <div className="adm-user-links">
            <Link to="/settings" className="adm-user-link" role="menuitem" onClick={() => setOpen(false)}>
              <Settings size={18} /> {t("shell.accountSettings")}
            </Link>
            <Link to="/developers" className="adm-user-link" role="menuitem" onClick={() => setOpen(false)}>
              <Code2 size={18} /> {t("app.developers")}
            </Link>
            {user.is_admin && (
              <Link to="/admin" className="adm-user-link" role="menuitem" onClick={() => setOpen(false)}>
                <ShieldCheck size={18} /> {t("app.admin")}
              </Link>
            )}
          </div>
          <button type="button" className="btn outline" role="menuitem" onClick={() => void logout()}>
            <LogOut size={16} /> {t("action.signOut")}
          </button>
          <div className="user-menu-about small muted">
            {t("shell.about")} <SourceLink />
          </div>
        </div>
      )}
    </div>
  );
}
