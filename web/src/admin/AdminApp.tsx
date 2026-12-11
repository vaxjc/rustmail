import { AiIcon } from "../lib/AiIcon";
import { Link, NavLink, Navigate, Route, Routes } from "react-router-dom";
import { Globe, LayoutDashboard, ListOrdered, Lock, Send, Users, AtSign } from "lucide-react";

import { useAuth } from "../lib/auth";
import { AppShell } from "../shell/AppShell";
import { Overview } from "./Overview";
import { DomainDetail, DomainsPage } from "./Domains";
import { UsersPage } from "./UsersPage";
import { AliasesPage } from "./Aliases";
import { EmailSettingsPage } from "./EmailSettings";
import { MailTlsPage } from "./MailTls";
import { ShieldCheck } from "lucide-react";
import { QueuePage } from "./Queue";
import { AiSettingsPage } from "./AiSettings";
import { DriveAdminPage } from "../drive/DriveAdmin";
import { HardDrive, EyeOff } from "lucide-react";
import { PrivacyAdminPage } from "./PrivacyAdmin";
import { EncryptionPage } from "./Encryption";
import { KeyRound } from "lucide-react";
import { usePageTitle } from "./common";
import { SendingPage, useServerRole } from "../sending/SendingAdmin";
import { Server } from "lucide-react";
import { VaultAdminPage } from "../vault/AdminVault";

// Servidor de envío dedicado (RUSTMAIL_ROLE=relay): administración mínima.
const RELAY_NAV = ["/admin/sending", "/admin/users", "/admin/tls", "/admin/encryption"];

const NAV = [
  { to: "/admin", end: true, name: "Resumen", icon: <LayoutDashboard size={18} /> },
  { to: "/admin/domains", end: false, name: "Dominios", icon: <Globe size={18} /> },
  { to: "/admin/users", end: false, name: "Usuarios", icon: <Users size={18} /> },
  { to: "/admin/aliases", end: false, name: "Alias y listas", icon: <AtSign size={18} /> },
  { to: "/admin/email", end: false, name: "Envío y recepción", icon: <Send size={18} /> },
  { to: "/admin/sending", end: false, name: "Modo de envío", icon: <Server size={18} /> },
  { to: "/admin/tls", end: false, name: "Cifrado", icon: <ShieldCheck size={18} /> },
  { to: "/admin/queue", end: false, name: "Cola", icon: <ListOrdered size={18} /> },
  { to: "/admin/ai", end: false, name: "IA", icon: <AiIcon size={18} /> },
  { to: "/admin/storage", end: false, name: "Almacenamiento", icon: <HardDrive size={18} /> },
  { to: "/admin/encryption", end: false, name: "Cifrado en reposo", icon: <KeyRound size={18} /> },
  { to: "/admin/privacy", end: false, name: "Privacidad", icon: <EyeOff size={18} /> },
  { to: "/admin/vault", end: false, name: "Bóveda y PGP", icon: <Lock size={18} /> },
];

export function AdminApp() {
  const { user } = useAuth();
  const role = useServerRole();
  if (!user?.is_admin) return <Forbidden />;
  const nav = role === "relay" ? NAV.filter((n) => RELAY_NAV.includes(n.to)) : NAV;

  const sidebar = (
    <ul className="nav-list adm-nav">
      {nav.map((n) => (
        <li key={n.to}>
          <NavLink to={n.to} end={n.end} className={({ isActive }) => `nav-item${isActive ? " active" : ""}`} title={n.name}>
            {n.icon}
            <span className="label-text">{n.name}</span>
          </NavLink>
        </li>
      ))}
    </ul>
  );

  return (
    <AppShell app="admin" sidebar={sidebar}>
      <div className="adm-page">
        <div className="adm-inner">
          <Routes>
            <Route index element={role === "relay" ? <Navigate to="/admin/sending" replace /> : <Overview />} />
            <Route path="sending" element={<SendingPage />} />
            <Route path="domains" element={<DomainsPage />} />
            <Route path="domains/:id" element={<DomainDetail />} />
            <Route path="users" element={<UsersPage />} />
            <Route path="aliases" element={<AliasesPage />} />
            <Route path="email" element={<EmailSettingsPage />} />
            <Route path="tls" element={<MailTlsPage />} />
            <Route path="queue" element={<QueuePage />} />
            <Route path="ai" element={<AiSettingsPage />} />
            <Route path="storage" element={<DriveAdminPage />} />
            <Route path="encryption" element={<EncryptionPage />} />
            <Route path="privacy" element={<PrivacyAdminPage />} />
            <Route path="vault" element={<VaultAdminPage />} />
            <Route path="*" element={<Navigate to="/admin" replace />} />
          </Routes>
        </div>
      </div>
    </AppShell>
  );
}

function Forbidden() {
  usePageTitle("Sin permiso");
  return (
    <AppShell app="admin">
      <div className="adm-page">
        <div className="adm-forbidden">
          <span className="adm-forbidden-icon">
            <Lock size={28} />
          </span>
          <h1>No tienes permiso para ver esta página</h1>
          <p className="muted">La administración de RustMail solo está disponible para las cuentas de administrador. Si necesitas algún cambio, pídeselo a quien gestiona el servidor.</p>
          <Link to="/mail/inbox" className="btn primary">
            Volver al correo
          </Link>
        </div>
      </div>
    </AppShell>
  );
}
