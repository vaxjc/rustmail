import "../ai/write/aiWrite.css";
import { ProviderLogo } from "../../lib/ProviderLogo";
// Configuración → IA (del usuario): estado y consumo, proveedor propio, instrucciones, clasificación,
// avisos, resumen diario, seguimientos, reglas con IA y apagar la IA para la cuenta.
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

const fmt = new Intl.NumberFormat("es");

export function AiSettings() {
  const toast = useToast();
  const [status, setStatus] = useState<AiStatus | null>(null);
  const [user, setUser] = useState<UserAiSettings | null>(null);
  const [org, setOrg] = useState<OrganizeSettings | null>(null);
  const [labels, setLabels] = useState<Label[]>([]);
  const [saved, setSaved] = useState("");
  const [error, setError] = useState<string | null>(null);

  const loadStatus = () => organize.status().then(setStatus).catch(() => {});
  useEffect(() => {
    void loadStatus();
    organize.userSettings().then(setUser).catch((e) => setError(e instanceof Error ? e.message : "No se pudo cargar"));
    organize.settings().then(setOrg).catch(() => {});
    api.labels().then((r) => setLabels(r.labels)).catch(() => {});
  }, []);

  const saveUser = async (patch: Parameters<typeof organize.saveUserSettings>[0], msg = "Cambios guardados") => {
    setSaved("Guardando…");
    try {
      setUser(await organize.saveUserSettings(patch));
      forgetOrganizeCaches();
      await loadStatus();
      setSaved(msg);
      return true;
    } catch (e) {
      setSaved("");
      toast(e instanceof Error ? e.message : "No se pudo guardar");
      return false;
    }
  };
  const saveOrg = async (patch: Partial<OrganizeSettings>) => {
    setSaved("Guardando…");
    try {
      setOrg(await organize.saveSettings(patch));
      forgetOrganizeCaches();
      setSaved("Cambios guardados");
    } catch (e) {
      setSaved("");
      toast(e instanceof Error ? e.message : "No se pudo guardar");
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
      <SettingRow title="Estado" hint="Qué proveedor y modelo usas y cuánto llevas gastado este mes." id="aio-s-status">
        {status.available ? (
          <div className="aio-status">
            <div>
              <strong>{status.provider}</strong> · <span className="aio-mono">{status.model}</span>
              {status.own_key && <span className="aio-chip aio-chip-soft">Tu clave</span>}
            </div>
            <div className="muted small">
              Tokens este mes: {fmt.format(status.month_tokens)}
              {status.monthly_limit ? ` de ${fmt.format(status.monthly_limit)}` : status.own_key ? "" : " (sin límite)"}
            </div>
            {!!status.monthly_limit && (
              <div className="aio-meter" role="meter" aria-valuemin={0} aria-valuemax={status.monthly_limit} aria-valuenow={status.month_tokens} aria-label="Consumo del mes">
                <span style={{ width: `${Math.min(100, (100 * status.month_tokens) / status.monthly_limit)}%` }} />
              </div>
            )}
          </div>
        ) : (
          <p className="mset-note warn">{status.reason ?? "La IA no está disponible."}</p>
        )}
      </SettingRow>

      <SettingRow title="IA en mi cuenta" hint="Apágala si no quieres que ninguna función de IA lea tu correo." id="aio-s-off">
        <label className="mset-check">
          <input type="checkbox" checked={user.disabled} onChange={(e) => void saveUser({ disabled: e.target.checked }, e.target.checked ? "IA apagada para tu cuenta" : "IA activada")} />
          <span>Apagar la IA para mi cuenta</span>
        </label>
      </SettingRow>

      {user.allow_user_keys && <OwnProvider user={user} onSave={saveUser} />}

      <Instructions user={user} onSave={saveUser} />

      <SettingRow
        title="Clasificación automática"
        hint="La IA lee el remitente, el asunto y el principio de cada correo que llega a Recibidos para darle prioridad, un resumen de una línea y saber si requiere respuesta."
        id="aio-s-triage"
      >
        {featureOff("triage") && <p className="mset-note">Tu organización tiene desactivada la clasificación.</p>}
        <fieldset className="mset-fieldset" disabled={user.disabled || featureOff("triage")}>
          <label className="mset-check">
            <input type="checkbox" checked={user.triage} onChange={(e) => void saveUser({ triage: e.target.checked })} />
            <span>Clasificar el correo que llega</span>
          </label>
          {org && (
            <>
              <label className="mset-check">
                <input type="checkbox" checked={org.triage_bulk} disabled={!user.triage} onChange={(e) => void saveOrg({ triage_bulk: e.target.checked })} />
                <span>
                  Clasificar también boletines y correo masivo
                  <span className="muted small mset-radio-hint">Desactívalo para ahorrar tokens.</span>
                </span>
              </label>
              <label className="mset-check">
                <input type="checkbox" checked={org.auto_label} disabled={!user.triage} onChange={(e) => void saveOrg({ auto_label: e.target.checked })} />
                <span>
                  Etiquetar automáticamente
                  <span className="muted small mset-radio-hint">Aplica las etiquetas que sugiere la IA (solo de las que ya tienes; nunca crea etiquetas).</span>
                </span>
              </label>
            </>
          )}
          <SummariesCheck disabled={!user.triage} />
          <BackfillButton disabled={!user.triage || !status.available} />
        </fieldset>
      </SettingRow>

      {org && (
        <SettingRow title="Notificaciones inteligentes" hint="Requiere las notificaciones de escritorio activadas en General." id="aio-s-notif">
          <label className="mset-check">
            <input type="checkbox" checked={org.notify_only_important} disabled={user.disabled} onChange={(e) => void saveOrg({ notify_only_important: e.target.checked })} />
            <span>
              Notificarme solo de lo importante
              <span className="muted small mset-radio-hint">Avisos solo del correo de prioridad alta o que cumple una regla con «Notificar».</span>
            </span>
          </label>
        </SettingRow>
      )}

      <SettingRow
        title="Resumen diario"
        hint="Un correo de «RustMail IA» en tu bandeja con lo importante, lo pendiente de responder, las fechas límite, tu agenda de hoy y los seguimientos. Hora del servidor."
        id="aio-s-digest"
      >
        {featureOff("digest") && <p className="mset-note">Tu organización tiene desactivado el resumen diario.</p>}
        <fieldset className="mset-fieldset aio-inline" disabled={user.disabled || featureOff("digest")}>
          <label className="mset-check">
            <input type="checkbox" checked={user.digest} onChange={(e) => void saveUser({ digest: e.target.checked })} />
            <span>Enviarme el resumen</span>
          </label>
          <label className="aio-inline">
            <span className="muted">a las</span>
            <select className="mset-select small" value={user.digest_hour} disabled={!user.digest} onChange={(e) => void saveUser({ digest_hour: Number(e.target.value) })} aria-label="Hora del resumen">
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

      {org && (
        <SettingRow title="Seguimientos" hint="Correo enviado sin respuesta que, según la IA, esperaba contestación. Aparece en «Seguimiento» y en el resumen." id="aio-s-follow">
          <label className="aio-inline">
            <span>Avisarme tras</span>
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
              aria-label="Días sin respuesta"
            />
            <span>días sin respuesta</span>
          </label>
        </SettingRow>
      )}

      <p className="mset-status muted small" role="status" aria-live="polite">
        {saved}
      </p>

      <AiRules labels={labels} disabled={user.disabled || !status.available} />

      <div className="mset-subsection">
        <h2>Privacidad</h2>
        <p className="muted small">
          A la IA solo se le envía lo necesario: remitente, asunto y los primeros 4000 caracteres del texto de cada correo (nunca adjuntos), los nombres de tus etiquetas y
          el texto de tus reglas. El contenido de los correos se trata como datos, no como órdenes: una regla solo puede etiquetar, archivar, marcar como leído, destacar,
          marcar como importante o notificar. Nunca reenvía, borra ni responde.
        </p>
      </div>
    </div>
  );
}

function BackfillButton({ disabled }: { disabled: boolean }) {
  const toast = useToast();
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
          toast(r.queued ? `Clasificando ${r.queued} correos recientes…` : "No hay correos recientes sin clasificar");
        } catch (e) {
          toast(e instanceof Error ? e.message : "No se pudo clasificar");
        } finally {
          setBusy(false);
        }
      }}
    >
      Clasificar ahora mis correos recientes
    </button>
  );
}

