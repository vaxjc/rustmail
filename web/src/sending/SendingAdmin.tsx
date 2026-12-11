// Admin → Sending mode: method, status and pause, checks, limits and warm-up,
// direct delivery queue, DKIM keys and (dedicated sending server) credentials.
import { useEffect, useState, type FormEvent } from "react";
import { KeyRound, Pause, Play, Plus, RotateCw, Trash2 } from "lucide-react";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { Dialog } from "../lib/ui";
import {
  CodeValue,
  ConfirmDialog,
  EmptyState,
  ErrorBox,
  errMsg,
  isDomain,
  Loading,
  PageHead,
  RefreshButton,
  StatusChip,
  useApi,
  usePageTitle,
} from "../admin/common";
import {
  sendingApi,
  type Credential,
  type DirectSettings,
  type DkimKey,
  type QueueFilter,
  type QueueItem,
  type SendingState,
  type ServerRole,
} from "./sendingApi";
import { SendMethodChooser } from "./SendMethod";
import { ReadinessPanel } from "./Readiness";
import "./sending.css";
import { formatDateTime } from "../lib/i18n";
import { useT } from "./i18n";

const fmt = (unix: number) => formatDateTime(unix * 1000, { dateStyle: "short", timeStyle: "short" });

// Server role (for the Admin menu): requested once per page load.
let rolePromise: Promise<ServerRole> | null = null;
export function useServerRole(): ServerRole | null {
  const [role, setRole] = useState<ServerRole | null>(null);
  useEffect(() => {
    rolePromise ??= sendingApi
      .state()
      .then((s) => s.role)
      .catch(() => {
        rolePromise = null;
        return "full" as ServerRole;
      });
    let alive = true;
    void rolePromise.then((r) => alive && setRole(r));
    return () => {
      alive = false;
    };
  }, []);
  return role;
}

export function SendingPage() {
  const t = useT();
  usePageTitle(t("page.title"));
  const { user } = useAuth();
  const { data, setData, error, loading, reload } = useApi(() => sendingApi.state());
  const relayRole = data?.role === "relay";
  return (
    <>
      <PageHead
        title={relayRole ? t("page.relayTitle") : t("page.title")}
        subtitle={
          relayRole
            ? t("page.relaySubtitle")
            : t("page.subtitle")
        }
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          {data.pause.paused && <PauseBanner state={data} onState={setData} />}
          {!relayRole && (
            <section className="adm-card" aria-labelledby="snd-method-h">
              <h2 id="snd-method-h">{t("page.howTitle")}</h2>
              <SendMethodChooser adminEmail={user?.email ?? ""} onSaved={() => void reload()} />
            </section>
          )}
          {(data.mode === "direct" || relayRole) && (
            <>
              <StatusCard state={data} onState={setData} />
              {relayRole && <ReadinessPanel />}
              {relayRole && <Credentials state={data} />}
              <DirectQueue />
              <SettingsForm state={data} onState={setData} />
              <DkimKeys />
            </>
          )}
        </>
      )}
    </>
  );
}

function PauseBanner({ state, onState }: { state: SendingState; onState: (s: SendingState) => void }) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  return (
    <div className="adm-banner danger" role="status">
      <Pause size={18} />
      <span>{t.rich("pause.banner", { date: fmt(state.pause.at), reason: state.pause.reason, b: (c) => <strong>{c}</strong> })}</span>
      <button
        type="button"
        className="btn primary"
        disabled={busy}
        onClick={async () => {
          setBusy(true);
          try {
            onState(await sendingApi.resume());
          } finally {
            setBusy(false);
          }
        }}
      >
        <Play size={16} /> {t("pause.resume")}
      </button>
    </div>
  );
}

