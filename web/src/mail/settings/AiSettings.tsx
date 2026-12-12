import "../ai/write/aiWrite.css";
import { ProviderLogo } from "../../lib/ProviderLogo";
// Settings → AI (user's): status and usage, own provider, instructions, classification,
// notifications, daily summary, follow-ups, AI rules and turning AI off for the account.
import { useEffect, useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { api, type Label } from "../../api";
import { useToast } from "../../lib/toast";
import { Spinner } from "../../lib/ui";
import { SettingRow } from "./controls";
import {
  organize,
  type AiRule,
  type AiStatus,
  type OrganizeSettings,
  type ProviderInput,
  type ProviderKind,
  type ProviderTest,
  type RuleActions,
  type UserAiSettings,
} from "../ai/organize/organizeApi";
import { forgetOrganizeCaches } from "../ai/organize/hooks";
import { SummariesCheck } from "../ai/organize/AiQuickSettings";
import { ModelPicker, ModelsBar, NO_KEY_HINT, modelsReady, useModelDefaults, useProviderModels } from "../../lib/ModelPicker";
import { formatNumber } from "../../lib/i18n";
import { useT } from "./settings.i18n";
import { useT as useTzT } from "./push.i18n";
import { TimeZoneSetting } from "./TimeZoneSetting";

const fmt = { format: (n: number) => formatNumber(n) };

export function AiSettings() {
  const toast = useToast();
  const t = useT();
  const tzT = useTzT();
  const [status, setStatus] = useState<AiStatus | null>(null);
  const [user, setUser] = useState<UserAiSettings | null>(null);
  const [org, setOrg] = useState<OrganizeSettings | null>(null);
  const [labels, setLabels] = useState<Label[]>([]);
  const [saved, setSaved] = useState("");
  const [error, setError] = useState<string | null>(null);

  const loadStatus = () => organize.status().then(setStatus).catch(() => {});
  useEffect(() => {
    void loadStatus();
    organize.userSettings().then(setUser).catch((e) => setError(e instanceof Error ? e.message : t("error.load")));
    organize.settings().then(setOrg).catch(() => {});
    api.labels().then((r) => setLabels(r.labels)).catch(() => {});
  }, []);

  const saveUser = async (patch: Parameters<typeof organize.saveUserSettings>[0], msg = t("status.saved")) => {
    setSaved(t("status.saving"));
    try {
      setUser(await organize.saveUserSettings(patch));
      forgetOrganizeCaches();
      await loadStatus();
      setSaved(msg);
      return true;
    } catch (e) {
      setSaved("");
      toast(e instanceof Error ? e.message : t("error.save"));
      return false;
    }
  };
  const saveOrg = async (patch: Partial<OrganizeSettings>) => {
    setSaved(t("status.saving"));
    try {
      setOrg(await organize.saveSettings(patch));
      forgetOrganizeCaches();
      setSaved(t("status.saved"));
    } catch (e) {
      setSaved("");
      toast(e instanceof Error ? e.message : t("error.save"));
    }
  };

  if (error) return <p className="mset-note warn">{error}</p>;
  if (!user || !status)
    return (
      <div className="aio-center">
        <Spinner />
      </div>
    );

  const featureOff = (f: "triage" | "digest") => !user.org_features[f];

  return (
    <div className="mset-section">
      <SettingRow title={t("ai.status")} hint={t("ai.statusHint")} id="aio-s-status">
        {status.available ? (
          <div className="aio-status">
            <div>
              <strong>{status.provider}</strong> · <span className="aio-mono">{status.model}</span>
              {status.own_key && <span className="aio-chip aio-chip-soft">{t("ai.ownKeyChip")}</span>}
            </div>
            <div className="muted small">
              {status.monthly_limit
                ? t("ai.tokensMonthLimit", { used: fmt.format(status.month_tokens), limit: fmt.format(status.monthly_limit) })
                : status.own_key
                  ? t("ai.tokensMonth", { used: fmt.format(status.month_tokens) })
                  : t("ai.tokensMonthUnlimited", { used: fmt.format(status.month_tokens) })}
            </div>
            {!!status.monthly_limit && (
              <div className="aio-meter" role="meter" aria-valuemin={0} aria-valuemax={status.monthly_limit} aria-valuenow={status.month_tokens} aria-label={t("ai.usageAria")}>
                <span style={{ width: `${Math.min(100, (100 * status.month_tokens) / status.monthly_limit)}%` }} />
              </div>
            )}
          </div>
        ) : (
          <p className="mset-note warn">{status.reason ?? t("ai.unavailable")}</p>
        )}
      </SettingRow>

      <SettingRow title={t("ai.account")} hint={t("ai.accountHint")} id="aio-s-off">
        <label className="mset-check">
          <input type="checkbox" checked={user.disabled} onChange={(e) => void saveUser({ disabled: e.target.checked }, e.target.checked ? t("ai.turnedOff") : t("ai.turnedOn"))} />
          <span>{t("ai.turnOff")}</span>
        </label>
      </SettingRow>

      {user.allow_user_keys && <OwnProvider user={user} onSave={saveUser} />}

      <Instructions user={user} onSave={saveUser} />

      <SettingRow
        title={t("ai.triage")}
        hint={t("ai.triageHint")}
        id="aio-s-triage"
      >
        {featureOff("triage") && <p className="mset-note">{t("ai.triageOrgOff")}</p>}
        <fieldset className="mset-fieldset" disabled={user.disabled || featureOff("triage")}>
          <label className="mset-check">
            <input type="checkbox" checked={user.triage} onChange={(e) => void saveUser({ triage: e.target.checked })} />
            <span>{t("ai.triageCheck")}</span>
          </label>
          {org && (
            <>
              <label className="mset-check">
                <input type="checkbox" checked={org.triage_bulk} disabled={!user.triage} onChange={(e) => void saveOrg({ triage_bulk: e.target.checked })} />
                <span>
                  {t("ai.triageBulk")}
                  <span className="muted small mset-radio-hint">{t("ai.triageBulkHint")}</span>
                </span>
              </label>
              <label className="mset-check">
                <input type="checkbox" checked={org.auto_label} disabled={!user.triage} onChange={(e) => void saveOrg({ auto_label: e.target.checked })} />
                <span>
                  {t("ai.autoLabel")}
                  <span className="muted small mset-radio-hint">{t("ai.autoLabelHint")}</span>
                </span>
              </label>
            </>
          )}
          <SummariesCheck disabled={!user.triage} />
          <BackfillButton disabled={!user.triage || !status.available} />
        </fieldset>
      </SettingRow>

      {org && (
        <SettingRow title={t("ai.smartNotify")} hint={t("ai.smartNotifyHint")} id="aio-s-notif">
          <label className="mset-check">
            <input type="checkbox" checked={org.notify_only_important} disabled={user.disabled} onChange={(e) => void saveOrg({ notify_only_important: e.target.checked })} />
            <span>
              {t("ai.notifyImportant")}
              <span className="muted small mset-radio-hint">{t("ai.notifyImportantHint")}</span>
            </span>
          </label>
        </SettingRow>
      )}

      <SettingRow
        title={t("ai.digest")}
        hint={t("ai.digestHint")}
        id="aio-s-digest"
      >
        {featureOff("digest") && <p className="mset-note">{t("ai.digestOrgOff")}</p>}
        <fieldset className="mset-fieldset aio-inline" disabled={user.disabled || featureOff("digest")}>
          <label className="mset-check">
            <input type="checkbox" checked={user.digest} onChange={(e) => void saveUser({ digest: e.target.checked })} />
            <span>{t("ai.digestSend")}</span>
          </label>
          <label className="aio-inline">
            <span className="muted">{t("ai.digestAt")}</span>
            <select className="mset-select small" value={user.digest_hour} disabled={!user.digest} onChange={(e) => void saveUser({ digest_hour: Number(e.target.value) })} aria-label={t("ai.digestHourAria")}>
              {Array.from({ length: 24 }, (_, h) => (
                <option key={h} value={h}>
                  {String(h).padStart(2, "0")}:00
                </option>
              ))}
            </select>
          </label>
        </fieldset>
        <LastDigest />
      </SettingRow>

      <TimeZoneSetting value={user.timezone} disabled={user.disabled} onSave={(tz) => saveUser({ timezone: tz }, tzT("tz.saved"))} />

      {org && (
        <SettingRow title={t("ai.followups")} hint={t("ai.followupsHint")} id="aio-s-follow">
          <label className="aio-inline">
            <span>{t("ai.followupsAfter")}</span>
            <input
              type="number"
              className="mset-select small aio-num"
              min={1}
              max={30}
              defaultValue={org.followup_days}
              key={org.followup_days}
              disabled={user.disabled}
              onBlur={(e) => {
                const n = Math.round(Number(e.target.value));
                if (n >= 1 && n <= 30 && n !== org.followup_days) void saveOrg({ followup_days: n });
              }}
              aria-label={t("ai.followupsDaysAria")}
            />
            <span>{t("ai.followupsDays")}</span>
          </label>
        </SettingRow>
      )}

      <p className="mset-status muted small" role="status" aria-live="polite">
        {saved}
      </p>

      <AiRules labels={labels} disabled={user.disabled || !status.available} />

      <div className="mset-subsection">
        <h2>{t("ai.privacy")}</h2>
        <p className="muted small">{t("ai.privacyText")}</p>
      </div>
    </div>
  );
}

function BackfillButton({ disabled }: { disabled: boolean }) {
  const toast = useToast();
  const t = useT();
  const [busy, setBusy] = useState(false);
  return (
    <button
      type="button"
      className="btn outline small aio-mt"
      disabled={disabled || busy}
      onClick={async () => {
        setBusy(true);
        try {
          const r = await organize.backfill(25);
          toast(r.queued ? t("ai.backfillQueued", { count: r.queued }) : t("ai.backfillNone"));
        } catch (e) {
          toast(e instanceof Error ? e.message : t("ai.backfillFailed"));
        } finally {
          setBusy(false);
        }
      }}
    >
      {t("ai.backfill")}
    </button>
  );
}

function LastDigest() {
  const t = useT();
  const [d, setD] = useState<Awaited<ReturnType<typeof organize.digest>> | null>(null);
  useEffect(() => {
    organize.digest().then(setD).catch(() => {});
  }, []);
  if (!d?.digest) return <p className="muted small">{t("ai.noDigest")}</p>;
  const keys = { sent: "ai.digestSent", pending: "ai.digestPending", skipped: "ai.digestSkipped", error: "ai.digestError" } as const;
  const k = keys[d.digest.status as keyof typeof keys];
  const st = k ? t(k) : d.digest.status;
  return (
    <p className="muted small">
      {d.digest.reason
        ? t("ai.lastDigestReason", { day: d.digest.day, status: st, reason: d.digest.reason })
        : t("ai.lastDigest", { day: d.digest.day, status: st })}
    </p>
  );
}

function Instructions({ user, onSave }: { user: UserAiSettings; onSave: (p: { instructions: string }) => Promise<boolean> }) {
  const t = useT();
  const [text, setText] = useState(user.instructions);
  return (
    <SettingRow title={t("ai.instructions")} hint={t("ai.instructionsHint")} id="aio-s-instr">
      <textarea className="aio-textarea" rows={3} maxLength={2000} value={text} onChange={(e) => setText(e.target.value)} placeholder={t("ai.instructionsPlaceholder")} aria-labelledby="aio-s-instr" />
      <div className="aio-actions">
        <span className="muted small">{text.length}/2000</span>
        <button type="button" className="btn outline small" disabled={text === user.instructions} onClick={() => void onSave({ instructions: text })}>
          {t("ai.saveInstructions")}
        </button>
      </div>
    </SettingRow>
  );
}

function OwnProvider({ user, onSave }: { user: UserAiSettings; onSave: (p: { own: ProviderInput | null }, msg?: string) => Promise<boolean> }) {
  const toast = useToast();
  const t = useT();
  const own = user.own;
  const [kind, setKind] = useState<ProviderKind>(own?.kind ?? "anthropic");
  const [baseUrl, setBaseUrl] = useState(own?.base_url ?? "");
  const [key, setKey] = useState("");
  const [model, setModel] = useState(own?.model ?? "");
  const [fastModel, setFastModel] = useState(own?.fast_model ?? "");
  const [test, setTest] = useState<ProviderTest | null>(null);
  const [busy, setBusy] = useState(false);
  const cat = user.providers.find((p) => p.kind === kind);
  const sameKind = own?.kind === kind;
  const needsKey = cat?.needs_key !== false;
  const eff = (u: string) => u.trim().replace(/\/+$/, "") || cat?.default_base_url || "";
  const base = eff(baseUrl);
  // The saved key only works with the same provider and the same URL (the server doesn't send it elsewhere).
  const savedKeyUsable = sameKind && !!own?.has_key && base === eff(own?.base_url ?? "");
  const ready = modelsReady({ needsKey, keyTyped: !!key.trim(), savedKeyUsable, baseUrl: base });
  const models = useProviderModels(ready, JSON.stringify([kind, base, key.trim()]), () =>
    organize.listModels({ kind, base_url: baseUrl, api_key: key.trim() || undefined }),
  );
  useModelDefaults(models, { value: model, set: setModel, preferred: cat?.default_model }, { value: fastModel, set: setFastModel, preferred: cat?.default_fast_model });
  const idleHint = !base ? t("ai.needUrl") : NO_KEY_HINT;

  const input = (): ProviderInput => ({ kind, base_url: baseUrl, api_key: key || undefined, model, fast_model: fastModel });

  return (
    <SettingRow title={t("ai.own")} hint={t("ai.ownHint")} id="aio-s-own">
      <div className="aio-form">
        <div className="field">
          <span>{t("ai.provider")}</span>
          <div className="aip-chips" role="radiogroup" aria-label={t("ai.provider")}>
            {user.providers.map((p) => (
              <button
                key={p.kind}
                type="button"
                role="radio"
                aria-checked={kind === p.kind}
                className={`aip-chip${kind === p.kind ? " on" : ""}`}
                onClick={() => {
                  setKind(p.kind as ProviderKind);
                  setTest(null);
                  // When going back to the saved provider, its values; with another, empty (models are picked from the list).
                  const back = p.kind === own?.kind;
                  setBaseUrl(back ? own.base_url : "");
                  setModel(back ? own.model : "");
                  setFastModel(back ? own.fast_model : "");
                }}
              >
                <ProviderLogo kind={p.kind} size={18} />
                {p.label}
              </button>
            ))}
          </div>
        </div>
        <label className="field">
          <span>{t("ai.serverUrl")}</span>
          <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder={cat?.default_base_url || t("ai.serverUrlPlaceholder")} inputMode="url" />
        </label>
        <label className="field">
          <span>{needsKey ? t("ai.apiKey") : t("ai.apiKeyOptional")}</span>
          <input
            type="password"
            autoComplete="off"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            placeholder={sameKind && own?.has_key ? t("ai.keySaved", { hint: own.key_hint }) : needsKey ? t("ai.keyPaste") : t("ai.keyIfNeeded")}
          />
        </label>
        <ModelsBar state={models} idleHint={idleHint} />
        <div className="aio-grid-2">
          <ModelPicker label={t("ai.model")} value={model} onChange={setModel} state={models} idleHint={idleHint} placeholder={cat?.default_model || t("ai.modelPlaceholder")} />
          <ModelPicker
            label={t("ai.fastModel")}
            value={fastModel}
            onChange={setFastModel}
            state={models}
            idleHint={idleHint}
            emptyLabel={t("ai.sameAsMain")}
            placeholder={cat?.default_fast_model || t("ai.fastModelPlaceholder")}
          />
        </div>
        {own?.problem && sameKind && <p className="mset-note warn">{own.problem}</p>}
        {test && (
          <p className={`mset-note ${test.ok ? "ok" : "warn"}`} role="status">
            {test.ok ? t("ai.testOk", { model: test.model }) : test.error}
          </p>
        )}
        <div className="aio-actions">
          {own && (
            <button type="button" className="btn text danger small" disabled={busy} onClick={() => void onSave({ own: null }, t("ai.ownRemoved"))}>
              {t("action.remove")}
            </button>
          )}
          <button
            type="button"
            className="btn outline small"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              try {
                setTest(await organize.testProvider(input()));
              } catch (e) {
                toast(e instanceof Error ? e.message : t("ai.testFailed"));
              } finally {
                setBusy(false);
              }
            }}
          >
            {t("ai.test")}
          </button>
          <button
            type="button"
            className="btn primary small"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              if (await onSave({ own: input() }, t("ai.providerSaved"))) setKey("");
              setBusy(false);
            }}
          >
            {t("action.save")}
          </button>
        </div>
      </div>
    </SettingRow>
  );
}