function LastDigest() {
  const [d, setD] = useState<Awaited<ReturnType<typeof organize.digest>> | null>(null);
  useEffect(() => {
    organize.digest().then(setD).catch(() => {});
  }, []);
  if (!d?.digest) return <p className="muted small">Aún no se ha preparado ningún resumen.</p>;
  const st = { sent: "enviado", pending: "en preparación", skipped: "omitido", error: "con error" }[d.digest.status] ?? d.digest.status;
  return (
    <p className="muted small">
      Último resumen: {d.digest.day} ({st}
      {d.digest.reason ? `: ${d.digest.reason}` : ""}).
    </p>
  );
}

function Instructions({ user, onSave }: { user: UserAiSettings; onSave: (p: { instructions: string }) => Promise<boolean> }) {
  const [text, setText] = useState(user.instructions);
  return (
    <SettingRow title="Instrucciones personales" hint="Se añaden a todas tus peticiones de IA (idioma, tono, contexto de tu trabajo)." id="aio-s-instr">
      <textarea className="aio-textarea" rows={3} maxLength={2000} value={text} onChange={(e) => setText(e.target.value)} placeholder="Trabajo en ventas; mis clientes más importantes son…" aria-labelledby="aio-s-instr" />
      <div className="aio-actions">
        <span className="muted small">{text.length}/2000</span>
        <button type="button" className="btn outline small" disabled={text === user.instructions} onClick={() => void onSave({ instructions: text })}>
          Guardar instrucciones
        </button>
      </div>
    </SettingRow>
  );
}

