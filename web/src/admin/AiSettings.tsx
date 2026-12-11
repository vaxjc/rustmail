import { ProviderLogo } from "../lib/ProviderLogo";
import { AiIcon } from "../lib/AiIcon";
// Administración → IA: proveedor, funciones, límites, instrucciones y consumo del mes.
import { useEffect, useMemo, useState, type FormEvent } from "react";
import { CheckCircle2, Info } from "lucide-react";
import { useToast } from "../lib/toast";
import {
  adminAi, refreshAiStatus, type AdminAi, type AiFeatures, type ProviderInput, type ProviderKind, type ProviderTest,
} from "../mail/ai/write/aiWriteApi";
import { ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "./common";
import "../mail/ai/write/aiWrite.css";
import { ModelPicker, ModelsBar, NO_KEY_HINT, modelsReady, useModelDefaults, useProviderModels } from "../lib/ModelPicker";

const KINDS: { kind: ProviderKind; name: string; help: string }[] = [
  { kind: "anthropic", name: "Anthropic (Claude)", help: "Recomendado. Necesita una clave de API de la Claude Console." },
  { kind: "openai", name: "OpenAI", help: "Modelos de OpenAI con una clave de API." },
  { kind: "openrouter", name: "OpenRouter", help: "Muchos modelos de distintos proveedores con una sola clave." },
  { kind: "ollama", name: "Ollama (local)", help: "Modelos en tu propio servidor: el correo no sale de él." },
  { kind: "compatible", name: "Compatible con OpenAI", help: "Cualquier servidor con la API de OpenAI (vLLM, LM Studio…)." },
];

const FEATURES: { key: keyof AiFeatures; name: string; help: string }[] = [
  { key: "writing", name: "Ayuda para escribir", help: "Redactar, reescribir, respuestas rápidas, resúmenes, traducción y acciones." },
  { key: "triage", name: "Clasificación y organización", help: "Ordena y etiqueta el correo que llega." },
  { key: "digest", name: "Resumen diario", help: "Un resumen del correo cada mañana." },
  { key: "assistant", name: "Asistente", help: "Chat que puede consultar y gestionar el correo y la agenda." },
];

const FEATURE_NAMES: Record<string, string> = Object.fromEntries(FEATURES.map((f) => [f.key, f.name]));
const n = (x: number) => x.toLocaleString("es");

export function AiSettingsPage() {
  usePageTitle("IA");
  const { data, setData, error, loading, reload } = useApi(() => adminAi.get());
  const update = (d: AdminAi) => {
    setData(d);
    refreshAiStatus();
  };
  return (
    <>
      <PageHead title="IA" subtitle="Funciones de inteligencia artificial: ayuda para escribir, organización del correo y asistente." />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <StatusSection data={data} onData={update} />
          <ProviderSection data={data} onData={update} />
          <FeaturesSection data={data} onData={update} />
          <UsageSection data={data} />
        </>
      )}
    </>
  );
}

type SectionProps = { data: AdminAi; onData: (d: AdminAi) => void };

