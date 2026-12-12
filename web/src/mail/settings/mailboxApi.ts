// Mailbox management API client: preferences, labels, filters, blocks, forwarding,
// auto-reply and conversation state (snooze, mute, important).
import { req, type Label } from "../../api";
import { getLocale } from "../../lib/i18n";

export type Density = "default" | "comfortable" | "compact";
export type ReadingPane = "none" | "right" | "below";
export type InboxType = "default" | "important_first" | "unread_first" | "starred_first";

export type MailPrefs = {
  page_size: 25 | 50 | 100;
  conversation_view: boolean;
  density: Density;
  reading_pane: ReadingPane;
  inbox_type: InboxType;
  inbox_tabs: boolean;
  notifications_tab: boolean;
  importance_markers: boolean;
  keyboard_shortcuts: boolean;
  show_snippets: boolean;
  desktop_notifications: boolean;
  time_format: "auto" | "24h" | "12h";
};

export const DEFAULT_PREFS: MailPrefs = {
  page_size: 50,
  conversation_view: true,
  density: "default",
  reading_pane: "none",
  inbox_type: "default",
  inbox_tabs: true,
  notifications_tab: true,
  importance_markers: true,
  keyboard_shortcuts: true,
  show_snippets: true,
  desktop_notifications: false,
  time_format: "auto",
};

export type LabelVisibility = "show" | "hide" | "unread";

export type SizeOp = "larger" | "smaller";
export type CondField = "header" | "from" | "to" | "subject" | "body";
export type CondOp = "contains" | "not_contains" | "equals" | "matches" | "not_matches" | "exists" | "not_exists";
/** Advanced condition: any header, exact values and regular expressions. */
export type FilterCondition = { field: CondField; header?: string; op: CondOp; value?: string };
export type FilterCriteria = {
  from?: string;
  to?: string;
  subject?: string;
  has_words?: string;
  not_words?: string;
  has_attachment?: boolean;
  size_op?: SizeOp | null;
  size_bytes?: number | null;
  conditions?: FilterCondition[];
};
export type FilterActions = {
  archive?: boolean;
  mark_read?: boolean;
  star?: boolean;
  label_id?: string | null;
  forward_to?: string | null;
  delete?: boolean;
  never_spam?: boolean;
  important?: boolean;
  /** Don't apply the filters after this one. */
  stop?: boolean;
};
export type MailFilter = { id: string; criteria: FilterCriteria; actions: FilterActions; created_at: number; position: number };

export type Blocked = { id: string; address: string; created_at: number };

export type ForwardingAddress = {
  id: string;
  address: string;
  status: "pending" | "verified";
  created_at: number;
  verified_at: number | null;
  last_sent_at: number | null;
};
export type Disposition = "keep" | "read" | "archive" | "trash";
export type Forwarding = { enabled: boolean; address: string | null; disposition: Disposition; addresses: ForwardingAddress[] };

export type Vacation = {
  enabled: boolean;
  starts_at: number | null;
  /** Exclusive: 0:00 of the day after the last day. */
  ends_at: number | null;
  subject: string;
  html: string;
  text: string;
  contacts_only: boolean;
  internal_only: boolean;
};

export type ThreadStateAction = "snooze" | "unsnooze" | "mute" | "unmute" | "important" | "unimportant" | "move_to";

const id = encodeURIComponent;

