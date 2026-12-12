// Meeting transcripts: types and calls (server: src/api/meet_transcripts.rs).
import { req } from "../api";

export type Section = { key: string; title: string; hint: string };
export type Template = { id: string; name: string; instructions: string; sections: Section[]; builtin: boolean; org: boolean; mine: boolean };
export type TemplateInput = { name: string; instructions: string; sections: { title: string; hint?: string }[]; org?: boolean };

export type TranscriptionStatus = {
  available: boolean;
  reason: string | null;
  minutes_used: number;
  minutes_limit: number;
  templates: Template[];
};

export type TranscriptSummary = {
  id: string;
  room_code: string;
  title: string;
  started_by: { id: string; name: string };
  mine: boolean;
  started_at: number;
  ended_at: number | null;
  duration_ms: number;
  status: "live" | "processing" | "ready";
  language: string;
  template_id: string;
  analysis_status: "none" | "pending" | "done" | "error";
  summary: string | null;
  speakers?: string[];
};

export type Speaker = { key: string; name: string; user_id: string | null; email: string | null };
export type Segment = { speaker: string; start_ms: number; end_ms: number; text: string };
export type SpeakerStats = {
  key: string;
  talk_ms: number;
  share: number;
  turns: number;
  longest_ms: number;
  words: number;
  wpm: number | null;
  questions: number;
  interruptions: number;
};
export type Stats = {
  duration_ms: number;
  talk_ms: number;
  silence_ms: number;
  overlap_ms: number;
  turns: number;
  balance: number | null;
  speakers: SpeakerStats[];
  bucket_ms: number;
  buckets: number[][];
};
export type ActionItem = { text: string; owner: string | null; due: string | null };
export type Analysis = {
  title: string;
  summary: string;
  sections: { key: string; title?: string; items: string[] }[];
  decisions: string[];
  action_items: ActionItem[];
  topics: { name: string; start_ms: number | null; end_ms: number | null }[];
  sentiment: { speaker: string; tone: string; note: string }[];
  highlights: { at_ms: number | null; speaker: string; quote: string }[];
};
export type SavedAnalysis = {
  template_id: string;
  template_name: string;
  builtin: boolean;
  model: string;
  created_at: number;
  by: string | null;
  analysis: Analysis;
};
export type Transcript = Omit<TranscriptSummary, "speakers"> & {
  speakers: Speaker[];
  segments: Segment[];
  stats: Stats;
  /** When each person was speaking: `[speaker, start_ms, end_ms]`. */
  talk: [string, number, number][];
  analysis: Analysis | null;
  analysis_model: string | null;
  /** Every analysis made so far, one per template (oldest first). */
  analyses: SavedAnalysis[];
  analysis_error: string | null;
  chunks: { pending: number; failed: number; skipped: number; done: number };
  can_delete: boolean;
  template: Template | null;
};

const enc = encodeURIComponent;

export const transcriptsApi = {
  status: () => req<TranscriptionStatus>("GET", "/api/meet/transcription/status"),
  list: () => req<{ transcripts: TranscriptSummary[] }>("GET", "/api/meet/transcripts"),
  get: (id: string) => req<Transcript>("GET", `/api/meet/transcripts/${enc(id)}`),
  rename: (id: string, title: string) => req<{ ok: true; title: string }>("PATCH", `/api/meet/transcripts/${enc(id)}`, { title }),
  remove: (id: string) => req<{ ok: true }>("DELETE", `/api/meet/transcripts/${enc(id)}`),
  analyze: (id: string, template_id?: string) => req<{ ok: true }>("POST", `/api/meet/transcripts/${enc(id)}/analyze`, { template_id: template_id ?? null }),
  templates: () => req<{ templates: Template[] }>("GET", "/api/meet/templates"),
  createTemplate: (t: TemplateInput) => req<{ template: Template }>("POST", "/api/meet/templates", t),
  updateTemplate: (id: string, t: TemplateInput) => req<{ template: Template }>("PUT", `/api/meet/templates/${enc(id)}`, t),
  deleteTemplate: (id: string) => req<{ ok: true }>("DELETE", `/api/meet/templates/${enc(id)}`),
};

/** `m:ss` or `h:mm:ss`. */
export function clock(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}
