// Transcription inside the call: the host's start/stop button, the banner everyone sees, and the
// consent question each participant answers for their own voice.
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { Captions, CircleStop, Mic, MicOff } from "lucide-react";
import { Dialog } from "../lib/ui";
import { getLocale, LOCALES } from "../lib/i18n/core";
import type { Meeting } from "./useMeeting";
import { transcriptsApi, type TranscriptionStatus } from "./transcriptsApi";
import { templateName } from "./templates";
import { useT } from "./transcripts.i18n";

/** Languages offered for the transcription (the service also detects it on its own). */
const LANGS = ["", ...LOCALES, "ca", "eu", "gl", "ja", "ko", "ru", "uk", "sv", "da", "no", "fi", "tr", "ar", "hi"];

function langName(code: string): string {
  try {
    return new Intl.DisplayNames([getLocale()], { type: "language" }).of(code) ?? code;
  } catch {
    return code;
  }
}

/** Call-bar button (hosts): start, or stop when it's running. */
export function TranscriptButton({ m }: { m: Meeting }) {
  const tr = useT();
  const [status, setStatus] = useState<TranscriptionStatus | null>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (m.role !== "host") return;
    transcriptsApi.status().then(setStatus).catch(() => setStatus(null));
  }, [m.role]);
  if (m.role !== "host" || !status) return null;
  const active = !!m.transcript;
  if (!active && !status.available) return null;
  return (
    <>
      <button
        type="button"
        className={`round-btn${active ? " rec-on" : ""}`}
        aria-label={active ? tr("call.stop") : tr("call.start")}
        title={active ? tr("call.stop") : tr("call.start")}
        aria-pressed={active}
        onClick={() => {
          if (!active) setOpen(true);
          else if (confirm(tr("call.stopConfirm"))) m.stopTranscript();
        }}
      >
        {active ? <CircleStop size={22} /> : <Captions size={22} />}
      </button>
      {open && <StartDialog status={status} onClose={() => setOpen(false)} onStart={(tpl, lang) => (m.startTranscript(tpl, lang), setOpen(false))} />}
    </>
  );
}

function StartDialog({ status, onClose, onStart }: { status: TranscriptionStatus; onClose: () => void; onStart: (tpl: string, lang: string) => void }) {
  const tr = useT();
  const [tpl, setTpl] = useState(status.templates[0]?.id ?? "general");
  const [lang, setLang] = useState<string>(getLocale());
  const groups = [
    { label: tr("tpl.groupBuiltin"), items: status.templates.filter((x) => x.builtin) },
    { label: tr("tpl.groupOrg"), items: status.templates.filter((x) => x.org) },
    { label: tr("tpl.groupMine"), items: status.templates.filter((x) => x.mine) },
  ].filter((g) => g.items.length);
  const chosen = status.templates.find((x) => x.id === tpl);
  return (
    <Dialog
      title={tr("call.startTitle")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {tr("action.cancel")}
          </button>
          <button type="button" className="btn primary" onClick={() => onStart(tpl, lang)}>
            {tr("call.startButton")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{tr("call.template")}</span>
        <select value={tpl} onChange={(e) => setTpl(e.target.value)}>
          {groups.map((g) => (
            <optgroup key={g.label} label={g.label}>
              {g.items.map((x) => (
                <option key={x.id} value={x.id}>
                  {templateName(tr, x)}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
      </label>
      {chosen && !chosen.builtin && chosen.instructions && <p className="muted small">{chosen.instructions}</p>}
      <label className="field">
        <span>{tr("call.language")}</span>
        <select value={lang} onChange={(e) => setLang(e.target.value)}>
          {LANGS.map((c) => (
            <option key={c || "auto"} value={c}>
              {c ? langName(c) : tr("call.autoLanguage")}
            </option>
          ))}
        </select>
      </label>
      <p className="muted small">{tr("call.startNote")}</p>
      {status.minutes_limit > 0 && <p className="muted small">{tr("call.minutes", { used: status.minutes_used, limit: status.minutes_limit })}</p>}
      <p className="small">
        <Link to="/meet/transcripts" target="_blank">
          {tr("call.manageTemplates")}
        </Link>
      </p>
    </Dialog>
  );
}

/** Visible to everyone while the call is transcribed, with one's own state and the way to change it. */
export function TranscriptBanner({ m }: { m: Meeting }) {
  const tr = useT();
  const t = m.transcript;
  if (!t) return null;
  const recCount = m.participants.filter((p) => p.rec).length;
  return (
    <div className="space-banner rec-banner" role="status">
      <span className="rec-dot" aria-hidden />
      <span>{tr("call.banner", { name: t.by, count: recCount })}</span>
      {t.consent === true ? (
        <button type="button" className="btn text small" onClick={() => m.consentTranscript(false)}>
          <MicOff size={14} /> {tr("call.exclude")}
        </button>
      ) : t.consent === false ? (
        <button type="button" className="btn text small" onClick={() => m.consentTranscript(true)}>
          <Mic size={14} /> {tr("call.include")}
        </button>
      ) : null}
    </div>
  );
}

/** Asked to each person (guests too) when a transcription starts or when they arrive during one. */
export function ConsentDialog({ m }: { m: Meeting }) {
  const tr = useT();
  const t = m.transcript;
  if (!t || t.consent !== null) return null;
  return (
    <Dialog
      title={tr("consent.title")}
      onClose={() => m.consentTranscript(false)}
      footer={
        <>
          <button type="button" className="btn text" onClick={() => m.consentTranscript(false)}>
            {tr("consent.deny")}
          </button>
          <button type="button" className="btn primary" onClick={() => m.consentTranscript(true)}>
            {tr("consent.allow")}
          </button>
        </>
      }
    >
      <p>{tr("consent.text", { name: t.by })}</p>
      <p className="muted small">{tr("consent.privacy")}</p>
    </Dialog>
  );
}
