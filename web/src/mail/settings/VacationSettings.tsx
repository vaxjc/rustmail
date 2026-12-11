// "Auto-reply" tab (out of office).
import { useEffect, useRef, useState } from "react";
import { Bold, Italic, Link2, List, Underline } from "lucide-react";
import { useToast } from "../../lib/toast";
import { ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { Radios, SettingRow } from "./controls";
import { mbox, type Vacation } from "./mailboxApi";
import { useT } from "./settings.i18n";

const DAY = 86400;

/** 'YYYY-MM-DD' (local date) ↔ Unix seconds at local 0:00. */
function dateToUnix(d: string): number | null {
  if (!d) return null;
  const [y, m, day] = d.split("-").map(Number);
  return Math.floor(new Date(y, m - 1, day).getTime() / 1000);
}
function unixToDate(t: number | null): string {
  if (t === null) return "";
  const d = new Date(t * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}
/** Exclusive end (0:00 of the next day) → last included day. */
const lastDayOf = (ends: number | null) => (ends === null ? "" : unixToDate(ends - DAY / 2));
function nextMidnight(d: string): number | null {
  if (!d) return null;
  const [y, m, day] = d.split("-").map(Number);
  return Math.floor(new Date(y, m - 1, day + 1).getTime() / 1000);
}

export function VacationSettings() {
  const { data, error, reload, setData } = useApi(() => mbox.vacation(), []);
  if (error && !data) return <ErrorBox error={error} onRetry={() => void reload()} />;
  if (!data) return <Loading />;
  return <VacationForm initial={data.vacation} active={data.active} onSaved={(r) => setData(r)} />;
}

function VacationForm({ initial, active, onSaved }: { initial: Vacation; active: boolean; onSaved: (r: { vacation: Vacation; active: boolean }) => void }) {
  const [enabled, setEnabled] = useState(initial.enabled);
  const [first, setFirst] = useState(unixToDate(initial.starts_at) || unixToDate(Math.floor(Date.now() / 1000)));
  const [useLast, setUseLast] = useState(initial.ends_at !== null);
  const [last, setLast] = useState(lastDayOf(initial.ends_at));
  const [subject, setSubject] = useState(initial.subject);
  const [contactsOnly, setContactsOnly] = useState(initial.contacts_only);
  const [internalOnly, setInternalOnly] = useState(initial.internal_only);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  const editor = useRef<HTMLDivElement>(null);
  const toast = useToast();
  const t = useT();

  useEffect(() => {
    if (editor.current) editor.current.innerHTML = initial.html || escapeHtml(initial.text).replace(/\n/g, "<br>");
  }, [initial]);

  const exec = (cmd: string, value?: string) => {
    editor.current?.focus();
    document.execCommand(cmd, false, value);
  };
  const addLink = () => {
    const url = window.prompt(t("vac.linkPrompt"));
    if (url && /^(https?:\/\/|mailto:)/i.test(url.trim())) exec("createLink", url.trim());
  };

  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    const html = editor.current?.innerHTML ?? "";
    const text = editor.current?.innerText.trim() ?? "";
    if (enabled && !text) return setErr(t("vac.needMessage"));
    const starts_at = dateToUnix(first);
    const ends_at = useLast ? nextMidnight(last) : null;
    if (useLast && !last) return setErr(t("vac.needLastDay"));
    if (starts_at !== null && ends_at !== null && ends_at <= starts_at) return setErr(t("vac.badRange"));
    setErr(null);
    setBusy(true);
    setStatus(t("status.saving"));
    try {
      const r = await mbox.saveVacation({
        enabled,
        starts_at,
        ends_at,
        subject: subject.trim(),
        html: text ? html : "",
        text,
        contacts_only: contactsOnly,
        internal_only: internalOnly,
      });
      onSaved(r);
      setStatus(t("status.saved"));
      toast(r.vacation.enabled ? (r.active ? t("vac.toastOn") : t("vac.toastScheduled")) : t("vac.toastOff"));
    } catch (e2) {
      setStatus("");
      setErr(errMsg(e2, t("error.save")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="mset-section" onSubmit={(e) => void save(e)}>
      <div className="mset-section-head">
        <div>
          <h2>{t("vac.title")}</h2>
          <p className="muted small">{t("vac.lead")}</p>
        </div>
      </div>
      {initial.enabled && (
        <p className={`mset-note${active ? " ok" : ""}`}>{active ? t("vac.activeNow") : t("vac.outsideDates")}</p>
      )}
      <SettingRow title={t("vac.status")} id="mset-v-on">
        <Radios
          name="vac_enabled"
          value={enabled ? "on" : "off"}
          options={[
            { value: "off", label: t("vac.off") },
            { value: "on", label: t("vac.on") },
          ]}
          onChange={(v) => setEnabled(v === "on")}
        />
      </SettingRow>
      <fieldset className="mset-fieldset mset-vac" disabled={!enabled}>
        <legend className="mset-sr">{t("vac.details")}</legend>
        <div className="mset-dates">
          <label className="field">
            <span>{t("vac.firstDay")}</span>
            <input type="date" value={first} onChange={(e) => setFirst(e.target.value)} />
          </label>
          <div className="field">
            <label className="mset-check">
              <input type="checkbox" checked={useLast} onChange={(e) => setUseLast(e.target.checked)} />
              <span>{t("vac.lastDay")}</span>
            </label>
            <input type="date" value={last} min={first} disabled={!useLast} onChange={(e) => setLast(e.target.value)} aria-label={t("vac.lastDay")} />
          </div>
        </div>
        <label className="field">
          <span>{t("vac.subject")}</span>
          <input value={subject} onChange={(e) => setSubject(e.target.value)} maxLength={200} placeholder={t("vac.subjectPlaceholder")} />
        </label>
        <div className="field">
          <span id="mset-vac-msg">{t("vac.message")}</span>
          <div className="mset-editor">
            <div className="mset-editor-bar" role="toolbar" aria-label={t("vac.format")}>
              <button type="button" className="icon-btn" aria-label={t("vac.bold")} title={t("vac.bold")} onClick={() => exec("bold")}>
                <Bold size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label={t("vac.italic")} title={t("vac.italic")} onClick={() => exec("italic")}>
                <Italic size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label={t("vac.underline")} title={t("vac.underline")} onClick={() => exec("underline")}>
                <Underline size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label={t("vac.list")} title={t("vac.list")} onClick={() => exec("insertUnorderedList")}>
                <List size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label={t("vac.link")} title={t("vac.link")} onClick={addLink}>
                <Link2 size={16} />
              </button>
            </div>
            <div
              ref={editor}
              className="mset-editor-body"
              contentEditable={enabled}
              role="textbox"
              aria-multiline="true"
              aria-labelledby="mset-vac-msg"
              aria-disabled={!enabled || undefined}
              suppressContentEditableWarning
            />
          </div>
        </div>
        <label className="mset-check">
          <input type="checkbox" checked={contactsOnly} onChange={(e) => setContactsOnly(e.target.checked)} />
          <span>{t("vac.contactsOnly")}</span>
        </label>
        <label className="mset-check">
          <input type="checkbox" checked={internalOnly} onChange={(e) => setInternalOnly(e.target.checked)} />
          <span>{t("vac.internalOnly")}</span>
        </label>
      </fieldset>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      <div className="mset-actions">
        <button type="submit" className="btn primary" disabled={busy}>
          {busy ? t("action.saving") : t("action.saveChanges")}
        </button>
        <span className="mset-status muted small" role="status" aria-live="polite">
          {status}
        </span>
      </div>
    </form>
  );
}

function escapeHtml(s: string) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}
