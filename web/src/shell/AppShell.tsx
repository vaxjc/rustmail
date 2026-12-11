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
import { ListTodo } from "lucide-react";
import { HardDrive } from "lucide-react";
import { FileText } from "lucide-react";
import { Presentation } from "lucide-react";
import { FileSpreadsheet } from "lucide-react";
import { TaskReminders, TasksPanelButton, TasksSidePanel } from "../tasks/TasksPanel";

export type AppId = "mail" | "calendar" | "meet" | "admin" | "account" | "developers" | "tasks" | "drive" | "docs" | "sheets" | "slides";
type AppDef = { id: AppId; name: string; to: string; icon: ReactNode; adminOnly?: boolean };
const APPS: AppDef[] = [
  { id: "mail", name: "Correo", to: "/mail/inbox", icon: <Mail size={22} /> },
  { id: "calendar", name: "Calendario", to: "/calendar", icon: <CalendarDays size={22} /> },
  { id: "tasks", name: "Tareas", to: "/tasks", icon: <ListTodo size={22} /> },
  { id: "drive", name: "Drive", to: "/drive", icon: <HardDrive size={22} /> },
  // Editores de RustMail (ver web/src/office/ y docs/office-internals.md). Cada editor añade aquí su entrada:
  { id: "sheets", name: "Hojas de cálculo", to: "/sheets", icon: <FileSpreadsheet size={22} /> },
  { id: "slides", name: "Presentaciones", to: "/slides", icon: <Presentation size={22} /> },
  { id: "docs", name: "Documentos", to: "/docs", icon: <FileText size={22} /> },
  { id: "meet", name: "Reuniones", to: "/meet", icon: <Video size={22} /> },
  { id: "admin", name: "Administración", to: "/admin", icon: <ShieldCheck size={22} />, adminOnly: true },
];
// Páginas que no aparecen en el selector de aplicaciones.
const PAGES: AppDef[] = [
  { id: "account", name: "Cuenta", to: "/settings", icon: <Settings size={22} /> },
  { id: "developers", name: "Desarrolladores", to: "/developers", icon: <Code2 size={22} /> },
];

/** Aplicaciones visibles para el usuario actual (Administración solo para administradores). */
function useApps(): AppDef[] {
  const { user } = useAuth();
  // Sin sesión (páginas públicas como /developers) no se ofrecen las aplicaciones.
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
  /** Botones propios de la aplicación junto al selector de aplicaciones (p. ej. la configuración del correo). */
  headerActions?: ReactNode;
}) {
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem("rustmail.sidebar") === "collapsed");
  useEffect(() => localStorage.setItem("rustmail.sidebar", collapsed ? "collapsed" : "open"), [collapsed]);
  const current = [...APPS, ...PAGES].find((a) => a.id === app)!;
  const isModule = APPS.some((a) => a.id === app);
  const apps = useApps();
  // En móvil la barra lateral es un cajón que se superpone; se cierra al navegar.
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
            <IconButton label="Menú principal" onClick={() => (mobile ? setDrawer((d) => !d) : setCollapsed((c) => !c))}>
              <Menu size={22} />
            </IconButton>
          )}
          {/* El correo es el producto principal: muestra el logotipo completo «RustMail», igual que
              fuera de los módulos (Cuenta, Desarrolladores). En los demás módulos, la marca y solo
              el nombre del módulo («Calendario», «Drive»…). */}
          <Link to={current.to} className="brand" aria-label={isModule && app !== "mail" ? `${current.name} · RustMail` : "RustMail"}>
            {isModule && app !== "mail" ? (
              <>
                <Logo size={32} />
                <span className="brand-name">{current.name}</span>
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
        <nav className="sidebar" aria-label="Navegación" aria-hidden={mobile && !drawer ? true : undefined} {...(mobile && !drawer ? { inert: "" } : {})}>
          {sidebar}
          {mobile && apps.length > 0 && (
            <div className="drawer-apps" aria-label="Aplicaciones de RustMail">
              {apps.map((a) => (
                <Link key={a.id} to={a.to} className={`drawer-app${a.id === app ? " on" : ""}`}>
                  <span className={`app-icon app-${a.id}`}>{a.icon}</span>
                  {a.name}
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
  const { open, setOpen, ref } = usePopover();
  const apps = useApps();
  return (
    <div className="popover-anchor" ref={ref}>
      <IconButton label="Aplicaciones de RustMail" onClick={() => setOpen(!open)} active={open}>
        <Grip size={22} />
      </IconButton>
      {open && (
        <div className="popover app-grid" role="menu">
          {apps.map((a) => (
            <Link key={a.id} to={a.to} className="app-tile" role="menuitem" onClick={() => setOpen(false)}>
              <span className={`app-icon app-${a.id}`}>{a.icon}</span>
              <span>{a.name}</span>
            </Link>
          ))}
        </div>
      )}
    </div>
  );
}

function UserMenu() {
  const { user, logout } = useAuth();
  const { open, setOpen, ref } = usePopover();
  const location = useLocation();
  // Fotos de perfil de la organización: solo con sesión (ver lib/avatars.ts).
  const userId = user?.id;
  useEffect(() => {
    if (userId) primeAvatars();
    else clearAvatars();
  }, [userId]);
  if (!user)
    return (
      <Link to={`/login?next=${encodeURIComponent(location.pathname + location.hash)}`} className="btn outline small dev-login-btn">
        <LogIn size={16} /> Iniciar sesión
      </Link>
    );
  return (
    <div className="popover-anchor" ref={ref}>
      <button type="button" className="avatar-btn" aria-label={`Cuenta: ${user.email}`} onClick={() => setOpen(!open)}>
        <Avatar name={user.name || user.email} src={user.avatar_url ?? null} size={32} />
      </button>
      {open && (
        <div className="popover user-menu" role="menu">
          <Avatar name={user.name || user.email} src={user.avatar_url ?? null} size={64} />
          <div className="user-name">{user.name}</div>
          <div className="muted">{user.email}</div>
          <div className="adm-user-links">
            <Link to="/settings" className="adm-user-link" role="menuitem" onClick={() => setOpen(false)}>
              <Settings size={18} /> Configuración de la cuenta
            </Link>
            <Link to="/developers" className="adm-user-link" role="menuitem" onClick={() => setOpen(false)}>
              <Code2 size={18} /> Desarrolladores
            </Link>
            {user.is_admin && (
              <Link to="/admin" className="adm-user-link" role="menuitem" onClick={() => setOpen(false)}>
                <ShieldCheck size={18} /> Administración
              </Link>
            )}
          </div>
          <button type="button" className="btn outline" role="menuitem" onClick={() => void logout()}>
            <LogOut size={16} /> Cerrar sesión
          </button>
          <div className="user-menu-about small muted">
            RustMail · software libre (AGPL-3.0) · <SourceLink />
          </div>
        </div>
      )}
    </div>
  );
}
