// Admin → AI → Meeting transcription: the speech-to-text service (any OpenAI-compatible
// `/audio/transcriptions`: OpenAI, Groq, or a self-hosted Whisper server) and its monthly limit.
import { useEffect, useState, type FormEvent } from "react";
import { useToast } from "../lib/toast";
import { adminAi, type AdminAi, type TranscriptionInput } from "../mail/ai/write/aiWriteApi";
import { errMsg } from "./common";
import { useT } from "../meet/transcripts.i18n";

const PRESETS = [
  { id: "openai", base_url: "https://api.openai.com/v1", model: "whisper-1" },
  { id: "groq", base_url: "https://api.groq.com/openai/v1", model: "whisper-large-v3-turbo" },
  { id: "self", base_url: "http://localhost:8000/v1", model: "" },
] as const;

export function TranscriptionSection({ data, onData }: { data: AdminAi; onData: (d: AdminAi) => void }) {
  const tr = useT();
  const toast = useToast();
  const v = data.transcription;
  const [enabled, setEnabled] = useState(v.enabled);
  const [baseUrl, setBaseUrl] = useState(v.base_url);
  const [model, setModel] = useState(v.model);
  const [apiKey, setApiKey] = useState("");
  const [changingKey, setChangingKey] = useState(false);
  const [limit, setLimit] = useState(String(v.monthly_minutes_per_user || ""));
  const [busy, setBusy] = useState<null | "save" | "test">(null);
  const [err, setErr] = useState<string | null>(null);
  const [test, setTest] = useState<{ ok: boolean; error?: string } | null>(null);
  const key = JSON.stringify(v);
  useEffect(() => {
    setEnabled(v.enabled);
    setBaseUrl(v.base_url);
    setModel(v.model);
    setLimit(String(v.monthly_minutes_per_user || ""));
    setApiKey("");
    setChangingKey(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const urlChanged = baseUrl.trim().replace(/\/+$/, "") !== v.base_url;
  const showKey = !v.has_key || changingKey || urlChanged;
  const lim = Number(limit || 0);
  const dirty =
    enabled !== v.enabled || urlChanged || model.trim() !== v.model || apiKey.trim() !== "" || lim !== (v.monthly_minutes_per_user || 0);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy("save");
    setErr(null);
    const b: TranscriptionInput = { enabled, base_url: baseUrl.trim(), model: model.trim(), monthly_minutes_per_user: lim };
    if (apiKey.trim()) b.api_key = apiKey.trim();
    try {
      onData(await adminAi.put({ transcription: b }));
      toast(tr("adm.saved"));
    } catch (e2) {
      setErr(errMsg(e2));
    } finally {
      setBusy(null);
    }
  };
  const runTest = async () => {
    setBusy("test");
    setTest(null);
    try {
      setTest(await adminAi.testTranscription());
    } catch (e) {
      setTest({ ok: false, error: errMsg(e) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="ai-transcription">
      <h2 id="ai-transcription">{tr("adm.title")}</h2>
      <p className="muted small">{tr("adm.intro")}</p>
      <form onSubmit={save} noValidate>
        <label className="adm-check">
          <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
          <span className="adm-check-text">
            <strong>{tr("adm.enable")}</strong>
            <span className="muted small">{tr("adm.enableHelp")}</span>
          </span>
        </label>
        <div className="field">
          <span>{tr("adm.presets")}</span>
          <div className="aiw-key-row" style={{ flexWrap: "wrap" }}>
            {PRESETS.map((p) => (
              <button
                key={p.id}
                type="button"
                className="btn outline small"
                onClick={() => {
                  setBaseUrl(p.base_url);
                  setModel(p.model);
                  setTest(null);
                }}
              >
                {p.id === "openai" ? "OpenAI" : p.id === "groq" ? "Groq" : tr("adm.selfHosted")}
              </button>
            ))}
          </div>
        </div>
        <label className="field">
          <span>{tr("adm.url")}</span>
          <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://…/v1" inputMode="url" spellCheck={false} />
          <span className="adm-hint">{tr("adm.urlHint")}</span>
        </label>
        <label className="field">
          <span>{tr("adm.model")}</span>
          <input value={model} onChange={(e) => setModel(e.target.value)} placeholder="whisper-1" spellCheck={false} />
        </label>
        <div className="field">
          <span>{tr("adm.key")}</span>
          {showKey ? (
            <input type="password" autoComplete="off" value={apiKey} onChange={(e) => setApiKey(e.target.value)} placeholder={tr("adm.keyPlaceholder")} />
          ) : (
            <div className="aiw-key-row">
              <span className="adm-mono">{tr("adm.savedKey", { hint: v.key_hint })}</span>
              <button type="button" className="btn outline small" onClick={() => setChangingKey(true)}>
                {tr("adm.changeKey")}
              </button>
            </div>
          )}
        </div>
        <label className="field">
          <span>{tr("adm.limit")}</span>
          <input value={limit} inputMode="numeric" maxLength={7} onChange={(e) => setLimit(e.target.value.replace(/\D/g, ""))} placeholder="0" />
          <span className="adm-hint">{tr("adm.limitHint")}</span>
        </label>
        {v.problem && v.enabled && <p className="adm-hint danger">{v.problem}</p>}
        <p className="adm-hint">{tr("adm.privacy")}</p>
        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <div className="adm-form-actions">
          <button type="button" className="btn outline" disabled={busy !== null || dirty || !v.base_url} onClick={() => void runTest()} title={dirty ? tr("adm.saveFirst") : undefined}>
            {busy === "test" ? tr("adm.testing") : tr("adm.test")}
          </button>
          <button className="btn primary" disabled={busy !== null || !dirty}>
            {busy === "save" ? tr("adm.saving") : tr("action.save")}
          </button>
        </div>
        {test && (
          <p className={`adm-result ${test.ok ? "ok" : "bad"}`} role="status">
            {test.ok ? tr("adm.testOk") : tr("adm.testFailed", { error: test.error ?? "" })}
          </p>
        )}
      </form>
    </section>
  );
}