// ---------- AI rules ----------

const ACTION_NAMES = [
  { key: "archive", nameKey: "ai.actArchive" },
  { key: "mark_read", nameKey: "ai.actMarkRead" },
  { key: "star", nameKey: "ai.actStar" },
  { key: "important", nameKey: "ai.actImportant" },
  { key: "notify", nameKey: "ai.actNotify" },
] as const satisfies readonly { key: Exclude<keyof RuleActions, "label_id">; nameKey: string }[];

function describe(a: RuleActions, labels: Label[], t: ReturnType<typeof useT>): string {
  const parts: string[] = [];
  if (a.label_id) parts.push(t("ai.actLabel", { name: labels.find((l) => l.id === a.label_id)?.name ?? t("ai.deletedLabel") }));
  for (const x of ACTION_NAMES) if (a[x.key]) parts.push(t(x.nameKey));
  return parts.join(" · ") || t("ai.noActions");
}

function AiRules({ labels, disabled }: { labels: Label[]; disabled: boolean }) {
  const toast = useToast();
  const t = useT();
  const [rules, setRules] = useState<AiRule[] | null>(null);
  const [adding, setAdding] = useState(false);
  useEffect(() => {
    organize.rules().then((r) => setRules(r.rules)).catch(() => setRules([]));
  }, []);

  return (
    <div className="mset-subsection">
      <div className="mset-section-head">
        <div>
          <h2>{t("ai.rules")}</h2>
          <p className="muted small">{t("ai.rulesLead")}</p>
        </div>
        {!adding && (
          <button type="button" className="btn outline" disabled={disabled} onClick={() => setAdding(true)}>
            <Plus size={16} aria-hidden="true" /> {t("ai.newRule")}
          </button>
        )}
      </div>
      {adding && (
        <RuleForm
          labels={labels}
          onCancel={() => setAdding(false)}
          onSaved={(r) => {
            setRules((l) => [...(l ?? []), r]);
            setAdding(false);
            toast(t("ai.ruleCreated"));
          }}
        />
      )}
      {rules === null ? (
        <Spinner />
      ) : rules.length === 0 ? (
        !adding && <p className="muted mset-empty-line">{t("ai.noRules")}</p>
      ) : (
        <ul className="mset-list">
          {rules.map((r) => (
            <li key={r.id} className="mset-list-row">
              <div className="mset-filter-desc">
                <div>
                  <strong>{r.condition}</strong>
                </div>
                <div className="muted small">{describe(r.actions, labels, t)}</div>
              </div>
              <div className="mset-list-actions">
                <label className="mset-check">
                  <input
                    type="checkbox"
                    checked={r.enabled}
                    onChange={async (e) => {
                      try {
                        const { rule } = await organize.updateRule(r.id, { enabled: e.target.checked });
                        setRules((l) => l?.map((x) => (x.id === r.id ? rule : x)) ?? null);
                      } catch (err) {
                        toast(err instanceof Error ? err.message : t("error.save"));
                      }
                    }}
                  />
                  <span>{t("ai.ruleActive")}</span>
                </label>
                <button
                  type="button"
                  className="icon-btn"
                  aria-label={t("ai.deleteRule")}
                  title={t("ai.deleteRule")}
                  onClick={async () => {
                    if (!confirm(t("ai.deleteRuleConfirm", { condition: r.condition }))) return;
                    try {
                      await organize.deleteRule(r.id);
                      setRules((l) => l?.filter((x) => x.id !== r.id) ?? null);
                    } catch (err) {
                      toast(err instanceof Error ? err.message : t("error.delete"));
                    }
                  }}
                >
                  <Trash2 size={18} />
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function RuleForm({ labels, onCancel, onSaved }: { labels: Label[]; onCancel: () => void; onSaved: (r: AiRule) => void }) {
  const t = useT();
  const [condition, setCondition] = useState("");
  const [actions, setActions] = useState<RuleActions>({});
  const [preview, setPreview] = useState<Awaited<ReturnType<typeof organize.previewRule>>["results"] | null>(null);
  const [busy, setBusy] = useState<"preview" | "save" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const any = !!actions.label_id || ACTION_NAMES.some((x) => actions[x.key]);

  return (
    <form
      className="aio-rule-form"
      onSubmit={async (e) => {
        e.preventDefault();
        setBusy("save");
        setError(null);
        try {
          onSaved((await organize.createRule({ condition, actions })).rule);
        } catch (err) {
          setError(err instanceof Error ? err.message : t("error.save"));
        } finally {
          setBusy(null);
        }
      }}
    >
      <label className="field">
        <span>{t("ai.when")}</span>
        <input value={condition} onChange={(e) => { setCondition(e.target.value); setPreview(null); }} maxLength={300} placeholder={t("ai.whenPlaceholder")} required />
      </label>
      <fieldset className="mset-fieldset">
        <legend>{t("ai.doThis")}</legend>
        <div className="aio-inline">
          <label className="mset-check">
            <input type="checkbox" checked={!!actions.label_id} disabled={!labels.length} onChange={(e) => setActions((a) => ({ ...a, label_id: e.target.checked ? labels[0]?.id : null }))} />
            <span>{t("ai.label")}</span>
          </label>
          {!!actions.label_id && (
            <select className="mset-select small" value={actions.label_id} onChange={(e) => setActions((a) => ({ ...a, label_id: e.target.value }))} aria-label={t("ai.label")}>
              {labels.map((l) => (
                <option key={l.id} value={l.id}>
                  {l.name}
                </option>
              ))}
            </select>
          )}
        </div>
        {ACTION_NAMES.map((x) => (
          <label key={x.key} className="mset-check">
            <input type="checkbox" checked={!!actions[x.key]} onChange={(e) => setActions((a) => ({ ...a, [x.key]: e.target.checked }))} />
            <span>{t(x.nameKey)}</span>
          </label>
        ))}
      </fieldset>
      {error && <p className="form-error" role="alert">{error}</p>}
      {preview && (
        <div className="aio-preview" role="status">
          <p className="small">
            {t("ai.previewCount", { matches: preview.filter((r) => r.matches).length, total: preview.length })}
          </p>
          <ul>
            {preview.map((r) => (
              <li key={r.message_id} className={r.matches ? "on" : "muted"}>
                {r.matches ? "✓" : "–"} <strong>{r.subject || t("noSubject")}</strong> <span className="small">{r.from}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="aio-actions">
        <button type="button" className="btn text" onClick={onCancel}>
          {t("action.cancel")}
        </button>
        <button
          type="button"
          className="btn outline"
          disabled={condition.trim().length < 3 || !!busy}
          onClick={async () => {
            setBusy("preview");
            setError(null);
            try {
              setPreview((await organize.previewRule(condition)).results);
            } catch (err) {
              setError(err instanceof Error ? err.message : t("ai.testFailed"));
            } finally {
              setBusy(null);
            }
          }}
        >
          {busy === "preview" ? t("ai.testing") : t("ai.testRecent")}
        </button>
        <button type="submit" className="btn primary" disabled={condition.trim().length < 3 || !any || !!busy}>
          {t("ai.saveRule")}
        </button>
      </div>
    </form>
  );
}
