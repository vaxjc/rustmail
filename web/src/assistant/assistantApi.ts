// RustMail Assistant client: conversations, SSE response (POST with fetch) and actions awaiting confirmation.

import { ApiError, req } from "../api";

export type AssistantContext = { kind: "thread" | "event"; id: string; label?: string };

export type Conversation = {
  id: string;
  title: string;
  created_at: number;
  updated_at: number;
  context: { kind: "thread" | "event"; id: string } | null;
  pending_actions: number;
};

export type ActionStatus = "pending" | "running" | "done" | "failed" | "cancelled" | "edited";
export type ActionPreview = {
  title: string;
  fields: { label: string; value: string }[];
  body: string | null;
  notes: string[];
  danger: boolean;
  can_edit: boolean;
};
export type PendingAction = { id: string; tool_use_id: string; tool: string; status: ActionStatus; preview: ActionPreview; result?: string | null };

export type HistoryMessage =
  | { id: number; role: "user"; text: string }
  | { id: number; role: "assistant"; text: string; tools: { id: string; name: string; title: string; status: string }[] };

export type AiStatus = {
  available: boolean;
  reason?: string;
  features: { writing: boolean; triage: boolean; digest: boolean; assistant: boolean; meetings: boolean };
};

/** Event from the assistant's SSE stream. */
export type StreamEvent =
  | { type: "start"; conversation_id: string }
  | { type: "text"; delta: string }
  | { type: "tool"; id: string; name: string; label: string; title: string }
  | { type: "tool_done"; id: string; name: string; ok: boolean; summary: string }
  | { type: "pending"; action: PendingAction }
  | { type: "action"; id: string; tool_use_id: string; status: ActionStatus; message: string }
  | { type: "draft"; draft_id: string }
  | { type: "notice"; kind: string; text: string }
  | { type: "error"; message: string }
  | { type: "done"; status: string };

const base = "/api/ai/assistant";

/** Shortcut to open and close the panel. */
export const SHORTCUT_LABEL = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘J" : "Ctrl+J";

export const assistantApi = {
  status: () => req<AiStatus>("GET", "/api/ai/status"),
  list: () => req<{ conversations: Conversation[] }>("GET", `${base}/conversations`),
  create: (context?: AssistantContext | null) =>
    req<{ conversation: Conversation }>("POST", `${base}/conversations`, { context: context ? { kind: context.kind, id: context.id } : null }),
  get: (id: string) =>
    req<{ conversation: Conversation; messages: HistoryMessage[]; actions: PendingAction[] }>("GET", `${base}/conversations/${encodeURIComponent(id)}`),
  rename: (id: string, title: string) => req<{ conversation: Conversation }>("PATCH", `${base}/conversations/${encodeURIComponent(id)}`, { title }),
  remove: (id: string) => req<{ ok: true }>("DELETE", `${base}/conversations/${encodeURIComponent(id)}`),
};

/** POST that responds with SSE: calls `onEvent` with each event until it finishes or is aborted. */
async function stream(path: string, body: unknown, onEvent: (e: StreamEvent) => void, signal: AbortSignal): Promise<void> {
  const res = await fetch(path, {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json", Accept: "text/event-stream" },
    body: JSON.stringify(body),
    signal,
  });
  if (!res.ok || !res.body) {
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
  const reader = res.body.getReader();
  const dec = new TextDecoder();
  let buf = "";
  const flush = (block: string) => {
    let name = "";
    let data = "";
    for (const line of block.split("\n")) {
      if (line.startsWith("event:")) name = line.slice(6).trim();
      else if (line.startsWith("data:")) data += line.slice(5).replace(/^ /, "");
    }
    if (!name || !data) return;
    try {
      onEvent({ type: name, ...(JSON.parse(data) as object) } as StreamEvent);
    } catch {
      /* unreadable event: ignored */
    }
  };
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buf += dec.decode(value, { stream: true }).replace(/\r\n/g, "\n");
    let i: number;
    while ((i = buf.indexOf("\n\n")) >= 0) {
      flush(buf.slice(0, i));
      buf = buf.slice(i + 2);
    }
  }
  if (buf.trim()) flush(buf);
}

export function sendMessage(
  convId: string,
  text: string,
  context: AssistantContext | null,
  onEvent: (e: StreamEvent) => void,
  signal: AbortSignal,
): Promise<void> {
  const body = {
    text,
    context: context ? { kind: context.kind, id: context.id } : null,
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    utc_offset: -new Date().getTimezoneOffset(),
  };
  return stream(`${base}/conversations/${encodeURIComponent(convId)}/messages`, body, onEvent, signal);
}

export function decideAction(id: string, decision: "confirm" | "cancel" | "edit", onEvent: (e: StreamEvent) => void, signal: AbortSignal): Promise<void> {
  return stream(`${base}/actions/${encodeURIComponent(id)}`, { decision }, onEvent, signal);
}
