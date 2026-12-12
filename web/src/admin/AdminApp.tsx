import { AiIcon } from "../lib/AiIcon";
import { Link, NavLink, Navigate, Route, Routes } from "react-router-dom";
import { Globe, LayoutDashboard, ListOrdered, Lock, Send, Users, AtSign } from "lucide-react";
import type { JSX } from "react";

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
import { useT, type AdminKey } from "./i18n";
import { SendingPage, useServerRole } from "../sending/SendingAdmin";
import { Server, Activity } from "lucide-react";
import { OperationsPage } from "./Operations";
import { VaultAdminPage } from "../vault/AdminVault";
import { LogIn, ScrollText } from "lucide-react";
import { SignInAdminPage } from "./SignInAdmin";
import { AuditLogPage } from "./AuditLog";

// Dedicated sending server (RUSTMAIL_ROLE=relay): minimal admin.
const RELAY_NAV = ["/admin/sending", "/admin/users", "/admin/tls", "/admin/encryption", "/admin/audit"];

const NAV: { to: string; end: boolean; name: AdminKey; icon: JSX.Element }[] = [
  { to: "/admin", end: true, name: "nav.overview", icon: <LayoutDashboard size={18} /> },
  { to: "/admin/domains", end: false, name: "nav.domains", icon: <Globe size={18} /> },
  { to: "/admin/users", end: false, name: "nav.users", icon: <Users size={18} /> },
  { to: "/admin/aliases", end: false, name: "nav.aliases", icon: <AtSign size={18} /> },
  { to: "/admin/email", end: false, name: "nav.email", icon: <Send size={18} /> },
  { to: "/admin/sending", end: false, name: "nav.sending", icon: <Server size={18} /> },
  { to: "/admin/tls", end: false, name: "nav.tls", icon: <ShieldCheck size={18} /> },
  { to: "/admin/queue", end: false, name: "nav.queue", icon: <ListOrdered size={18} /> },
  { to: "/admin/operations", end: false, name: "nav.operations", icon: <Activity size={18} /> },
  { to: "/admin/ai", end: false, name: "nav.ai", icon: <AiIcon size={18} /> },
  { to: "/admin/storage", end: false, name: "nav.storage", icon: <HardDrive size={18} /> },
  { to: "/admin/encryption", end: false, name: "nav.encryption", icon: <KeyRound size={18} /> },
  { to: "/admin/sign-in", end: false, name: "nav.signin", icon: <LogIn size={18} /> },
  { to: "/admin/audit", end: false, name: "nav.audit", icon: <ScrollText size={18} /> },
  { to: "/admin/privacy", end: false, name: "nav.privacy", icon: <EyeOff size={18} /> },
  { to: "/admin/vault", end: false, name: "nav.vault", icon: <Lock size={18} /> },
];

export function AdminApp() {
  const t = useT();
  const { user } = useAuth();
  const role = useServerRole();
  if (!user?.is_admin) return <Forbidden />;
  const nav = role === "relay" ? NAV.filter((n) => RELAY_NAV.includes(n.to)) : NAV;

  const sidebar = (
    <ul className="nav-list adm-nav">
      {nav.map((n) => (
        <li key={n.to}>
          <NavLink to={n.to} end={n.end} className={({ isActive }) => `nav-item${isActive ? " active" : ""}`} title={t(n.name)}>
            {n.icon}
            <span className="label-text">{t(n.name)}</span>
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
            <Route path="operations" element={<OperationsPage />} />
            <Route path="ai" element={<AiSettingsPage />} />
            <Route path="storage" element={<DriveAdminPage />} />
            <Route path="encryption" element={<EncryptionPage />} />
            <Route path="sign-in" element={<SignInAdminPage />} />
            <Route path="audit" element={<AuditLogPage />} />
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
  const t = useT();
  usePageTitle(t("forbidden.title"));
  return (
    <AppShell app="admin">
      <div className="adm-page">
        <div className="adm-forbidden">
          <span className="adm-forbidden-icon">
            <Lock size={28} />
          </span>
          <h1>{t("forbidden.heading")}</h1>
          <p className="muted">{t("forbidden.text")}</p>
          <Link to="/mail/inbox" className="btn primary">
            {t("forbidden.back")}
          </Link>
        </div>
      </div>
    </AppShell>
  );
}
