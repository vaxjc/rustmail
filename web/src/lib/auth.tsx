import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { api, type User } from "../api";
import { onLogout as onVaultLogout } from "../vault/store";
import { secApi, type LoginResult, type SecuritySummary } from "./securityApi";

type AuthState = {
  user: User | null;
  loading: boolean;
  /** Estado de la verificación en dos pasos (y si la organización la exige). */
  security: SecuritySummary | null;
  /** Paso de la contraseña. Si falta el segundo paso, devuelve los métodos y no abre sesión. */
  login: (email: string, password: string) => Promise<LoginResult>;
  /** Cualquier respuesta de inicio de sesión del servidor: si trae usuario, la sesión queda abierta. */
  accept: (r: LoginResult) => void;
  logout: () => Promise<void>;
  /** Para actualizar el usuario tras la instalación o al cambiar el nombre. */
  setUser: (u: User | null) => void;
  /** Vuelve a pedir `/auth/me` (p. ej. tras activar la verificación en dos pasos). */
  refresh: () => Promise<void>;
};

const AuthCtx = createContext<AuthState | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<User | null>(null);
  const [security, setSecurity] = useState<SecuritySummary | null>(null);
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(async () => {
    try {
      const r = await secApi.me();
      setUser(r.user);
      setSecurity(r.security ?? null);
    } catch {
      setUser(null);
      setSecurity(null);
    }
  }, []);

  useEffect(() => {
    void refresh().finally(() => setLoading(false));
    const onUnauthorized = () => setUser(null);
    window.addEventListener("rustmail:unauthorized", onUnauthorized);
    return () => window.removeEventListener("rustmail:unauthorized", onUnauthorized);
  }, [refresh]);

  const accept = useCallback((r: LoginResult) => {
    if ("user" in r) {
      setSecurity(r.security ?? null);
      setUser(r.user);
    }
  }, []);

  const login = useCallback(
    async (email: string, password: string) => {
      const r = await secApi.login(email, password);
      accept(r);
      return r;
    },
    [accept],
  );

  const logout = useCallback(async () => {
    try {
      await api.logout();
    } finally {
      // Bóveda: la clave desbloqueada se olvida al salir.
      onVaultLogout();
      setUser(null);
      setSecurity(null);
    }
  }, []);

  return <AuthCtx.Provider value={{ user, loading, security, login, accept, logout, setUser, refresh }}>{children}</AuthCtx.Provider>;
}

export function useAuth(): AuthState {
  const v = useContext(AuthCtx);
  if (!v) throw new Error("useAuth fuera de AuthProvider");
  return v;
}
