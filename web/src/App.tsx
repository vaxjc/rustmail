import { useCallback, useEffect, useState } from "react";
import { Navigate, Route, Routes, useLocation } from "react-router-dom";
import { api, type SetupStatus } from "./api";
import { AuthProvider, useAuth } from "./lib/auth";
import { RealtimeProvider } from "./lib/realtime";
import { ToastProvider } from "./lib/toast";
import { AssistantProvider } from "./assistant/AssistantProvider";
import { Spinner } from "./lib/ui";
import { Login } from "./shell/Login";
import { EnrolRequired } from "./shell/EnrolRequired";
import { MailApp } from "./mail/MailApp";
import { MailSettings } from "./mail/settings/MailSettings";
import { CalendarApp } from "./calendar/CalendarApp";
import { TasksApp } from "./tasks/TasksApp";
import { DriveApp } from "./drive/DriveApp";
import { PublicView as DrivePublicView } from "./drive/PublicView";
import { ProtectedReader } from "./mail/protected/ProtectedReader";
import { MeetHome } from "./meet/MeetHome";
import { MeetRoom } from "./meet/MeetRoom";
import { SetupWizard } from "./setup/SetupWizard";
import { AccountSettings } from "./account/AccountSettings";
import { AdminApp } from "./admin/AdminApp";
import { DevelopersPage } from "./developers/DevelopersPage";
import type { ReactElement } from "react";
import { lazy, Suspense } from "react";
import "./slides/lazy";
import "./docs/register";
import "./sheets/lazy";

const SlidesApp = lazy(() => import("./slides/SlidesApp"));
const DocsApp = lazy(() => import("./docs/DocsApp"));
const SheetsApp = lazy(() => import("./sheets/SheetsApp"));

function Lazy({ children }: { children: ReactElement }) {
  return (
    <Suspense
      fallback={
        <div className="center-screen">
          <Spinner />
        </div>
      }
    >
      {children}
    </Suspense>
  );
}

function RequireAuth({ children }: { children: ReactElement }) {
  const { user, loading, security } = useAuth();
  const loc = useLocation();
  if (loading)
    return (
      <div className="center-screen">
        <Spinner />
      </div>
    );
  if (!user) return <Navigate to={`/login?next=${encodeURIComponent(loc.pathname + loc.search)}`} replace />;
  // La organización exige la verificación en dos pasos y se acabó el periodo de gracia.
  if (security?.enrolment.blocked) return <Navigate to={`/security/enrol?next=${encodeURIComponent(loc.pathname + loc.search)}`} replace />;
  return children;
}

function Routed() {
  const { user, security } = useAuth();
  const loc = useLocation();
  // Al arrancar se pregunta si hace falta la instalación inicial. Si falla (servidor antiguo, red), se sigue normal.
  const [setup, setSetup] = useState<SetupStatus | null>(null);
  useEffect(() => {
    api
      .setupStatus()
      .then(setSetup)
      .catch(() => setSetup({ needed: false, hostname: "" }));
  }, []);
  const markInstalled = useCallback(() => setSetup((s) => (s ? { ...s, needed: false } : s)), []);

  if (!setup)
    return (
      <div className="center-screen">
        <Spinner />
      </div>
    );
  if (setup.needed && loc.pathname !== "/setup") return <Navigate to="/setup" replace />;

  return (
    <RealtimeProvider enabled={!!user && !security?.enrolment.blocked}>
      <Routes>
        <Route path="/setup" element={<SetupWizard status={setup} onInstalled={markInstalled} />} />
        <Route path="/login" element={<Login />} />
        <Route path="/security/enrol" element={<EnrolRequired />} />
        {/* Pública: los invitados entran sin sesión. */}
        <Route path="/meet/:code" element={<MeetRoom />} />
        <Route path="/developers" element={<DevelopersPage />} />
        <Route path="/meet" element={<RequireAuth><MeetHome /></RequireAuth>} />
        <Route path="/calendar" element={<RequireAuth><CalendarApp /></RequireAuth>} />
        <Route path="/tasks" element={<RequireAuth><TasksApp /></RequireAuth>} />
        <Route path="/drive/*" element={<RequireAuth><DriveApp /></RequireAuth>} />
        <Route path="/slides/*" element={<RequireAuth><Lazy><SlidesApp /></Lazy></RequireAuth>} />
        <Route path="/docs/*" element={<RequireAuth><Lazy><DocsApp /></Lazy></RequireAuth>} />
        <Route path="/sheets/*" element={<RequireAuth><Lazy><SheetsApp /></Lazy></RequireAuth>} />
        {/* Pública: enlaces de Drive (la propia página pide sesión o contraseña si hace falta). */}
        <Route path="/d/:token" element={<DrivePublicView />} />
        <Route path="/p/:token" element={<ProtectedReader />} />
        <Route path="/mail/settings/:tab?" element={<RequireAuth><MailSettings /></RequireAuth>} />
        <Route path="/mail/:folder/:threadId?" element={<RequireAuth><MailApp /></RequireAuth>} />
        <Route path="/mail/label/:labelId/:threadId?" element={<RequireAuth><MailApp /></RequireAuth>} />
        <Route path="/settings" element={<RequireAuth><AccountSettings /></RequireAuth>} />
        <Route path="/admin/*" element={<RequireAuth><AdminApp /></RequireAuth>} />
        <Route path="*" element={<Navigate to="/mail/inbox" replace />} />
      </Routes>
    </RealtimeProvider>
  );
}

export function App() {
  return (
    <AuthProvider>
      <ToastProvider>
        <AssistantProvider>
          <Routed />
        </AssistantProvider>
      </ToastProvider>
    </AuthProvider>
  );
}
