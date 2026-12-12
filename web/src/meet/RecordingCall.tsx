// Recording inside the call: the host's record/stop button, the banner everyone sees and the consent
// question each participant answers for themselves.
import "./live.css";
import { useState } from "react";
import { Circle, CircleStop, Eye, EyeOff } from "lucide-react";
import { Dialog } from "../lib/ui";
import type { Meeting } from "./useMeeting";
import { canRecordCall } from "./callRecorder";
import { useT as useCommon } from "./i18n";
import { useT } from "./live.i18n";

/** Call-bar button (hosts with an account, in a browser that can record). */
export function RecordButton({ m, signedIn }: { m: Meeting; signedIn: boolean }) {
  const lt = useT();
  const tr = useCommon();
  const [asking, setAsking] = useState(false);
  const active = !!m.recording;
  if (m.role !== "host" || !signedIn) return null;
  if (!active && !canRecordCall()) return null;
  return (
    <>
      <button
        type="button"
        className={`round-btn${active ? " rec-on" : ""}`}
        aria-label={active ? lt("rec.stop") : lt("rec.start")}
        title={active ? lt("rec.stop") : lt("rec.start")}
        aria-pressed={active}
        onClick={() => {
          if (!active) setAsking(true);
          else if (confirm(lt("rec.stopConfirm"))) m.stopRecording();
        }}
      >
        {active ? <CircleStop size={22} /> : <Circle size={22} />}
      </button>
      {asking && (
        <Dialog
          title={lt("rec.startTitle")}
          onClose={() => setAsking(false)}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => setAsking(false)}>
                {tr("action.cancel")}
              </button>
              <button
                type="button"
                className="btn primary"
                onClick={() => {
                  m.startRecording();
                  setAsking(false);
                }}
              >
                {lt("rec.startButton")}
              </button>
            </>
          }
        >
          <p>{lt("rec.startText")}</p>
          <p className="muted small">{lt("rec.startNote")}</p>
        </Dialog>
      )}
    </>
  );
}

/** The answer of this participant: what they chose here, or what the server remembers. */
function myConsent(m: Meeting): boolean | null {
  if (!m.recording) return null;
  if (m.recording.consent !== null) return m.recording.consent;
  return m.participants.find((p) => p.id === m.selfId)?.in_recording ?? null;
}

/** Visible to everyone while the call is recorded. */
export function RecordingBanner({ m }: { m: Meeting }) {
  const lt = useT();
  const r = m.recording;
  if (!r) return null;
  const consent = myConsent(m);
  return (
    <div className="space-banner rec-banner rec-banner-2" role="status">
      <span className="rec-dot" aria-hidden />
      <span>{r.mine ? lt("rec.bannerMine") : lt("rec.banner", { name: r.by })}</span>
      {!r.mine && consent === true && (
        <button type="button" className="btn text small" onClick={() => m.recordingConsent(false)}>
          <EyeOff size={14} /> {lt("rec.exclude")}
        </button>
      )}
      {!r.mine && consent === false && (
        <button type="button" className="btn text small" onClick={() => m.recordingConsent(true)}>
          <Eye size={14} /> {lt("rec.include")}
        </button>
      )}
    </div>
  );
}

/** Asked to each person (guests too) when a recording starts or when they arrive during one. */
export function RecordingConsent({ m }: { m: Meeting }) {
  const lt = useT();
  const r = m.recording;
  if (!r || r.mine || myConsent(m) !== null) return null;
  return (
    <Dialog
      title={lt("rec.consentTitle")}
      onClose={() => m.recordingConsent(false)}
      footer={
        <>
          <button type="button" className="btn text" onClick={() => m.recordingConsent(false)}>
            {lt("rec.consentDeny")}
          </button>
          <button type="button" className="btn primary" onClick={() => m.recordingConsent(true)}>
            {lt("rec.consentAllow")}
          </button>
        </>
      }
    >
      <p>{lt("rec.consentText", { name: r.by })}</p>
      <p className="muted small">{lt("rec.consentPrivacy")}</p>
    </Dialog>
  );
}
