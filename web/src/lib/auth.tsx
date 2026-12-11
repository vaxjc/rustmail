import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { api, type User } from "../api";
import { onLogout as onVaultLogout } from "../vault/store";
import { secApi, type LoginResult, type SecuritySummary } from "./securityApi";
import { setLocaleUser } from "./i18n";

type AuthState = {
  user: User | null;
  loading: boolean;
  /** 2-step verification status (and whether the organization requires it). */
  security: SecuritySummary | null;
  /** Password step. If the second step is missing, returns the methods and doesn't open a session. */
  login: (email: string, password: string) => Promise<LoginResult>;
  /** Any sign-in response from the server: if it includes a user, the session is open. */
  accept: (r: LoginResult) => void;
  logout: () => Promise<void>;
  /** To update the user after setup or when the name changes. */
  setUser: (u: User | null) => void;
  /** Requests `/auth/me` again (e.g. after turning on 2-step verification). */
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

  // Language saved per user (see lib/i18n): on sign-in, theirs is applied.
  const userId = user?.id ?? null;
  useEffect(() => setLocaleUser(userId), [userId]);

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
      // Vault: the unlocked key is forgotten on sign-out.
      onVaultLogout();
      setUser(null);
      setSecurity(null);
    }
  }, []);

  return <AuthCtx.Provider value={{ user, loading, security, login, accept, logout, setUser, refresh }}>{children}</AuthCtx.Provider>;
}

export function useAuth(): AuthState {
  const v = useContext(AuthCtx);
  if (!v) throw new Error("useAuth outside AuthProvider");
  return v;
}
