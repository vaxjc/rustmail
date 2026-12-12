import { ProviderLogo } from "../lib/ProviderLogo";
import { AiIcon } from "../lib/AiIcon";
// Admin → AI: provider, features, limits, instructions and this month's usage.
import { useEffect, useMemo, useState, type FormEvent } from "react";
import { CheckCircle2, Info } from "lucide-react";
import { useToast } from "../lib/toast";
import {
  adminAi, refreshAiStatus, type AdminAi, type AiFeatures, type ProviderInput, type ProviderKind, type ProviderTest,
} from "../mail/ai/write/aiWriteApi";
import { ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "./common";
import "../mail/ai/write/aiWrite.css";
import { ModelPicker, ModelsBar, NO_KEY_HINT, modelsReady, useModelDefaults, useProviderModels } from "../lib/ModelPicker";
import { intlLocale } from "../lib/i18n";
import { useT } from "./settings.i18n";
import { useT as useLimitsT } from "./aiLimits.i18n";
import { TranscriptionSection } from "./TranscriptionSettings";

const KINDS = [
  { kind: "anthropic", name: "ai.kind.anthropic", help: "ai.kind.anthropic.help" },
  { kind: "openai", name: "ai.kind.openai", help: "ai.kind.openai.help" },
  { kind: "openrouter", name: "ai.kind.openrouter", help: "ai.kind.openrouter.help" },
  { kind: "ollama", name: "ai.kind.ollama", help: "ai.kind.ollama.help" },
  { kind: "compatible", name: "ai.kind.compatible", help: "ai.kind.compatible.help" },
] as const satisfies readonly { kind: ProviderKind; name: string; help: string }[];

const FEATURES = [
  { key: "writing", name: "ai.feature.writing", help: "ai.feature.writing.help" },
  { key: "triage", name: "ai.feature.triage", help: "ai.feature.triage.help" },
  { key: "digest", name: "ai.feature.digest", help: "ai.feature.digest.help" },
  { key: "assistant", name: "ai.feature.assistant", help: "ai.feature.assistant.help" },
  { key: "meetings", name: "ai.feature.meetings", help: "ai.feature.meetings.help" },
] as const satisfies readonly { key: keyof AiFeatures; name: string; help: string }[];

const FEATURE_NAMES: Record<string, (typeof FEATURES)[number]["name"]> = Object.fromEntries(FEATURES.map((f) => [f.key, f.name]));
const n = (x: number) => x.toLocaleString(intlLocale());

export function AiSettingsPage() {
  const t = useT();
  usePageTitle(t("ai.title"));
  const { data, setData, error, loading, reload } = useApi(() => adminAi.get());
  const update = (d: AdminAi) => {
    setData(d);
    refreshAiStatus();
  };
  return (
    <>
      <PageHead title={t("ai.title")} subtitle={t("ai.subtitle")} />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <StatusSection data={data} onData={update} />
          <ProviderSection data={data} onData={update} />
          <FeaturesSection data={data} onData={update} />
          <TranscriptionSection data={data} onData={update} />
          <UsageSection data={data} />
        </>
      )}
    </>
  );
}

type SectionProps = { data: AdminAi; onData: (d: AdminAi) => void };