export const mbox = {
  prefs: () => req<{ prefs: MailPrefs }>("GET", "/api/mail/prefs"),
  savePrefs: (p: Partial<MailPrefs>) => req<{ prefs: MailPrefs }>("PUT", "/api/mail/prefs", p),

  labels: () => req<{ labels: Label[] }>("GET", "/api/mail/labels"),
  createLabel: (b: { name: string; color?: string | null; visibility?: LabelVisibility }) => req<{ label: Label }>("POST", "/api/mail/labels", b),
  updateLabel: (labelId: string, b: { name?: string; color?: string | null; visibility?: LabelVisibility }) =>
    req<{ label: Label }>("PATCH", `/api/mail/labels/${id(labelId)}`, b),
  deleteLabel: (labelId: string) => req<{ ok: true }>("DELETE", `/api/mail/labels/${id(labelId)}`),

  threadState: (thread_ids: string[], action: ThreadStateAction, extra?: { until?: number; label_id?: string }) =>
    req<{ ok: true; updated: number }>("POST", "/api/mail/threads/state", { thread_ids, action, ...extra }),

  filters: () => req<{ filters: MailFilter[] }>("GET", "/api/mail/filters"),
  createFilter: (b: { criteria: FilterCriteria; actions: FilterActions; apply_existing?: boolean }) =>
    req<{ filter: MailFilter; applied: number }>("POST", "/api/mail/filters", b),
  updateFilter: (filterId: string, b: { criteria: FilterCriteria; actions: FilterActions; apply_existing?: boolean }) =>
    req<{ filter: MailFilter; applied: number }>("PATCH", `/api/mail/filters/${id(filterId)}`, b),
  deleteFilter: (filterId: string) => req<{ ok: true }>("DELETE", `/api/mail/filters/${id(filterId)}`),
  previewFilter: (criteria: FilterCriteria) =>
    req<{ count: number; threads: { id: string; subject: string | null }[] }>("POST", "/api/mail/filters/preview", { criteria }),

  blocked: () => req<{ blocked: Blocked[] }>("GET", "/api/mail/blocked"),
  block: (address: string, move_existing = true) => req<{ blocked: Blocked; moved: number }>("POST", "/api/mail/blocked", { address, move_existing }),
  unblock: (blockId: string) => req<{ ok: true }>("DELETE", `/api/mail/blocked/${id(blockId)}`),

  forwarding: () => req<Forwarding>("GET", "/api/mail/forwarding"),
  saveForwarding: (b: { enabled: boolean; address: string | null; disposition: Disposition }) => req<Forwarding>("PUT", "/api/mail/forwarding", b),
  addForwardingAddress: (address: string) => req<Forwarding>("POST", "/api/mail/forwarding/addresses", { address }),
  verifyForwardingAddress: (addrId: string, code: string) => req<Forwarding>("POST", `/api/mail/forwarding/addresses/${id(addrId)}/verify`, { code }),
  resendForwardingCode: (addrId: string) => req<Forwarding>("POST", `/api/mail/forwarding/addresses/${id(addrId)}/resend`),
  deleteForwardingAddress: (addrId: string) => req<Forwarding>("DELETE", `/api/mail/forwarding/addresses/${id(addrId)}`),

  vacation: () => req<{ vacation: Vacation; active: boolean }>("GET", "/api/mail/vacation"),
  saveVacation: (v: Vacation) => req<{ vacation: Vacation; active: boolean }>("PUT", "/api/mail/vacation", v),
};

/** Turns a search (`from:ana subject:invoice has:attachment words -exclude`) into filter criteria. */
export function criteriaFromSearch(q: string): FilterCriteria {
  const c: FilterCriteria = {};
  const words: string[] = [];
  const not: string[] = [];
  const toks = q.match(/(?:[^\s"]+:"[^"]*"|"[^"]*"|\S)+/g) ?? [];
  const add = (cur: string | undefined, v: string) => (cur ? `${cur} ${v}` : v);
  for (const raw of toks) {
    const tok = raw.trim();
    const m = /^(-?)([a-z]+):(.+)$/i.exec(tok);
    const val = (v: string) => (/\s/.test(v.replace(/^"|"$/g, "")) ? `"${v.replace(/^"|"$/g, "")}"` : v.replace(/^"|"$/g, ""));
    if (tok.startsWith("-") && !m) {
      not.push(tok.slice(1));
      continue;
    }
    if (m && !m[1]) {
      const op = m[2].toLowerCase();
      const v = m[3];
      if (op === "from") c.from = add(c.from, val(v));
      else if (op === "to") c.to = add(c.to, val(v));
      else if (op === "subject") c.subject = add(c.subject, val(v));
      else if (op === "has" && v.toLowerCase() === "attachment") c.has_attachment = true;
      else if (["in", "is", "label", "after", "before"].includes(op)) continue; // not filter criteria
      else words.push(tok);
      continue;
    }
    words.push(tok);
  }
  if (words.length) c.has_words = words.join(" ");
  if (not.length) c.not_words = not.join(" ");
  return c;
}

/** Labels as a tree from "Parent/Child" names. */
export type LabelNode = { label: Label; depth: number; leaf: string; children: LabelNode[] };
export function labelTree(labels: Label[]): LabelNode[] {
  const sorted = [...labels].sort((a, b) => a.name.localeCompare(b.name, getLocale(), { sensitivity: "base" }));
  const byName = new Map<string, LabelNode>();
  const roots: LabelNode[] = [];
  for (const l of sorted) {
    const parts = l.name.split("/");
    const node: LabelNode = { label: l, depth: parts.length - 1, leaf: parts[parts.length - 1], children: [] };
    byName.set(l.name.toLowerCase(), node);
    const parent = parts.length > 1 ? byName.get(parts.slice(0, -1).join("/").toLowerCase()) : undefined;
    if (parent) parent.children.push(node);
    else {
      node.depth = 0;
      node.leaf = l.name;
      roots.push(node);
    }
  }
  return roots;
}

/** Flattened tree in reading order. */
export function flattenTree(nodes: LabelNode[]): LabelNode[] {
  return nodes.flatMap((n) => [n, ...flattenTree(n.children)]);
}

export const LABEL_COLORS = ["#6d5dfc", "#0d9488", "#db2777", "#ea580c", "#2563eb", "#65a30d", "#9333ea", "#64748b", "#dc2626", "#ca8a04", "#0891b2", "#4f46e5"];