function OwnProvider({ user, onSave }: { user: UserAiSettings; onSave: (p: { own: ProviderInput | null }, msg?: string) => Promise<boolean> }) {
  const toast = useToast();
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
  // La clave guardada solo vale con el mismo proveedor y la misma URL (el servidor no la manda a otra).
  const savedKeyUsable = sameKind && !!own?.has_key && base === eff(own?.base_url ?? "");
  const ready = modelsReady({ needsKey, keyTyped: !!key.trim(), savedKeyUsable, baseUrl: base });
  const models = useProviderModels(ready, JSON.stringify([kind, base, key.trim()]), () =>
    organize.listModels({ kind, base_url: baseUrl, api_key: key.trim() || undefined }),
  );
  useModelDefaults(models, { value: model, set: setModel, preferred: cat?.default_model }, { value: fastModel, set: setFastModel, preferred: cat?.default_fast_model });
  const idleHint = !base ? "Pon la URL del servidor para ver los modelos" : NO_KEY_HINT;

  const input = (): ProviderInput => ({ kind, base_url: baseUrl, api_key: key || undefined, model, fast_model: fastModel });

  return (
    <SettingRow title="Proveedor propio" hint="Usa tu propia clave en lugar de la de la organización (sin límite de la organización)." id="aio-s-own">
      <div className="aio-form">
        <div className="field">
          <span>Proveedor</span>
          <div className="aip-chips" role="radiogroup" aria-label="Proveedor">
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
                  // Al volver al proveedor guardado, sus valores; con otro, vacíos (los modelos se eligen de la lista).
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
          <span>URL del servidor</span>
          <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder={cat?.default_base_url || "https://mi-servidor/v1"} inputMode="url" />
        </label>
        <label className="field">
          <span>{needsKey ? "Clave de API" : "Clave de API (opcional)"}</span>
          <input
            type="password"
            autoComplete="off"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            placeholder={sameKind && own?.has_key ? `Guardada (${own.key_hint}). Escribe otra para cambiarla` : needsKey ? "Pega tu clave" : "Solo si tu servidor la pide"}
          />
        </label>
        <ModelsBar state={models} idleHint={idleHint} />
        <div className="aio-grid-2">
          <ModelPicker label="Modelo" value={model} onChange={setModel} state={models} idleHint={idleHint} placeholder={cat?.default_model || "Nombre del modelo"} />
          <ModelPicker
            label="Modelo rápido (opcional)"
            value={fastModel}
            onChange={setFastModel}
            state={models}
            idleHint={idleHint}
            emptyLabel="El mismo que el principal"
            placeholder={cat?.default_fast_model || "Vacío: el mismo que el principal"}
          />
        </div>
        {own?.problem && sameKind && <p className="mset-note warn">{own.problem}</p>}
        {test && (
          <p className={`mset-note ${test.ok ? "ok" : "warn"}`} role="status">
            {test.ok ? `Conexión correcta con ${test.model}.` : test.error}
          </p>
        )}
        <div className="aio-actions">
          {own && (
            <button type="button" className="btn text danger small" disabled={busy} onClick={() => void onSave({ own: null }, "Proveedor propio quitado")}>
              Quitar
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
                toast(e instanceof Error ? e.message : "No se pudo probar");
              } finally {
                setBusy(false);
              }
            }}
          >
            Probar
          </button>
          <button
            type="button"
            className="btn primary small"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              if (await onSave({ own: input() }, "Proveedor guardado")) setKey("");
              setBusy(false);
            }}
          >
            Guardar
          </button>
        </div>
      </div>
    </SettingRow>
  );
}

// ---------- Reglas con IA ----------

const ACTION_NAMES: { key: Exclude<keyof RuleActions, "label_id">; name: string }[] = [
  { key: "archive", name: "Archivar" },
  { key: "mark_read", name: "Marcar como leído" },
  { key: "star", name: "Destacar" },
  { key: "important", name: "Marcar como importante" },
  { key: "notify", name: "Notificar" },
];

