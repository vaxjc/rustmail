import { useCallback, useEffect, useRef, useState } from "react";
import { composeApi, type DraftInput, type Upload } from "../../api";
import { htmlToText } from "./html";

/** Draft as the interface edits it. */
export type Draft = {
  /** Draft id on the server (created on the first autosave). */
  id?: string;
  /** Sender; `null` = main address. */
  from: string | null;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  html: string;
  replyToMessageId?: string;
  attachments: Upload[];
  /** Signature currently inserted (interface only). */
  signatureId?: string | null;
};

export type SaveStatus = "idle" | "saving" | "saved" | "error";

const AUTOSAVE_MS = 1200;

function key(d: Draft): string {
  return JSON.stringify([d.from, d.to, d.cc, d.bcc, d.subject, d.html, d.replyToMessageId ?? null, d.attachments.map((a) => a.id)]);
}

export function draftInput(d: Draft): DraftInput {
  return {
    from: d.from,
    to: d.to,
    cc: d.cc,
    bcc: d.bcc,
    subject: d.subject,
    html: d.html,
    text: htmlToText(d.html),
    reply_to_message_id: d.replyToMessageId ?? null,
    attachments: d.attachments.map((a) => a.id),
  };
}

/**
 * Autosave on the server: creates the draft on the first change and updates it (debounced) while
 * typing. `flush` saves what's pending right away (before sending or closing). On unmount or when the
 * tab closes, what's pending is saved anyway.
 */
export function useDraftSync(draft: Draft, onId: (id: string) => void) {
  const latest = useRef(draft);
  latest.current = draft;
  const idRef = useRef<string | undefined>(draft.id);
  if (draft.id && !idRef.current) idRef.current = draft.id;
  // What's already on the server (or the initial state if there's no draft yet: nothing is saved without changes).
  const savedKey = useRef(key(draft));
  const running = useRef<Promise<void> | null>(null);
  const closed = useRef(false);
  const timer = useRef<number | null>(null);
  const [status, setStatus] = useState<SaveStatus>(draft.id ? "saved" : "idle");
  const onIdRef = useRef(onId);
  onIdRef.current = onId;

  const saveOnce = useCallback(async (force: boolean) => {
    const d = latest.current;
    const k = key(d);
    if (k === savedKey.current && (idRef.current || !force)) return;
    setStatus("saving");
    try {
      const input = draftInput(d);
      if (idRef.current) await composeApi.updateDraft(idRef.current, input);
      else {
        const r = await composeApi.createDraft(input);
        idRef.current = r.draft.id;
        onIdRef.current(r.draft.id);
      }
      savedKey.current = k;
      setStatus("saved");
    } catch (e) {
      setStatus("error");
      throw e;
    }
  }, []);

  /** Saves what's pending right away (serialized with a save in progress). `force` creates the draft even without changes. */
  const flush = useCallback(
    async (force = false): Promise<string> => {
      if (timer.current) window.clearTimeout(timer.current);
      timer.current = null;
      for (let i = 0; i < 5; i++) {
        if (running.current) await running.current.catch(() => {});
        if (key(latest.current) === savedKey.current && (idRef.current || !force)) break;
        const p = saveOnce(force);
        running.current = p;
        try {
          await p;
        } finally {
          if (running.current === p) running.current = null;
        }
      }
      return idRef.current ?? "";
    },
    [saveOnce],
  );

  const k = key(draft);
  useEffect(() => {
    if (closed.current || k === savedKey.current) return;
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      timer.current = null;
      if (!closed.current) void flush().catch(() => {});
    }, AUTOSAVE_MS);
  }, [k, flush]);

  // On unmount (switching conversation, closing the window) and when the tab closes.
  useEffect(() => {
    const onHide = () => {
      if (closed.current || key(latest.current) === savedKey.current) return;
      const id = idRef.current;
      const body = JSON.stringify(draftInput(latest.current));
      void fetch(id ? `/api/mail/drafts/${encodeURIComponent(id)}` : "/api/mail/drafts", {
        method: id ? "PUT" : "POST",
        headers: { "Content-Type": "application/json" },
        credentials: "same-origin",
        body,
        keepalive: body.length < 60_000,
      }).catch(() => {});
      savedKey.current = key(latest.current);
    };
    window.addEventListener("pagehide", onHide);
    return () => {
      window.removeEventListener("pagehide", onHide);
      if (timer.current) window.clearTimeout(timer.current);
      if (!closed.current && key(latest.current) !== savedKey.current) void flush().catch(() => {});
    };
  }, [flush]);

  /** Already sent or discarded: don't save again. */
  const markClosed = useCallback(() => {
    closed.current = true;
    if (timer.current) window.clearTimeout(timer.current);
  }, []);

  /** Discards: deletes the draft from the server (and its attachments). */
  const discard = useCallback(async () => {
    markClosed();
    if (running.current) await running.current.catch(() => {});
    if (idRef.current) await composeApi.deleteDraft(idRef.current).catch(() => {});
    else for (const a of latest.current.attachments) void composeApi.deleteUpload(a.id).catch(() => {});
  }, [markClosed]);

  const dirty = k !== savedKey.current;
  return { status, flush, markClosed, discard, dirty, id: () => idRef.current };
}