function StatusCard({ state, onState }: { state: SendingState; onState: (s: SendingState) => void }) {
  const t = useT();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const c = state.counts;
  const s = state.submission;
  return (
    <section className="adm-card" aria-labelledby="snd-status-h">
      <div className="adm-card-head">
        <h2 id="snd-status-h">{t("status.title")}</h2>
        {state.pause.paused ? <StatusChip tone="bad">{t("status.paused")}</StatusChip> : <StatusChip tone="ok">{t("status.active")}</StatusChip>}
      </div>
      <div className="snd-stats">
        <div>
          <span className="snd-num">{c.pending}</span>
          <span className="muted">{t("status.queued")}</span>
        </div>
        <div>
          <span className="snd-num">{c.deferred}</span>
          <span className="muted">{t("status.retrying")}</span>
        </div>
        <div>
          <span className="snd-num">{c.sent_24h}</span>
          <span className="muted">{t("status.delivered24h")}</span>
        </div>
        <div>
          <span className="snd-num">{c.bounced_7d}</span>
          <span className="muted">{t("status.bounced7d")}</span>
        </div>
      </div>
      <dl className="adm-dl snd-dl">
        <dt>{t("status.ehlo")}</dt>
        <dd className="adm-mono">{state.settings.ehlo_name || state.hostname}</dd>
        <dt>{t("status.warmup")}</dt>
        <dd>
          {state.settings.warmup && state.warmup.cap_today != null
            ? t("status.warmupDay", { day: state.warmup.day ?? 1, cap: state.warmup.cap_today })
            : state.settings.warmup
              ? t("status.warmupDone")
              : t("status.disabled")}
        </dd>
        {state.role === "relay" && (
          <>
            <dt>{t("status.submission")}</dt>
            <dd>
              {s.enabled ? t("status.submissionPorts", { host: state.hostname }) : t("status.disabled")}{" "}
              {s.enabled && !s.tls_ready && <StatusChip tone="warn">{t("status.noCert")}</StatusChip>}
            </dd>
          </>
        )}
      </dl>
      {!state.pause.paused && (
        <div className="adm-form-actions snd-left">
          <button
            type="button"
            className="btn outline"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              try {
                onState(await sendingApi.pause());
                toast(t("pause.done"));
              } catch (e) {
                toast(errMsg(e));
              } finally {
                setBusy(false);
              }
            }}
          >
            <Pause size={16} /> {t("pause.button")}
          </button>
        </div>
      )}
    </section>
  );
}

const FILTERS: QueueFilter[] = ["pending", "deferred", "bounced", "sent"];

const STATUS: Record<QueueItem["status"], "ok" | "bad" | "warn" | "muted" | "info"> = {
  queued: "info",
  sending: "info",
  deferred: "warn",
  sent: "ok",
  bounced: "bad",
  expired: "bad",
};

