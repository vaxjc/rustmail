// Client for AI writing (/api/ai/write/… routes) and for the admin AI
// settings (/api/admin/ai). The writing routes only return text: nothing is sent on its own.

import { useEffect, useState } from "react";
import { ApiError, req } from "../../../api";
import { t } from "../ai.i18n";

// ---------- AI status for the user ----------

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

let statusPromise: Promise<AiStatus> | null = null;
const listeners = new Set<(s: AiStatus) => void>();

/** AI status (one request per page load; `refreshAiStatus` renews it). */
export function loadAiStatus(): Promise<AiStatus> {
  if (!statusPromise) {
    statusPromise = req<AiStatus>("GET", "/api/ai/status").catch(() => {
      statusPromise = null;
      return { available: false, reason: t("status.checkFailed"), features: { writing: false, triage: false, digest: false, assistant: false, meetings: false }, month_tokens: 0 };
    });
  }
  return statusPromise;
}

export function refreshAiStatus() {
  statusPromise = null;
  void loadAiStatus().then((s) => listeners.forEach((l) => l(s)));
}

export function useAiStatus(): AiStatus | null {
  const [s, setS] = useState<AiStatus | null>(null);
  useEffect(() => {
    let live = true;
    void loadAiStatus().then((v) => live && setS(v));
    listeners.add(setS);
    return () => {
      live = false;
      listeners.delete(setS);
    };
  }, []);
  return s;
}

/** Are the "AI for writing" buttons shown? */
export function useWritingAi(): boolean {
  const s = useAiStatus();
  return !!s?.available && !!s.features?.writing;
}

// ---------- Streaming (SSE over POST) ----------

export type StreamResult = { text: string; subject: string | null };

/**
 * POST that responds with SSE (`delta`, `subject`, `done`, `error`). Errors before starting
 * arrive as JSON with their code (409, 429, 502…) and are thrown as `ApiError`.
 */
export async function streamPost(
  path: string,
  body: unknown,
  on: { delta?: (t: string) => void; subject?: (s: string) => void },
  signal?: AbortSignal,
): Promise<StreamResult> {
  const res = await fetch(path, {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json", Accept: "text/event-stream" },
    body: JSON.stringify(body),
    signal,
  });
  if (!res.ok || !res.headers.get("content-type")?.startsWith("text/event-stream")) {
    let msg = `Error ${res.status}`;
    try {
      const j = (await res.json()) as { error?: string };
      if (j.error) msg = j.error;
    } catch {
      /* non-JSON body */
    }
    if (res.status === 401) window.dispatchEvent(new CustomEvent("rustmail:unauthorized"));
    throw new ApiError(res.status, msg);
  }
  const reader = res.body!.getReader();
  const dec = new TextDecoder();
  let buf = "";
  let text = "";
  let subject: string | null = null;
  let done: StreamResult | null = null;
  const handle = (block: string) => {
    let name = "message";
    let data = "";
    for (const line of block.split("\n")) {
      if (line.startsWith("event:")) name = line.slice(6).trim();
      else if (line.startsWith("data:")) data += line.slice(5).trimStart();
    }
    if (!data) return;
    const v = JSON.parse(data) as { text?: string; subject?: string | null; error?: string };
    if (name === "delta" && v.text) {
      text += v.text;
      on.delta?.(v.text);
    } else if (name === "subject" && v.subject) {
      subject = v.subject;
      on.subject?.(v.subject);
    } else if (name === "done") {
      done = { text: v.text ?? text, subject: v.subject ?? subject };
    } else if (name === "error") {
      throw new ApiError(502, v.error ?? t("stream.providerError"));
    }
  };
  for (;;) {
    const { value, done: end } = await reader.read();
    if (value) buf += dec.decode(value, { stream: true });
    let i: number;
    while ((i = buf.indexOf("\n\n")) >= 0) {
      const block = buf.slice(0, i).replace(/\r/g, "");
      buf = buf.slice(i + 2);
      handle(block);
    }
    if (end) break;
  }
  if (buf.trim()) handle(buf.replace(/\r/g, ""));
  if (!done) throw new ApiError(502, t("stream.cut"));
  return done;
}

// ---------- Writing routes ----------

export type RewriteMode = "formal" | "friendly" | "shorter" | "longer" | "proofread" | "bullets" | "translate" | "custom";

export type ComposeInput = {
  instruction: string;
  draft?: string;
  to?: string[];
  cc?: string[];
  subject?: string;
  thread_id?: string;
  reply_to_message_id?: string;
};