function StatusSection({ data, onData }: SectionProps) {
  const t = useT();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const toggle = async (enabled: boolean) => {
    setBusy(true);
    setErr(null);
    try {
      onData(await adminAi.put({ enabled }));
      toast(enabled ? t("ai.toast.enabled") : t("ai.toast.disabled"));
    } catch (e) {
      setErr(errMsg(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="ai-status">
      <div className="adm-card-head">
        <h2 id="ai-status">{t("word.status")}</h2>
        {data.enabled ? <StatusChip tone="ok">{t("ai.status.on")}</StatusChip> : <StatusChip tone="muted">{t("ai.status.off")}</StatusChip>}
      </div>
      <label className="adm-check">
        <input type="checkbox" checked={data.enabled} disabled={busy} onChange={(e) => void toggle(e.target.checked)} />
        <span className="adm-check-text">
          <strong>{t("ai.enable")}</strong>
          <span className="muted small">{t("ai.enable.help")}</span>
        </span>
      </label>
      {data.provider.problem && !data.enabled && <p className="adm-hint">{t("ai.beforeEnabling", { problem: data.provider.problem })}</p>}
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </section>
  );
}

function ProviderSection({ data, onData }: SectionProps) {
  const t = useT();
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
  // The saved key only works with the same provider and the same URL (the server doesn't send it elsewhere).
  const savedKeyUsable = sameKind && p.has_key && base === eff(p.base_url);
  const ready = modelsReady({ needsKey, keyTyped: !!apiKey.trim(), savedKeyUsable, baseUrl: base });
  const models = useProviderModels(ready, JSON.stringify([kind, base, apiKey.trim()]), () => adminAi.models(input()));
  useModelDefaults(models, { value: model, set: setModel, preferred: cat?.default_model }, { value: fastModel, set: setFastModel, preferred: cat?.default_fast_model });
  const idleHint = !base ? t("ai.idleNoUrl") : NO_KEY_HINT;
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
      toast(t("ai.toast.providerSaved"));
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
        <h2 id="ai-provider">{t("ai.provider")}</h2>
        {p.problem ? <StatusChip tone="warn">{t("ai.provider.incomplete")}</StatusChip> : <StatusChip tone="ok">{t("ai.provider.configured")}</StatusChip>}
      </div>
      <form onSubmit={save} noValidate>
        <div className="adm-radios aiw-admin-providers" role="radiogroup" aria-labelledby="ai-provider">
          {KINDS.map((k) => (
            <label key={k.kind} className={`adm-radio aiw-admin-provider${kind === k.kind ? " on" : ""}`}>
              <input type="radio" name="ai-kind" value={k.kind} checked={kind === k.kind} onChange={() => pickKind(k.kind)} />
              <ProviderLogo kind={k.kind} size={28} className="aiw-provider-logo" />
              <span>
                <strong>{t(k.name)}</strong>
                <span className="muted small">{t(k.help)}</span>
              </span>
            </label>
          ))}
        </div>

        {kind === "anthropic" && (
          <div className="adm-banner info">
            <Info size={18} />
            <span>{t.rich("ai.banner.anthropic", { b: (c) => <strong>{c}</strong> })}</span>
          </div>
        )}
        {kind === "ollama" && (
          <div className="adm-banner info">
            <Info size={18} />
            <span>{t.rich("ai.banner.ollama", { code: (c) => <code>{c}</code> })}</span>
          </div>
        )}
        {kind === "openrouter" && (
          <div className="adm-banner info">
            <Info size={18} />
            <span>{t("ai.banner.openrouter")}</span>
          </div>
        )}

        <label className="field">
          <span>{t("ai.baseUrl")}</span>
          <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} inputMode="url" placeholder={cat?.default_base_url} />
          {cat?.default_base_url && baseUrl.trim() !== cat.default_base_url && (
            <button type="button" className="adm-link-btn" onClick={() => setBaseUrl(cat.default_base_url)}>
              {t("ai.useDefaultUrl", { url: cat.default_base_url })}
            </button>
          )}
        </label>

        <div className="field">
          <span>{needsKey ? t("ai.apiKey") : t("ai.apiKeyOptional")}</span>
          {showKeyInput ? (
            <div className="aiw-key-row">
              <input
                type="password"
                value={apiKey}
                onChange={(e) => setApiKey(e.target.value)}
                autoComplete="new-password"
                spellCheck={false}
                aria-label={t("ai.apiKey")}
                placeholder={kind === "anthropic" ? "sk-ant-…" : needsKey ? t("ai.apiKey.paste") : t("ai.apiKey.notNeeded")}
              />
              {sameKind && p.has_key && (
                <button type="button" className="btn text small" onClick={() => (setChangingKey(false), setApiKey(""))}>
                  {t("action.cancel")}
                </button>
              )}
            </div>
          ) : (
            <div className="aiw-key-row">
              <span className="adm-mono">{t("ai.savedKey", { hint: p.key_hint })}</span>
              <button type="button" className="btn outline small" onClick={() => setChangingKey(true)}>
                {t("ai.changeKey")}
              </button>
            </div>
          )}
        </div>

        <ModelsBar state={models} idleHint={idleHint} />
        <div className="adm-grid-2">
          <ModelPicker label={t("ai.model")} value={model} onChange={setModel} state={models} idleHint={idleHint} placeholder={cat?.default_model ? t("ai.defaultModel", { model: cat.default_model }) : t("ai.modelName")} />
          <ModelPicker
            label={t("ai.fastModel")}
            value={fastModel}
            onChange={setFastModel}
            state={models}
            idleHint={idleHint}
            emptyLabel={t("ai.sameAsMain")}
            placeholder={cat?.default_fast_model ? t("ai.defaultModel", { model: cat.default_fast_model }) : t("ai.fastModel.placeholder")}
          />
        </div>
        <p className="adm-hint">
          {t("ai.models.hint")}
          {sameKind && !dirty && p.effective_model && (
            <>
              {" "}
              {t.rich("ai.models.inUse", {
                main: <span className="adm-mono">{p.effective_model}</span>,
                fast: <span className="adm-mono">{p.effective_fast_model}</span>,
              })}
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
            {busy === "test" ? t("ai.testing") : t("ai.test")}
          </button>
          <button className="btn primary" disabled={busy !== null || !dirty}>
            {busy === "save" ? t("action.saving") : t("action.save")}
          </button>
        </div>
        {test && (
          <div className="aiw-test-result" role="status">
            {test.ok ? (
              <p className="adm-result ok">
                <CheckCircle2 size={18} />
                <span>{test.model ? t("ai.test.okModel", { reply: test.reply ?? "", model: test.model }) : t("ai.test.ok", { reply: test.reply ?? "" })}</span>
              </p>
            ) : (
              <p className="adm-result bad">{t("ai.test.failed", { error: test.error })}</p>
            )}
          </div>
        )}
      </form>
    </section>
  );
}

function FeaturesSection({ data, onData }: SectionProps) {
  const t = useT();
  const toast = useToast();
  const lt = useLimitsT();
  const key = JSON.stringify([data.features, data.allow_user_keys, data.monthly_tokens_per_user, data.org_instructions, data.cache_ttl_days, data.triage_max_attempts]);
  const [features, setFeatures] = useState<AiFeatures>(data.features);
  const [allow, setAllow] = useState(data.allow_user_keys);
  const [limit, setLimit] = useState(String(data.monthly_tokens_per_user));
  const [instructions, setInstructions] = useState(data.org_instructions);
  const [ttl, setTtl] = useState(String(data.cache_ttl_days));
  const [attempts, setAttempts] = useState(String(data.triage_max_attempts));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    setFeatures(data.features);
    setAllow(data.allow_user_keys);
    setLimit(String(data.monthly_tokens_per_user));
    setInstructions(data.org_instructions);
    setTtl(String(data.cache_ttl_days));
    setAttempts(String(data.triage_max_attempts));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const dirty =
    JSON.stringify(features) !== JSON.stringify(data.features) ||
    allow !== data.allow_user_keys ||
    limit !== String(data.monthly_tokens_per_user) ||
    instructions !== data.org_instructions ||
    ttl !== String(data.cache_ttl_days) ||
    attempts !== String(data.triage_max_attempts);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    const lim = Number(limit || "0");
    if (!Number.isInteger(lim) || lim < 0) return setErr(t("ai.limit.invalid"));
    const days = Number(ttl || "-1");
    if (!Number.isInteger(days) || days < 0 || days > 3650) return setErr(lt("cacheTtlInvalid"));
    const tries = Number(attempts || "0");
    if (!Number.isInteger(tries) || tries < 1 || tries > 10) return setErr(lt("triageAttemptsInvalid"));
    setBusy(true);
    setErr(null);
    try {
      onData(await adminAi.put({ features, allow_user_keys: allow, monthly_tokens_per_user: lim, org_instructions: instructions, cache_ttl_days: days, triage_max_attempts: tries }));
      toast(t("ai.toast.settingsSaved"));
    } catch (e2) {
      setErr(errMsg(e2));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="ai-features">
      <h2 id="ai-features">{t("ai.features")}</h2>
      <form onSubmit={save} noValidate>
        <fieldset className="adm-fieldset">
          <legend>{t("ai.features.active")}</legend>
          <div className="aiw-features">
            {FEATURES.map((f) => (
              <label key={f.key} className="adm-check">
                <input type="checkbox" checked={features[f.key]} onChange={(e) => setFeatures((x) => ({ ...x, [f.key]: e.target.checked }))} />
                <span className="adm-check-text">
                  <strong>{t(f.name)}</strong>
                  <span className="muted small">{t(f.help)}</span>
                </span>
              </label>
            ))}
          </div>
        </fieldset>
        <label className="adm-check">
          <input type="checkbox" checked={allow} onChange={(e) => setAllow(e.target.checked)} />
          <span className="adm-check-text">
            <strong>{t("ai.allowUserKeys")}</strong>
            <span className="muted small">{t("ai.allowUserKeys.help")}</span>
          </span>
        </label>
        <label className="field">
          <span>{t("ai.monthlyLimit")}</span>
          <input value={limit} inputMode="numeric" onChange={(e) => setLimit(e.target.value.replace(/\D/g, ""))} maxLength={12} />
        </label>
        <label className="field">
          <span>{lt("cacheTtl")}</span>
          <input value={ttl} inputMode="numeric" onChange={(e) => setTtl(e.target.value.replace(/\D/g, ""))} maxLength={4} />
          <span className="adm-hint">{lt("cacheTtlHint")}</span>
        </label>
        <label className="field">
          <span>{lt("triageAttempts")}</span>
          <input value={attempts} inputMode="numeric" onChange={(e) => setAttempts(e.target.value.replace(/\D/g, ""))} maxLength={2} />
          <span className="adm-hint">{lt("triageAttemptsHint")}</span>
        </label>
        <label className="field">
          <span>{t("ai.orgInstructions")}</span>
          <textarea
            rows={4}
            maxLength={4000}
            value={instructions}
            onChange={(e) => setInstructions(e.target.value)}
            placeholder={t("ai.orgInstructions.placeholder")}
          />
          <span className="adm-hint">{t("ai.orgInstructions.hint")}</span>
        </label>
        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || !dirty}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </div>
      </form>
    </section>
  );
}

function UsageSection({ data }: { data: AdminAi }) {
  const t = useT();
  const since = new Date(data.usage.since * 1000).toLocaleDateString(intlLocale(), { day: "numeric", month: "long" });
  return (
    <section className="adm-card" aria-labelledby="ai-usage">
      <h2 id="ai-usage">{t("ai.usage")}</h2>
      <p className="adm-hint">{t("ai.usage.since", { date: since })}</p>
      {data.usage.users.length === 0 ? (
        <p className="muted adm-inline">
          <AiIcon size={16} /> {t("ai.usage.none")}
        </p>
      ) : (
        <>
          <h3 className="aiw-usage-h">{t("ai.usage.byUser")}</h3>
          <div className="adm-table-wrap">
            <table className="adm-table">
              <thead>
                <tr>
                  <th>{t("ai.usage.user")}</th>
                  <th className="num">{t("ai.usage.requests")}</th>
                  <th className="num">{t("ai.usage.inputTokens")}</th>
                  <th className="num">{t("ai.usage.outputTokens")}</th>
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
                    <td className="num" data-label={t("ai.usage.requests")}>
                      {n(u.requests)}
                    </td>
                    <td className="num" data-label={t("ai.usage.inputTokens")}>
                      {n(u.input_tokens)}
                    </td>
                    <td className="num" data-label={t("ai.usage.outputTokens")}>
                      {n(u.output_tokens)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <h3 className="aiw-usage-h">{t("ai.usage.byFeature")}</h3>
          <div className="adm-table-wrap">
            <table className="adm-table">
              <thead>
                <tr>
                  <th>{t("ai.usage.feature")}</th>
                  <th className="num">{t("ai.usage.requests")}</th>
                  <th className="num">{t("ai.usage.tokens")}</th>
                </tr>
              </thead>
              <tbody>
                {data.usage.features.map((f) => (
                  <tr key={f.feature}>
                    <td>{FEATURE_NAMES[f.feature] ? t(FEATURE_NAMES[f.feature]) : f.feature}</td>
                    <td className="num" data-label={t("ai.usage.requests")}>
                      {n(f.requests)}
                    </td>
                    <td className="num" data-label={t("ai.usage.tokens")}>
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
