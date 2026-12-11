// Pestaña «Respuesta automática» (fuera de la oficina).
import { useEffect, useRef, useState } from "react";
import { Bold, Italic, Link2, List, Underline } from "lucide-react";
import { useToast } from "../../lib/toast";
import { ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { Radios, SettingRow } from "./controls";
import { mbox, type Vacation } from "./mailboxApi";

const DAY = 86400;

/** 'AAAA-MM-DD' (fecha local) ↔ segundos Unix a las 0:00 locales. */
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
/** Fin exclusivo (0:00 del día siguiente) → último día incluido. */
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

  useEffect(() => {
    if (editor.current) editor.current.innerHTML = initial.html || escapeHtml(initial.text).replace(/\n/g, "<br>");
  }, [initial]);

  const exec = (cmd: string, value?: string) => {
    editor.current?.focus();
    document.execCommand(cmd, false, value);
  };
  const addLink = () => {
    const url = window.prompt("Dirección del enlace (https://…)");
    if (url && /^(https?:\/\/|mailto:)/i.test(url.trim())) exec("createLink", url.trim());
  };

  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    const html = editor.current?.innerHTML ?? "";
    const text = editor.current?.innerText.trim() ?? "";
    if (enabled && !text) return setErr("Escribe el mensaje de la respuesta automática.");
    const starts_at = dateToUnix(first);
    const ends_at = useLast ? nextMidnight(last) : null;
    if (useLast && !last) return setErr("Elige el último día o desmarca «Último día».");
    if (starts_at !== null && ends_at !== null && ends_at <= starts_at) return setErr("El último día no puede ser anterior al primero.");
    setErr(null);
    setBusy(true);
    setStatus("Guardando…");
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
      setStatus("Cambios guardados");
      toast(r.vacation.enabled ? (r.active ? "Respuesta automática activada" : "Respuesta automática programada") : "Respuesta automática desactivada");
    } catch (e2) {
      setStatus("");
      setErr(errMsg(e2, "No se pudo guardar"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="mset-section" onSubmit={(e) => void save(e)}>
      <div className="mset-section-head">
        <div>
          <h2>Respuesta automática</h2>
          <p className="muted small">
            Responde a quien te escribe mientras no estás. Cada remitente la recibe como mucho una vez cada 4 días, y nunca se envía a listas de correo,
            envíos masivos ni direcciones automáticas.
          </p>
        </div>
      </div>
      {initial.enabled && (
        <p className={`mset-note${active ? " ok" : ""}`}>{active ? "Ahora mismo está activa." : "Está activada, pero fuera de las fechas elegidas."}</p>
      )}
      <SettingRow title="Estado" id="mset-v-on">
        <Radios
          name="vac_enabled"
          value={enabled ? "on" : "off"}
          options={[
            { value: "off", label: "Respuesta automática desactivada" },
            { value: "on", label: "Respuesta automática activada" },
          ]}
          onChange={(v) => setEnabled(v === "on")}
        />
      </SettingRow>
      <fieldset className="mset-fieldset mset-vac" disabled={!enabled}>
        <legend className="mset-sr">Detalles de la respuesta automática</legend>
        <div className="mset-dates">
          <label className="field">
            <span>Primer día</span>
            <input type="date" value={first} onChange={(e) => setFirst(e.target.value)} />
          </label>
          <div className="field">
            <label className="mset-check">
              <input type="checkbox" checked={useLast} onChange={(e) => setUseLast(e.target.checked)} />
              <span>Último día</span>
            </label>
            <input type="date" value={last} min={first} disabled={!useLast} onChange={(e) => setLast(e.target.value)} aria-label="Último día" />
          </div>
        </div>
        <label className="field">
          <span>Asunto</span>
          <input value={subject} onChange={(e) => setSubject(e.target.value)} maxLength={200} placeholder="Fuera de la oficina" />
        </label>
        <div className="field">
          <span id="mset-vac-msg">Mensaje</span>
          <div className="mset-editor">
            <div className="mset-editor-bar" role="toolbar" aria-label="Formato">
              <button type="button" className="icon-btn" aria-label="Negrita" title="Negrita" onClick={() => exec("bold")}>
                <Bold size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label="Cursiva" title="Cursiva" onClick={() => exec("italic")}>
                <Italic size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label="Subrayado" title="Subrayado" onClick={() => exec("underline")}>
                <Underline size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label="Lista" title="Lista" onClick={() => exec("insertUnorderedList")}>
                <List size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label="Enlace" title="Enlace" onClick={addLink}>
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
          <span>Responder solo a personas a las que he escrito alguna vez</span>
        </label>
        <label className="mset-check">
          <input type="checkbox" checked={internalOnly} onChange={(e) => setInternalOnly(e.target.checked)} />
          <span>Responder solo a personas de mi organización</span>
        </label>
      </fieldset>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      <div className="mset-actions">
        <button type="submit" className="btn primary" disabled={busy}>
          {busy ? "Guardando…" : "Guardar cambios"}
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