function StatusSection({ data, onData }: SectionProps) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const toggle = async (enabled: boolean) => {
    setBusy(true);
    setErr(null);
    try {
      onData(await adminAi.put({ enabled }));
      toast(enabled ? "IA activada." : "IA desactivada.");
    } catch (e) {
      setErr(errMsg(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="ai-status">
      <div className="adm-card-head">
        <h2 id="ai-status">Estado</h2>
        {data.enabled ? <StatusChip tone="ok">Activada</StatusChip> : <StatusChip tone="muted">Desactivada</StatusChip>}
      </div>
      <label className="adm-check">
        <input type="checkbox" checked={data.enabled} disabled={busy} onChange={(e) => void toggle(e.target.checked)} />
        <span className="adm-check-text">
          <strong>Activar la IA en este servidor</strong>
          <span className="muted small">Con la clave de la organización. Cada usuario puede desactivarla para sí mismo en sus ajustes.</span>
        </span>
      </label>
      {data.provider.problem && !data.enabled && <p className="adm-hint">Antes de activarla: {data.provider.problem}</p>}
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </section>
  );
}

function ProviderSection({ data, onData }: SectionProps) {
  const toast = useToast();
  const p = data.provider;
  const catalog = (k: ProviderKind) => data.providers.find((x) => x.kind === k);
  const initialKey = JSON.stringify(p);
  const initial = useMemo(
    () => ({ kind: p.kind, base_url: p.base_url || p.default_base_url, model: p.model, fast_model: p.fast_model }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [initialKey],
  );
  const [kind, setKind] = useState<ProviderKind>(initial.kind);
  const [baseUrl, setBaseUrl] = useState(initial.base_url);
  const [model, setModel] = useState(initial.model);
  const [fastModel, setFastModel] = useState(initial.fast_model);
  const [apiKey, setApiKey] = useState("");
  const [changingKey, setChangingKey] = useState(false);
  const [busy, setBusy] = useState<null | "save" | "test">(null);
  const [err, setErr] = useState<string | null>(null);
  const [test, setTest] = useState<ProviderTest | null>(null);

  useEffect(() => {
    setKind(initial.kind);
    setBaseUrl(initial.base_url);
    setModel(initial.model);
    setFastModel(initial.fast_model);
    setApiKey("");
    setChangingKey(false);
  }, [initial]);

  const sameKind = kind === p.kind;
  const cat = catalog(kind);
  const needsKey = cat?.needs_key ?? kind !== "ollama";
  const showKeyInput = !sameKind || !p.has_key || changingKey;
  const eff = (u: string) => u.trim().replace(/\/+$/, "") || cat?.default_base_url || "";
  const base = eff(baseUrl);
  // La clave guardada solo vale con el mismo proveedor y la misma URL (el servidor no la manda a otra).
  const savedKeyUsable = sameKind && p.has_key && base === eff(p.base_url);
  const ready = modelsReady({ needsKey, keyTyped: !!apiKey.trim(), savedKeyUsable, baseUrl: base });
  const models = useProviderModels(ready, JSON.stringify([kind, base, apiKey.trim()]), () => adminAi.models(input()));
  useModelDefaults(models, { value: model, set: setModel, preferred: cat?.default_model }, { value: fastModel, set: setFastModel, preferred: cat?.default_fast_model });
  const idleHint = !base ? "Pon la URL del servidor para ver los modelos" : NO_KEY_HINT;
  const dirty = !sameKind || baseUrl !== initial.base_url || model !== initial.model || fastModel !== initial.fast_model || apiKey !== "";

  const pickKind = (k: ProviderKind) => {
    setKind(k);
    setBaseUrl(k === p.kind ? initial.base_url : (catalog(k)?.default_base_url ?? ""));
    setModel(k === p.kind ? initial.model : "");
    setFastModel(k === p.kind ? initial.fast_model : "");
    setApiKey("");
    setTest(null);
  };

  const input = (): ProviderInput => {
    const b: ProviderInput = { kind, base_url: baseUrl.trim(), model: model.trim(), fast_model: fastModel.trim() };
    if (apiKey.trim()) b.api_key = apiKey.trim();
    return b;
  };

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy("save");
    setErr(null);
    try {
      onData(await adminAi.put({ provider: input() }));
      toast("Proveedor de IA guardado.");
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
      const r = await adminAi.test(input());
      setTest(r);
    } catch (e) {
      setTest({ ok: false, error: errMsg(e), models: [] });
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="ai-provider">
      <div className="adm-card-head">
        <h2 id="ai-provider">Proveedor</h2>
        {p.problem ? <StatusChip tone="warn">Incompleto</StatusChip> : <StatusChip tone="ok">Configurado</StatusChip>}
      </div>
      <form onSubmit={save} noValidate>
        <div className="adm-radios aiw-admin-providers" role="radiogroup" aria-labelledby="ai-provider">
          {KINDS.map((k) => (
            <label key={k.kind} className={`adm-radio aiw-admin-provider${kind === k.kind ? " on" : ""}`}>
              <input type="radio" name="ai-kind" value={k.kind} checked={kind === k.kind} onChange={() => pickKind(k.kind)} />
              <ProviderLogo kind={k.kind} size={28} className="aiw-provider-logo" />
              <span>
                <strong>{k.name}</strong>
                <span className="muted small">{k.help}</span>
              </span>
            </label>
          ))}
        </div>

        {kind === "anthropic" && (
          <div className="adm-banner info">
            <Info size={18} />
            <span>
              Claude necesita una <strong>clave de API</strong> creada en la Claude Console (console.anthropic.com), con facturación por uso. Una
              suscripción Pro o Max de Claude.ai no sirve: no se puede usar desde otras aplicaciones.
            </span>
          </div>
        )}
        {kind === "ollama" && (
          <div className="adm-banner info">
            <Info size={18} />
            <span>
              Ollama ejecuta los modelos en tu propio servidor, así que el correo nunca sale de él. Instala Ollama, descarga un modelo (p. ej.{" "}
              <code>ollama pull llama3.3</code>) y elígelo abajo. Sin clave de API.
            </span>
          </div>
        )}
        {kind === "openrouter" && (
          <div className="adm-banner info">
            <Info size={18} />
            <span>OpenRouter da acceso a muchos modelos (de distintos proveedores) con una sola clave de openrouter.ai.</span>
          </div>
        )}

        <label className="field">
          <span>URL base</span>
          <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} inputMode="url" placeholder={cat?.default_base_url} />
          {cat?.default_base_url && baseUrl.trim() !== cat.default_base_url && (
            <button type="button" className="adm-link-btn" onClick={() => setBaseUrl(cat.default_base_url)}>
              Usar la predeterminada ({cat.default_base_url})
            </button>
          )}
        </label>

        <div className="field">
          <span>{needsKey ? "Clave de API" : "Clave de API (opcional)"}</span>
          {showKeyInput ? (
            <div className="aiw-key-row">
              <input
                type="password"
                value={apiKey}
                onChange={(e) => setApiKey(e.target.value)}
                autoComplete="new-password"
                spellCheck={false}
                aria-label="Clave de API"
                placeholder={kind === "anthropic" ? "sk-ant-…" : needsKey ? "Pega aquí la clave" : "Normalmente no hace falta"}
              />
              {sameKind && p.has_key && (
                <button type="button" className="btn text small" onClick={() => (setChangingKey(false), setApiKey(""))}>
                  Cancelar
                </button>
              )}
            </div>
          ) : (
            <div className="aiw-key-row">
              <span className="adm-mono">Clave guardada {p.key_hint}</span>
              <button type="button" className="btn outline small" onClick={() => setChangingKey(true)}>
                Cambiar clave
              </button>
            </div>
          )}
        </div>

        <ModelsBar state={models} idleHint={idleHint} />
        <div className="adm-grid-2">
          <ModelPicker label="Modelo" value={model} onChange={setModel} state={models} idleHint={idleHint} placeholder={cat?.default_model ? `Predeterminado: ${cat.default_model}` : "Nombre del modelo"} />
          <ModelPicker
            label="Modelo rápido"
            value={fastModel}
            onChange={setFastModel}
            state={models}
            idleHint={idleHint}
            emptyLabel="El mismo que el principal"
            placeholder={cat?.default_fast_model ? `Predeterminado: ${cat.default_fast_model}` : "Opcional: el mismo que el principal"}
          />
        </div>
        <p className="adm-hint">
          El modelo principal redacta y resume; el rápido se usa para tareas cortas (respuestas rápidas, clasificar). La lista se carga sola
          del proveedor; si tu servidor no la da, elige «Escribir el nombre a mano».
          {sameKind && !dirty && p.effective_model && (
            <>
              {" "}
              En uso: <span className="adm-mono">{p.effective_model}</span> y <span className="adm-mono">{p.effective_fast_model}</span>.
            </>
          )}
        </p>

        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <div className="adm-form-actions">
          <button type="button" className="btn outline" disabled={busy !== null} onClick={() => void runTest()}>
            {busy === "test" ? "Probando…" : "Probar conexión"}
          </button>
          <button className="btn primary" disabled={busy !== null || !dirty}>
            {busy === "save" ? "Guardando…" : "Guardar"}
          </button>
        </div>
        {test && (
          <div className="aiw-test-result" role="status">
            {test.ok ? (
              <p className="adm-result ok">
                <CheckCircle2 size={18} />
                <span>
                  Conexión correcta. Respuesta: «{test.reply}»{test.model ? ` (${test.model})` : ""}.
                </span>
              </p>
            ) : (
              <p className="adm-result bad">No se pudo conectar: {test.error}</p>
            )}
          </div>
        )}
      </form>
    </section>
  );
}

function FeaturesSection({ data, onData }: SectionProps) {
  const toast = useToast();
  const key = JSON.stringify([data.features, data.allow_user_keys, data.monthly_tokens_per_user, data.org_instructions]);
  const [features, setFeatures] = useState<AiFeatures>(data.features);
  const [allow, setAllow] = useState(data.allow_user_keys);
  const [limit, setLimit] = useState(String(data.monthly_tokens_per_user));
  const [instructions, setInstructions] = useState(data.org_instructions);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    setFeatures(data.features);
    setAllow(data.allow_user_keys);
    setLimit(String(data.monthly_tokens_per_user));
    setInstructions(data.org_instructions);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const dirty =
    JSON.stringify(features) !== JSON.stringify(data.features) ||
    allow !== data.allow_user_keys ||
    limit !== String(data.monthly_tokens_per_user) ||
    instructions !== data.org_instructions;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    const lim = Number(limit || "0");
    if (!Number.isInteger(lim) || lim < 0) return setErr("El límite debe ser un número entero (0 = sin límite).");
    setBusy(true);
    setErr(null);
    try {
      onData(await adminAi.put({ features, allow_user_keys: allow, monthly_tokens_per_user: lim, org_instructions: instructions }));
      toast("Ajustes de IA guardados.");
    } catch (e2) {
      setErr(errMsg(e2));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="ai-features">
      <h2 id="ai-features">Funciones y límites</h2>
      <form onSubmit={save} noValidate>
        <fieldset className="adm-fieldset">
          <legend>Funciones activas</legend>
          <div className="aiw-features">
            {FEATURES.map((f) => (
              <label key={f.key} className="adm-check">
                <input type="checkbox" checked={features[f.key]} onChange={(e) => setFeatures((x) => ({ ...x, [f.key]: e.target.checked }))} />
                <span className="adm-check-text">
                  <strong>{f.name}</strong>
                  <span className="muted small">{f.help}</span>
                </span>
              </label>
            ))}
          </div>
        </fieldset>
        <label className="adm-check">
          <input type="checkbox" checked={allow} onChange={(e) => setAllow(e.target.checked)} />
          <span className="adm-check-text">
            <strong>Permitir claves propias</strong>
            <span className="muted small">Cada usuario puede usar su propio proveedor y clave (sin el límite mensual de la organización).</span>
          </span>
        </label>
        <label className="field">
          <span>Tokens al mes por usuario (0 = sin límite)</span>
          <input value={limit} inputMode="numeric" onChange={(e) => setLimit(e.target.value.replace(/\D/g, ""))} maxLength={12} />
        </label>
        <label className="field">
          <span>Instrucciones de la organización</span>
          <textarea
            rows={4}
            maxLength={4000}
            value={instructions}
            onChange={(e) => setInstructions(e.target.value)}
            placeholder="Por ejemplo: trata siempre de usted a los clientes y firma como «Equipo de Ventas»."
          />
          <span className="adm-hint">Se añaden a todas las peticiones a la IA. Máximo 4000 caracteres.</span>
        </label>
        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || !dirty}>
            {busy ? "Guardando…" : "Guardar"}
          </button>
        </div>
      </form>
    </section>
  );
}

function UsageSection({ data }: { data: AdminAi }) {
  const since = new Date(data.usage.since * 1000).toLocaleDateString("es", { day: "numeric", month: "long" });
  return (
    <section className="adm-card" aria-labelledby="ai-usage">
      <h2 id="ai-usage">Consumo este mes</h2>
      <p className="adm-hint">Desde el {since}. Solo cuenta lo que se gasta con la clave de la organización o con las claves propias.</p>
      {data.usage.users.length === 0 ? (
        <p className="muted adm-inline">
          <AiIcon size={16} /> Aún no se ha usado la IA este mes.
        </p>
      ) : (
        <>
          <h3 className="aiw-usage-h">Por usuario</h3>
          <div className="adm-table-wrap">
            <table className="adm-table">
              <thead>
                <tr>
                  <th>Usuario</th>
                  <th className="num">Peticiones</th>
                  <th className="num">Tokens de entrada</th>
                  <th className="num">Tokens de salida</th>
                </tr>
              </thead>
              <tbody>
                {data.usage.users.map((u) => (
                  <tr key={u.email}>
                    <td>
                      <span className="adm-person-text">
                        <span className="adm-person-name">{u.name}</span>
                        <span className="muted small adm-break">{u.email}</span>
                      </span>
                    </td>
                    <td className="num" data-label="Peticiones">
                      {n(u.requests)}
                    </td>
                    <td className="num" data-label="Tokens de entrada">
                      {n(u.input_tokens)}
                    </td>
                    <td className="num" data-label="Tokens de salida">
                      {n(u.output_tokens)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <h3 className="aiw-usage-h">Por función</h3>
          <div className="adm-table-wrap">
            <table className="adm-table">
              <thead>
                <tr>
                  <th>Función</th>
                  <th className="num">Peticiones</th>
                  <th className="num">Tokens</th>
                </tr>
              </thead>
              <tbody>
                {data.usage.features.map((f) => (
                  <tr key={f.feature}>
                    <td>{FEATURE_NAMES[f.feature] ?? f.feature}</td>
                    <td className="num" data-label="Peticiones">
                      {n(f.requests)}
                    </td>
                    <td className="num" data-label="Tokens">
                      {n(f.tokens)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </section>
  );
}