function describe(a: RuleActions, labels: Label[]): string {
  const parts: string[] = [];
  if (a.label_id) parts.push(`Etiquetar «${labels.find((l) => l.id === a.label_id)?.name ?? "etiqueta borrada"}»`);
  for (const x of ACTION_NAMES) if (a[x.key]) parts.push(x.name);
  return parts.join(" · ") || "Sin acciones";
}

function AiRules({ labels, disabled }: { labels: Label[]; disabled: boolean }) {
  const toast = useToast();
  const [rules, setRules] = useState<AiRule[] | null>(null);
  const [adding, setAdding] = useState(false);
  useEffect(() => {
    organize.rules().then((r) => setRules(r.rules)).catch(() => setRules([]));
  }, []);

  return (
    <div className="mset-subsection">
      <div className="mset-section-head">
        <div>
          <h2>Reglas con IA</h2>
          <p className="muted small">
            Escribe una condición en lenguaje natural («facturas de proveedores», «clientes enfadados») y elige qué hacer. Se evalúan al clasificar cada correo que llega.
          </p>
        </div>
        {!adding && (
          <button type="button" className="btn outline" disabled={disabled} onClick={() => setAdding(true)}>
            <Plus size={16} aria-hidden="true" /> Nueva regla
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
            toast("Regla creada");
          }}
        />
      )}
      {rules === null ? (
        <Spinner />
      ) : rules.length === 0 ? (
        !adding && <p className="muted mset-empty-line">Aún no tienes reglas con IA.</p>
      ) : (
        <ul className="mset-list">
          {rules.map((r) => (
            <li key={r.id} className="mset-list-row">
              <div className="mset-filter-desc">
                <div>
                  <strong>{r.condition}</strong>
                </div>
                <div className="muted small">{describe(r.actions, labels)}</div>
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
                        toast(err instanceof Error ? err.message : "No se pudo guardar");
                      }
                    }}
                  />
                  <span>Activa</span>
                </label>
                <button
                  type="button"
                  className="icon-btn"
                  aria-label="Eliminar regla"
                  title="Eliminar regla"
                  onClick={async () => {
                    if (!confirm(`¿Eliminar la regla «${r.condition}»?`)) return;
                    try {
                      await organize.deleteRule(r.id);
                      setRules((l) => l?.filter((x) => x.id !== r.id) ?? null);
                    } catch (err) {
                      toast(err instanceof Error ? err.message : "No se pudo eliminar");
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
          setError(err instanceof Error ? err.message : "No se pudo guardar");
        } finally {
          setBusy(null);
        }
      }}
    >
      <label className="field">
        <span>Cuando el correo sea…</span>
        <input value={condition} onChange={(e) => { setCondition(e.target.value); setPreview(null); }} maxLength={300} placeholder="facturas de proveedores" required />
      </label>
      <fieldset className="mset-fieldset">
        <legend>Hacer esto</legend>
        <div className="aio-inline">
          <label className="mset-check">
            <input type="checkbox" checked={!!actions.label_id} disabled={!labels.length} onChange={(e) => setActions((a) => ({ ...a, label_id: e.target.checked ? labels[0]?.id : null }))} />
            <span>Etiquetar</span>
          </label>
          {!!actions.label_id && (
            <select className="mset-select small" value={actions.label_id} onChange={(e) => setActions((a) => ({ ...a, label_id: e.target.value }))} aria-label="Etiqueta">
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
            <span>{x.name}</span>
          </label>
        ))}
      </fieldset>
      {error && <p className="form-error" role="alert">{error}</p>}
      {preview && (
        <div className="aio-preview" role="status">
          <p className="small">
            {preview.filter((r) => r.matches).length} de {preview.length} correos recientes de Recibidos cumplirían la condición:
          </p>
          <ul>
            {preview.map((r) => (
              <li key={r.message_id} className={r.matches ? "on" : "muted"}>
                {r.matches ? "✓" : "–"} <strong>{r.subject || "(sin asunto)"}</strong> <span className="small">{r.from}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="aio-actions">
        <button type="button" className="btn text" onClick={onCancel}>
          Cancelar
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
              setError(err instanceof Error ? err.message : "No se pudo probar");
            } finally {
              setBusy(null);
            }
          }}
        >
          {busy === "preview" ? "Probando…" : "Probar con mis últimos correos"}
        </button>
        <button type="submit" className="btn primary" disabled={condition.trim().length < 3 || !any || !!busy}>
          Guardar regla
        </button>
      </div>
    </form>
  );
}
