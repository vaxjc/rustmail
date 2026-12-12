// Client for AI organizing and notifications (/api/ai/organize/...) and for the user's AI status/settings.
import { req } from "../../../api";

export type Priority = "alta" | "normal" | "baja";

export type TriageInfo = {
  priority: Priority | null;
  category: string | null;
  summary: string | null;
  needs_reply: boolean;
  deadline: string | null;
};

export type RuleActions = {
  label_id?: string | null;
  archive?: boolean;
  mark_read?: boolean;
  star?: boolean;
  important?: boolean;
  notify?: boolean;
};

export type AiRule = { id: string; condition: string; actions: RuleActions; enabled: boolean; created_at: number };

export type OrganizeSettings = {
  auto_label: boolean;
  notify_only_important: boolean;
  followup_days: number;
  triage_bulk: boolean;
};

export type Followup = {
  message_id: string;
  thread_id: string;
  subject: string | null;
  to: string[];
  sent_at: number;
  days: number;
  reason: string | null;
};

/** Structured summary data (the same the model receives). */
export type DigestItem = { thread_id: string; subject: string | null; from?: string; summary: string | null; deadline?: string };
export type DigestEvent = { title: string; start: string; end: string; location: string | null; meet: boolean };
export type DigestData = {
  received: number;
  important: DigestItem[];
  needs_reply: DigestItem[];
  deadlines: DigestItem[];
  events: DigestEvent[];
  followups: Followup[];
};

export type CleanupSender = { address: string; name: string | null; count: number; unread: number; last_at: number };

export type AiFeatures = { writing: boolean; triage: boolean; digest: boolean; assistant: boolean; meetings: boolean };

export type AiStatus = {
  available: boolean;
  reason?: string;
  features: AiFeatures;
  provider?: string;
  model?: string;
  own_key?: boolean;
  month_tokens: number;
  monthly_limit?: number;
};

export type ProviderKind = "anthropic" | "openai" | "openrouter" | "ollama" | "compatible";

export type ProviderView = {
  kind: ProviderKind;
  base_url: string;
  default_base_url: string;
  model: string;
  fast_model: string;
  effective_model: string;
  effective_fast_model: string;
  has_key: boolean;
  key_hint: string;
  problem: string | null;
};

export type ProviderCatalog = {
  kind: ProviderKind;
  label: string;
  default_base_url: string;
  needs_key: boolean;
  default_model: string;
  default_fast_model: string;
};

export type UserAiSettings = {
  disabled: boolean;
  own: ProviderView | null;
  triage: boolean;
  digest: boolean;
  digest_hour: number;
  /** IANA time zone for the summary and dates; `null` until it's saved. */
  timezone: string | null;
  instructions: string;
  allow_user_keys: boolean;
  org_enabled: boolean;
  org_features: AiFeatures;
  providers: ProviderCatalog[];
};

export type ProviderInput = {
  kind?: ProviderKind;
  base_url?: string;
  api_key?: string;
  clear_key?: boolean;
  model?: string;
  fast_model?: string;
};

export type ProviderTest = { ok: boolean; reply?: string; model?: string; error?: string; models: string[] };
export type ModelInfo = { id: string; name?: string };

const B = "/api/ai/organize";

export const organize = {
  status: () => req<AiStatus>("GET", "/api/ai/status"),
  userSettings: () => req<UserAiSettings>("GET", "/api/ai/settings"),
  saveUserSettings: (b: Partial<Omit<UserAiSettings, "own">> & { own?: ProviderInput | null }) => req<UserAiSettings>("PUT", "/api/ai/settings", b),
  testProvider: (b?: ProviderInput) => req<ProviderTest>("POST", "/api/ai/settings/test", b ?? {}),
  listModels: (b?: ProviderInput) => req<{ models: ModelInfo[] }>("POST", "/api/ai/settings/models", b ?? {}),

  settings: () => req<OrganizeSettings>("GET", `${B}/settings`),
  saveSettings: (b: Partial<OrganizeSettings>) => req<OrganizeSettings>("PUT", `${B}/settings`, b),
  threads: (ids: string[]) => req<{ threads: Record<string, TriageInfo> }>("GET", `${B}/threads?ids=${encodeURIComponent(ids.join(","))}`),
  notify: (since?: number) => req<{ now: number; items: { thread_id: string; subject: string | null; from: string; summary: string | null; priority: Priority | null }[] }>(
    "GET",
    `${B}/notify${since !== undefined ? `?since=${since}` : ""}`,
  ),
  backfill: (limit = 25) => req<{ queued: number }>("POST", `${B}/triage/backfill`, { limit }),
  rules: () => req<{ rules: AiRule[] }>("GET", `${B}/rules`),
  createRule: (b: { condition: string; actions: RuleActions; enabled?: boolean }) => req<{ rule: AiRule }>("POST", `${B}/rules`, b),
  updateRule: (id: string, b: { condition?: string; actions?: RuleActions; enabled?: boolean }) => req<{ rule: AiRule }>("PATCH", `${B}/rules/${encodeURIComponent(id)}`, b),
  deleteRule: (id: string) => req<{ ok: true }>("DELETE", `${B}/rules/${encodeURIComponent(id)}`),
  previewRule: (condition: string) =>
    req<{ results: { message_id: string; thread_id: string; from: string; subject: string; matches: boolean }[] }>("POST", `${B}/rules/preview`, { condition }),
  digest: () => req<{ digest: { day: string; status: string; reason: string | null; content: string | null; created_at: number } | null; hour: number }>("GET", `${B}/digest`),
  digestNow: (deliver = false) => req<{ content: string; delivered: boolean; data?: DigestData }>("POST", `${B}/digest/now`, { deliver }),
  followups: () => req<{ followups: Followup[]; days: number }>("GET", `${B}/followups`),
  scanFollowups: () => req<{ checked: number; found: number; followups: Followup[] }>("POST", `${B}/followups/scan`),
  dismissFollowup: (id: string) => req<{ ok: true }>("POST", `${B}/followups/${encodeURIComponent(id)}/dismiss`),
  search: (q: string) => req<{ query: string; explanation: string }>("POST", `${B}/search`, { q }),
  cleanup: () => req<{ senders: CleanupSender[] }>("GET", `${B}/cleanup`),
  archiveSender: (address: string) => req<{ archived: number; threads: number }>("POST", `${B}/cleanup/archive`, { address }),
  /** Mail filter (existing API): skip Inbox for a sender. */
  createArchiveFilter: (from: string) =>
    req<{ filter: { id: string }; applied: number }>("POST", "/api/mail/filters", { criteria: { from }, actions: { archive: true }, apply_existing: true }),
  deleteFilter: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/filters/${encodeURIComponent(id)}`),
};