export type Summary = {
  overview: string;
  key_points: string[];
  decisions: string[];
  open_questions: { question: string; asked_by: string }[];
};
export type SummaryResult = { summary: Summary | null; fresh: boolean; cached?: boolean; message_id: string; created_at: number | null };

export type Translation = {
  language: string;
  detected_language: string;
  same_language: boolean;
  text: string;
  truncated?: boolean;
  cached?: boolean;
};

export type Meeting = { title: string; start: string; end: string; location: string; attendees: string[] };
export type Actions = {
  tasks: { text: string; due: string }[];
  meetings: Meeting[];
  deadlines: { text: string; date: string }[];
  cached?: boolean;
};

const enc = encodeURIComponent;

export const aiWrite = {
  compose: (b: ComposeInput, on: Parameters<typeof streamPost>[2], signal?: AbortSignal) => streamPost("/api/ai/write/compose", b, on, signal),
  rewrite: (
    b: { text: string; mode: RewriteMode; language?: string; instruction?: string },
    on: Parameters<typeof streamPost>[2],
    signal?: AbortSignal,
  ) => streamPost("/api/ai/write/rewrite", b, on, signal),
  quickReplies: (threadId: string, force = false) =>
    req<{ suggestions: string[]; message_id: string; cached: boolean }>("POST", `/api/ai/write/threads/${enc(threadId)}/quick-replies`, { force }),
  summary: (threadId: string) => req<SummaryResult>("GET", `/api/ai/write/threads/${enc(threadId)}/summary`),
  summarize: (threadId: string, force = false) => req<SummaryResult>("POST", `/api/ai/write/threads/${enc(threadId)}/summary`, { force }),
  translate: (messageId: string, language?: string, force = false) =>
    req<Translation>("POST", `/api/ai/write/messages/${enc(messageId)}/translate`, { language, force }),
  actions: (messageId: string, force = false) => {
    const d = new Date();
    const pad = (n: number) => String(n).padStart(2, "0");
    const now = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
    const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return req<Actions>("POST", `/api/ai/write/messages/${enc(messageId)}/actions`, { now, timezone, force });
  },
};

// ---------- Admin ----------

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
export type ProviderCatalogItem = {
  kind: ProviderKind;
  label: string;
  default_base_url: string;
  needs_key: boolean;
  default_model: string;
  default_fast_model: string;
};
export type AdminAi = {
  enabled: boolean;
  provider: ProviderView;
  features: AiFeatures;
  allow_user_keys: boolean;
  monthly_tokens_per_user: number;
  org_instructions: string;
  /** Days AI results are reused (0 = until the message changes). */
  cache_ttl_days: number;
  /** Total classification attempts when the provider fails (1–10). */
  triage_max_attempts: number;
  providers: ProviderCatalogItem[];
  transcription: TranscriptionView;
  usage: {
    since: number;
    users: { email: string; name: string; input_tokens: number; output_tokens: number; requests: number }[];
    features: { feature: string; tokens: number; requests: number }[];
  };
};
export type ProviderInput = { kind?: ProviderKind; base_url?: string; api_key?: string; clear_key?: boolean; model?: string; fast_model?: string };
export type AdminAiUpdate = {
  enabled?: boolean;
  provider?: ProviderInput;
  features?: Partial<AiFeatures>;
  allow_user_keys?: boolean;
  monthly_tokens_per_user?: number;
  org_instructions?: string;
  cache_ttl_days?: number;
  triage_max_attempts?: number;
  transcription?: TranscriptionInput;
};
/** Speech-to-text service for meeting transcripts (any OpenAI-compatible `/audio/transcriptions`). */
export type TranscriptionView = {
  enabled: boolean;
  base_url: string;
  model: string;
  has_key: boolean;
  key_hint: string;
  monthly_minutes_per_user: number;
  problem: string | null;
};
export type TranscriptionInput = Partial<{ enabled: boolean; base_url: string; api_key: string; clear_key: boolean; model: string; monthly_minutes_per_user: number }>;
export type ProviderTest = { ok: boolean; reply?: string; model?: string; error?: string; models: string[] };

export const adminAi = {
  get: () => req<AdminAi>("GET", "/api/admin/ai"),
  put: (b: AdminAiUpdate) => req<AdminAi>("PUT", "/api/admin/ai", b),
  test: (p: ProviderInput) => req<ProviderTest>("POST", "/api/admin/ai/test", p),
  models: (p: ProviderInput) => req<{ models: { id: string; name?: string }[] }>("POST", "/api/admin/ai/models", p),
  /** Transcribes a second of audio with the saved transcription settings. */
  testTranscription: () => req<{ ok: boolean; error?: string }>("POST", "/api/admin/ai/transcription/test"),
};