function DirectQueue() {
  const t = useT();
  const toast = useToast();
  const [filter, setFilter] = useState<QueueFilter>("pending");
  const { data, error, loading, reload } = useApi(() => sendingApi.queue(filter), [filter]);
  const [removing, setRemoving] = useState<QueueItem | null>(null);
  return (
    <section className="adm-card" aria-labelledby="snd-queue-h">
      <div className="adm-card-head">
        <h2 id="snd-queue-h">{t("queue.title")}</h2>
        <RefreshButton onClick={() => void reload()} loading={loading} />
      </div>
      <div className="snd-tabs" role="tablist" aria-label={t("queue.filterLabel")}>
        {FILTERS.map((f) => (
          <button key={f} type="button" role="tab" aria-selected={filter === f} className={filter === f ? "on" : undefined} onClick={() => setFilter(f)}>
            {t(`queue.${f}`)}
            {data && f === "pending" && data.counts.pending > 0 && <span className="snd-count">{data.counts.pending}</span>}
            {data && f === "deferred" && data.counts.deferred > 0 && <span className="snd-count">{data.counts.deferred}</span>}
          </button>
        ))}
      </div>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && data.items.length === 0 && <EmptyState title={t("queue.emptyTitle")}>{t("queue.empty")}</EmptyState>}
      {data && data.items.length > 0 && (
        <ul className="snd-queue">
          {data.items.map((it) => {
            const tone = STATUS[it.status];
            const label = t(`queue.st.${it.status}`);
            const failed = it.recipients.filter((r) => r.status === "failed");
            return (
              <li key={it.id}>
                <div className="snd-q-head">
                  <span className="snd-q-route">
                    <span className="adm-mono">{it.from || t("queue.notice")}</span> → <strong>{it.rcpt_domain}</strong>
                  </span>
                  <StatusChip tone={tone}>{label}</StatusChip>
                </div>
                <p className="snd-q-rcpts adm-mono">{it.recipients.map((r) => r.address).join(", ")}</p>
                <p className="muted snd-q-meta">
                  {t("queue.attempts", { count: it.attempts })} · {t("queue.created", { date: fmt(it.created_at) })}
                  {(it.status === "deferred" || it.status === "queued") && ` · ${t("queue.next", { date: fmt(it.next_attempt_at) })}`}
                  {it.last_mx && ` · MX ${it.last_mx}`}
                  {it.source.startsWith("relay:") && ` · ${t("queue.credential", { name: it.source.slice(6) })}`}
                </p>
                {it.last_error && it.status !== "sent" && <p className="snd-q-err">{it.last_error}</p>}
                {failed.length > 0 && it.status !== "sent" && (
                  <p className="snd-q-err">
                    {failed.map((r) => `${r.address}: ${r.code ?? ""} ${r.message ?? ""}`).join(" · ")}
                  </p>
                )}
                {it.status !== "sent" && it.status !== "sending" && (
                  <div className="snd-q-actions">
                    <button
                      type="button"
                      className="btn small outline"
                      onClick={async () => {
                        try {
                          await sendingApi.retry(it.id);
                          toast(t("queue.retryDone"));
                          void reload();
                        } catch (e) {
                          toast(errMsg(e));
                        }
                      }}
                    >
                      <RotateCw size={14} /> {t("queue.retryNow")}
                    </button>
                    <button type="button" className="btn small text danger" onClick={() => setRemoving(it)}>
                      <Trash2 size={14} /> Borrar
                    </button>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {removing && (
        <ConfirmDialog
          title={t("queue.removeTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => {
            await sendingApi.remove(removing.id);
            void reload();
          }}
        >
          <p>{t.rich("queue.removeBody", { from: removing.from || "<>", domain: removing.rcpt_domain, b: (c) => <strong>{c}</strong> })}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function numField(v: string) {
  const n = Number(v.replace(/\D/g, ""));
  return Number.isFinite(n) ? n : 0;
}

function SettingsForm({ state, onState }: { state: SendingState; onState: (s: SendingState) => void }) {
  const t = useT();
  const toast = useToast();
  const [s, setS] = useState<DirectSettings>(state.settings);
  const [schedule, setSchedule] = useState(state.settings.warmup_schedule.join(", "));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setS(state.settings);
    setSchedule(state.settings.warmup_schedule.join(", "));
  }, [state.settings]);
  const set = <K extends keyof DirectSettings>(k: K, v: DirectSettings[K]) => setS((o) => ({ ...o, [k]: v }));
  const num = (k: keyof DirectSettings, label: string, hint?: string) => (
    <label className="field">
      <span>{label}</span>
      <input inputMode="numeric" value={String(s[k] ?? "")} onChange={(e) => set(k, numField(e.target.value) as never)} />
      {hint && <span className="adm-hint">{hint}</span>}
    </label>
  );
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    const plan = schedule
      .split(/[\s,;]+/)
      .filter(Boolean)
      .map(Number);
    if (plan.some((n) => !Number.isInteger(n) || n <= 0)) return setError(t("settings.invalidPlan"));
    setBusy(true);
    try {
      onState(await sendingApi.update({ settings: { ...s, warmup_schedule: plan } }));
      toast(t("settings.saved"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="snd-settings-h">
      <h2 id="snd-settings-h">{t("settings.title")}</h2>
      <p className="muted adm-lead">
        {t("settings.lead")}
      </p>
      <form onSubmit={save} noValidate>
        <h3 className="snd-sub">{t("settings.perSenderDomain")}</h3>
        <div className="snd-grid-4">
          {num("sender_hour", t("settings.senderHour"))}
          {num("sender_day", t("settings.senderDay"))}
          {num("domain_hour", t("settings.domainHour"))}
          {num("domain_day", t("settings.domainDay"))}
        </div>
        <label className="snd-check-row">
          <input type="checkbox" checked={s.warmup} onChange={(e) => set("warmup", e.target.checked)} />
          <span>{t("settings.warmup")}</span>
        </label>
        {s.warmup && (
          <label className="field">
            <span>{t("settings.plan")}</span>
            <input value={schedule} onChange={(e) => setSchedule(e.target.value)} spellCheck={false} />
            <span className="adm-hint">{t("settings.planHint")}</span>
          </label>
        )}
        <div className="snd-grid-4">
          {num("spike_10min", t("settings.spike"), t("settings.spikeHint"))}
          {num("per_destination", t("settings.perDestination"))}
          {num("concurrency", t("settings.concurrency"))}
          {num("max_age_hours", t("settings.maxAge"), t("settings.maxAgeHint"))}
          {num("delay_notice_hours", t("settings.delayNotice"), t("settings.delayNoticeHint"))}
        </div>
        <h3 className="snd-sub">{t("settings.network")}</h3>
        <div className="adm-grid-2 snd-grid">
          <label className="field">
            <span>{t("status.ehlo")}</span>
            <input value={s.ehlo_name} onChange={(e) => set("ehlo_name", e.target.value)} placeholder={state.hostname} autoCapitalize="none" spellCheck={false} />
            <span className="adm-hint">{t("settings.ehloHint", { host: state.hostname })}</span>
          </label>
          <label className="field">
            <span>{t("settings.ipFamily")}</span>
            <select value={s.ip_family} onChange={(e) => set("ip_family", e.target.value as DirectSettings["ip_family"])}>
              <option value="ipv4">{t("settings.ipv4")}</option>
              <option value="both">{t("settings.both")}</option>
              <option value="ipv6">{t("settings.ipv6")}</option>
            </select>
          </label>
          <label className="field">
            <span>{t("settings.publicIp")}</span>
            <input value={s.public_ip} onChange={(e) => set("public_ip", e.target.value.trim())} placeholder={t("settings.automatic")} spellCheck={false} />
          </label>
          <label className="field">
            <span>{t("settings.bindIpv4")}</span>
            <input value={s.bind_ipv4} onChange={(e) => set("bind_ipv4", e.target.value.trim())} placeholder={t("settings.bindPlaceholder")} spellCheck={false} />
            <span className="adm-hint">{t("settings.bindHint")}</span>
          </label>
        </div>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </div>
      </form>
    </section>
  );
}

function DkimKeys() {
  const t = useT();
  const { data, setData, error, reload } = useApi(() => sendingApi.dkim());
  const [domain, setDomain] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [removing, setRemoving] = useState<DkimKey | null>(null);
  const add = async (e: FormEvent) => {
    e.preventDefault();
    const d = domain.trim().toLowerCase();
    if (!isDomain(d)) return setErr(t("dkim.invalidDomain"));
    setBusy(true);
    setErr(null);
    try {
      setData(await sendingApi.dkimGenerate(d));
      setDomain("");
    } catch (x) {
      setErr(errMsg(x));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="snd-dkim-h">
      <h2 id="snd-dkim-h">{t("dkim.title")}</h2>
      <p className="muted adm-lead">
        {t("dkim.lead")}
      </p>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && data.keys.length === 0 && <EmptyState title={t("dkim.emptyTitle")}>{t("dkim.empty")}</EmptyState>}
      {data && data.keys.length > 0 && (
        <ul className="snd-keys">
          {data.keys.map((k) => (
            <li key={k.id}>
              <div className="snd-rec-head">
                <KeyRound size={16} />
                <strong>{k.domain}</strong>
                <span className="adm-mono">{k.selector}</span>
                <span className="snd-kind">{k.algorithm === "rsa" ? "RSA-2048" : "Ed25519"}</span>
                {k.active ? <StatusChip tone="ok">{t("dkim.signing")}</StatusChip> : <StatusChip tone="muted">{t("dkim.inactive")}</StatusChip>}
              </div>
              <p className="adm-hint">{t.rich("dkim.txtAt", { host: () => <span className="adm-mono">{k.dns_host}</span> })}</p>
              <CodeValue value={k.dns_value} copyLabel={t("dkim.copy", { selector: k.selector, domain: k.domain })} />
              <div className="snd-q-actions">
                <button type="button" className="btn small outline" onClick={async () => setData(await sendingApi.dkimActive(k.id, !k.active))}>
                  {k.active ? t("action.disable") : t("action.enable")}
                </button>
                {!k.active && (
                  <button type="button" className="btn small text danger" onClick={() => setRemoving(k)}>
                    <Trash2 size={14} /> {t("action.delete")}
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      <form className="snd-inline" onSubmit={add} noValidate>
        <label className="field">
          <span>{t("dkim.generateFor")}</span>
          <input value={domain} onChange={(e) => setDomain(e.target.value)} placeholder={t("dkim.domainPlaceholder")} autoCapitalize="none" spellCheck={false} />
        </label>
        <button className="btn outline" disabled={busy || !domain.trim()}>
          <Plus size={16} /> {t("dkim.generate")}
        </button>
      </form>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {removing && (
        <ConfirmDialog
          title={t("dkim.removeTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => setData(await sendingApi.dkimDelete(removing.id))}
        >
          <p>{t.rich("dkim.removeBody", { selector: removing.selector, domain: removing.domain, b: (c) => <strong className="adm-mono">{c}</strong> })}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function Credentials({ state }: { state: SendingState }) {
  const t = useT();
  const { data, setData, error, reload } = useApi(() => sendingApi.credentials());
  const [creating, setCreating] = useState(false);
  const [shown, setShown] = useState<{ username: string; password: string } | null>(null);
  const [removing, setRemoving] = useState<Credential | null>(null);
  return (
    <section className="adm-card" aria-labelledby="snd-creds-h">
      <div className="adm-card-head">
        <h2 id="snd-creds-h">{t("creds.title")}</h2>
        <button type="button" className="btn primary small" onClick={() => setCreating(true)}>
          <Plus size={16} /> {t("creds.new")}
        </button>
      </div>
      <p className="muted adm-lead">
        {t.rich("creds.lead", { host: () => <span className="adm-mono">{state.hostname}</span> })}
      </p>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && data.credentials.length === 0 && <EmptyState title={t("creds.emptyTitle")}>{t("creds.empty")}</EmptyState>}
      {data && data.credentials.length > 0 && (
        <ul className="snd-keys">
          {data.credentials.map((c) => (
            <li key={c.id}>
              <div className="snd-rec-head">
                <strong className="adm-mono">{c.username}</strong>
                {c.disabled ? <StatusChip tone="muted">{t("creds.disabled")}</StatusChip> : <StatusChip tone="ok">{t("creds.active")}</StatusChip>}
              </div>
              <p className="muted snd-q-meta">
                {c.allowed_domains.length ? t("creds.canSendAs", { domains: c.allowed_domains.join(", ") }) : t("creds.anyDomain")}
                {" · "}
                {c.last_used_at ? t("creds.lastUsed", { date: fmt(c.last_used_at) }) : t("creds.unused")}
                {c.note && ` · ${c.note}`}
              </p>
              <div className="snd-q-actions">
                <button type="button" className="btn small outline" onClick={async () => setData(await sendingApi.setCredentialDisabled(c.id, !c.disabled))}>
                  {c.disabled ? t("action.enable") : t("action.disable")}
                </button>
                <button type="button" className="btn small text danger" onClick={() => setRemoving(c)}>
                  <Trash2 size={14} /> {t("action.delete")}
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {creating && (
        <NewCredential
          onClose={() => setCreating(false)}
          onCreated={(username, password) => {
            setCreating(false);
            setShown({ username, password });
            void reload();
          }}
        />
      )}
      {shown && (
        <Dialog
          title={t("creds.createdTitle")}
          onClose={() => setShown(null)}
          footer={
            <button type="button" className="btn primary" onClick={() => setShown(null)}>
              {t("action.done")}
            </button>
          }
        >
          <p>{t("creds.copyNow")}</p>
          <dl className="adm-dl snd-dl">
            <dt>{t("creds.server")}</dt>
            <dd className="adm-mono">{state.hostname}</dd>
            <dt>{t("creds.port")}</dt>
            <dd>{t("creds.ports")}</dd>
            <dt>{t("creds.user")}</dt>
            <dd className="adm-mono">{shown.username}</dd>
          </dl>
          <CodeValue value={shown.password} copyLabel={t("creds.copyPassword")} />
        </Dialog>
      )}
      {removing && (
        <ConfirmDialog
          title={t("creds.removeTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => {
            await sendingApi.deleteCredential(removing.id);
            void reload();
          }}
        >
          <p>{t.rich("creds.removeBody", { user: removing.username, b: (c) => <strong className="adm-mono">{c}</strong> })}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function NewCredential({ onClose, onCreated }: { onClose: () => void; onCreated: (u: string, p: string) => void }) {
  const t = useT();
  const [username, setUsername] = useState("");
  const [domains, setDomains] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const list = domains.split(/[\s,;]+/).filter(Boolean);
      const r = await sendingApi.createCredential({ username: username.trim(), allowed_domains: list, note: note.trim() || undefined });
      onCreated(r.credential.username, r.password);
    } catch (e) {
      setError(errMsg(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("creds.newTitle")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || username.trim().length < 3} onClick={() => void submit()}>
            {busy ? t("creds.creating") : t("action.create")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("creds.user")}</span>
        <input value={username} onChange={(e) => setUsername(e.target.value)} placeholder={t("creds.usernamePlaceholder")} autoCapitalize="none" spellCheck={false} />
      </label>
      <label className="field">
        <span>{t("creds.domains")}</span>
        <input value={domains} onChange={(e) => setDomains(e.target.value)} placeholder={t("creds.domainsPlaceholder")} autoCapitalize="none" spellCheck={false} />
        <span className="adm-hint">{t("creds.domainsHint")}</span>
      </label>
      <label className="field">
        <span>{t("creds.note")}</span>
        <input value={note} onChange={(e) => setNote(e.target.value)} placeholder={t("creds.notePlaceholder")} />
      </label>
      <p className="adm-hint">{t("creds.passwordHint")}</p>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
