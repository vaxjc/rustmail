import { useEffect, useRef, useState, type FormEvent } from "react";
import { useSearchParams } from "react-router-dom";
import { AlertTriangle, CheckCircle2, Circle, Cloud, Inbox, MinusCircle, Send, XCircle } from "lucide-react";
import { api, type CfApplyResult, type CfConnection, type CfDomainStatus, type CfPart, type CfStep } from "../api";
import { useToast } from "../lib/toast";
import { CodeValue, ConfirmDialog, ErrorBox, Loading, StatusChip, errMsg, useApi } from "./common";
import { t as tr, useT } from "./settings.i18n";

const TOKEN_PERMS = [
  ["cf.perm.dns", "cf.perm.edit"],
  ["cf.perm.zone", "cf.perm.read"],
  ["cf.perm.zoneSettings", "cf.perm.edit"],
  ["cf.perm.routingRules", "cf.perm.edit"],
  ["cf.perm.workers", "cf.perm.edit"],
  ["cf.perm.sending", "cf.perm.edit"],
] as const;

/**
 * Link that opens the Cloudflare token form with the permissions already ticked
 * (URL template documented by Cloudflare). Keys Cloudflare doesn't recognize are
 * ignored without error, so at worst some will have to be ticked by hand.
 */
const TOKEN_TEMPLATE_KEYS = [
  { key: "dns", type: "edit" },
  { key: "zone", type: "read" },
  { key: "zone_settings", type: "edit" },
  { key: "email_routing_rules", type: "edit" },
  { key: "workers_scripts", type: "edit" },
  { key: "email_sending", type: "edit" },
  { key: "account_settings", type: "read" },
];
export function tokenTemplateUrl(): string {
  const p = new URLSearchParams({
    permissionGroupKeys: JSON.stringify(TOKEN_TEMPLATE_KEYS),
    accountId: "*",
    zoneId: "all",
    name: tr("cf.tokenName"),
  });
  return `https://dash.cloudflare.com/profile/api-tokens?${p.toString()}`;
}

/** The same permissions for the OAuth client (see SCOPES in src/api/cloudflare.rs). */
const OAUTH_SCOPES = "zone.read dns.write zone-settings.write email-routing-rule.write workers-scripts.edit email-sending.write offline_access";

/** Automatic domain setup with the Cloudflare API. */
export function CloudflarePanel({ domainId, domainName, onChanged }: { domainId: string; domainName: string; onChanged: () => void }) {
  const conn = useApi(() => api.adminCloudflare(), []);
  const [editing, setEditing] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);
  const toast = useToast();
  const t = useT();
  // Back from "Connect with Cloudflare": with the permission given, the setup runs without another click.
  const [params, setParams] = useSearchParams();
  const [back] = useState(() => params.get("cloudflare"));
  useEffect(() => {
    if (!back) return;
    setParams(
      (prev) => {
        prev.delete("cloudflare");
        return prev;
      },
      { replace: true },
    );
    if (back === "connected") toast(t("cf.connected.toast"));
  }, [back]);
  const backError =
    !back || back === "connected"
      ? null
      : back === "denied"
        ? t("connect.denied")
        : back === "expired"
          ? t("connect.expired")
          : back === "no_zones"
            ? t("connect.noZones")
            : t("connect.failed");

  if (conn.error) return <section className="adm-card"><ErrorBox error={conn.error} onRetry={() => void conn.reload()} /></section>;
  if (!conn.data) return <section className="adm-card"><Loading /></section>;

  const connected = conn.data.connected && !editing;
  return (
    <section className="adm-card cf-card" aria-labelledby="cf-title">
      <div className="adm-card-head">
        <h2 id="cf-title" className="cf-title">
          <Cloud size={20} aria-hidden /> {t("cf.title")}
        </h2>
        {conn.data.connected && !editing && <StatusChip tone="ok">
            {conn.data.method === "oauth" ? t("cf.connected.oauth") : t("cf.connected", { hint: conn.data.token_hint ?? "" })}
          </StatusChip>}
      </div>
      {backError && (
        <div className="adm-banner danger" role="alert">
          <AlertTriangle size={18} aria-hidden /> <span>{backError}</span>
        </div>
      )}
      {!connected ? (
        <ConnectForm
          domainId={domainId}
          conn={conn.data}
          onClient={conn.setData}
          domainName={domainName}
          canCancel={conn.data.connected}
          onCancel={() => setEditing(false)}
          onConnected={(c) => {
            conn.setData(c);
            setEditing(false);
            toast(t("cf.connected.toast"));
          }}
        />
      ) : (
        <>
          {conn.data.error && (
            <div className="adm-banner danger" role="alert">
              <AlertTriangle size={18} aria-hidden /> <span>{conn.data.error}</span>
            </div>
          )}
          <DomainSetup domainId={domainId} domainName={domainName} onChanged={onChanged} auto={back === "connected"} />
          <div className="cf-foot">
            <button type="button" className="btn text small" onClick={() => setEditing(true)}>
              {conn.data.method === "oauth" ? t("cf.changeConnection") : t("cf.changeToken")}
            </button>
            <button type="button" className="btn text small danger" onClick={() => setDisconnecting(true)}>
              {t("cf.disconnect")}
            </button>
          </div>
        </>
      )}
      {disconnecting && (
        <ConfirmDialog
          title={t("cf.disconnect.title")}
          confirmLabel={t("cf.disconnect")}
          danger
          onClose={() => setDisconnecting(false)}
          onConfirm={async () => {
            conn.setData(await api.adminCloudflareDisconnect());
            toast(t("cf.disconnect.done"));
          }}
        >
          <p>{conn.data.method === "oauth" ? t("cf.disconnect.oauthBody") : t("cf.disconnect.body")}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

/** "Connect with Cloudflare": the button, or how to create the OAuth client it needs the first time. */
function OauthConnect({ domainId, conn, onClient }: { domainId: string; conn: CfConnection; onClient: (c: CfConnection) => void }) {
  const t = useT();
  const [id, setId] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const attempt = async (f: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  const go = () =>
    attempt(async () => {
      window.location.assign((await api.adminCloudflareOauthStart(`/admin/domains/${encodeURIComponent(domainId)}`)).url);
    });
  const save = (value: string) =>
    attempt(async () => {
      onClient(await api.adminCloudflareOauthClient(value));
      setId("");
      setBusy(false);
    });
  const problem = error && (
    <p className="form-error" role="alert">
      {error}
    </p>
  );
  if (conn.oauth.client_id)
    return (
      <>
        <div className="cf-oneclick">
          <div>
            <strong>{t("cf.oauth.title")}</strong>
            <span className="adm-hint">{t("cf.oauth.hint")}</span>
          </div>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void go()}>
            <Cloud size={16} aria-hidden /> {t("cf.oauth.connect")}
          </button>
        </div>
        {problem}
        {!conn.oauth.from_env && (
          <button type="button" className="btn text small" disabled={busy} onClick={() => void save("")}>
            {t("cf.oauth.forget")}
          </button>
        )}
      </>
    );
  return (
    <details className="cf-details">
      <summary>{t("cf.oauth.setup")}</summary>
      <p className="adm-hint">{t("cf.oauth.setupLead")}</p>
      <ol>
        <li>{t.rich("cf.oauth.step.create", { b: (c) => <strong>{c}</strong> })}</li>
        <li>
          {t.rich("cf.oauth.step.redirect", { b: (c) => <strong>{c}</strong> })}
          <CodeValue value={conn.oauth.redirect_uri} copyLabel={t("cf.oauth.copyRedirect")} />
        </li>
        <li>{t.rich("cf.oauth.step.public", { b: (c) => <strong>{c}</strong> })}</li>
        <li>
          {t("cf.oauth.step.scopes")}
          <CodeValue value={OAUTH_SCOPES} copyLabel={t("cf.oauth.copyScopes")} />
        </li>
        <li>
          {t.rich("cf.oauth.step.worker", { b: (c) => <strong>{c}</strong> })}
          <CodeValue value="rustmail-email" copyLabel={t("cf.oauth.copyWorker")} />
        </li>
      </ol>
      <label className="field">
        <span>{t("cf.oauth.clientId")}</span>
        <input value={id} onChange={(e) => setId(e.target.value)} autoComplete="off" autoCapitalize="none" spellCheck={false} />
      </label>
      {problem}
      <div className="adm-form-actions">
        <button type="button" className="btn outline" disabled={busy || !id.trim()} onClick={() => void save(id)}>
          {t("action.save")}
        </button>
      </div>
    </details>
  );
}

function ConnectForm({
  domainId,
  conn,
  onClient,
  domainName,
  canCancel,
  onCancel,
  onConnected,
}: {
  domainId: string;
  conn: CfConnection;
  onClient: (c: CfConnection) => void;
  domainName: string;
  canCancel: boolean;
  onCancel: () => void;
  onConnected: (c: Awaited<ReturnType<typeof api.adminCloudflare>>) => void;
}) {
  const t = useT();
  const dns = useApi(() => api.sendingSetup(domainId), [domainId]);
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onConnected(await api.adminCloudflareConnect(token.trim()));
      setToken("");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form onSubmit={(e) => void submit(e)}>
      <p className="muted adm-lead">{t.rich("cf.lead", { domain: <strong>{domainName}</strong> })}</p>
      {dns.data && dns.data.nameservers.length > 0 && (
        <p className={`adm-banner ${dns.data.dns_at_cloudflare ? "info" : "warn"}`}>
          {dns.data.dns_at_cloudflare ? t("cf.dnsHere", { domain: domainName }) : t("cf.dnsElsewhere", { domain: domainName, ns: dns.data.nameservers[0] })}
        </p>
      )}
      <OauthConnect domainId={domainId} conn={conn} onClient={onClient} />
      {conn.oauth.client_id && <p className="adm-hint">{t("cf.oauth.orToken")}</p>}
      <ol className="cf-steps">
        <li>
          <a className="btn outline" href={tokenTemplateUrl()} target="_blank" rel="noopener noreferrer">
            <Cloud size={16} aria-hidden /> {t("cf.createToken")}
          </a>
          <span className="adm-hint">{t.rich("cf.createToken.hint", { b: (c) => <strong>{c}</strong> })}</span>
        </li>
        <li>{t("cf.step.paste")}</li>
        <li>{t.rich("cf.step.setup", { b: (c) => <strong>{c}</strong> })}</li>
      </ol>
      <details className="cf-details">
        <summary>{t("cf.perms.summary")}</summary>
        <ol>
          <li>{t.rich("cf.perms.where", { b: (c) => <strong>{c}</strong> })}</li>
          <li>{t("cf.perms.add")}</li>
        </ol>
        <ul className="cf-perms">
          {TOKEN_PERMS.map(([p, a]) => (
            <li key={p}>
              <span>{t(p)}</span> <strong>{t(a)}</strong>
            </li>
          ))}
        </ul>
        <ol start={3}>
          <li>{t.rich("cf.perms.resources", { b: (c) => <strong>{c}</strong> })}</li>
          <li>{t("cf.perms.copy")}</li>
        </ol>
        <p className="adm-hint">{t.rich("cf.perms.storage", { em: (c) => <em>{c}</em> })}</p>
      </details>
      <label className="field">
        <span>{t("cf.token")}</span>
        <input
          type="password"
          value={token}
          onChange={(e) => setToken(e.target.value)}
          autoComplete="off"
          spellCheck={false}
          autoCapitalize="none"
          placeholder={t("cf.token.placeholder")}
          required
        />
      </label>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        {canCancel && (
          <button type="button" className="btn text" onClick={onCancel}>
            {t("action.cancel")}
          </button>
        )}
        <button type="submit" className="btn primary" disabled={busy || token.trim().length < 20}>
          {busy ? t("cf.checking") : t("cf.connect")}
        </button>
      </div>
    </form>
  );
}

function defaultInboundUrl(st: CfDomainStatus): string {
  if (st.inbound_url.startsWith("https://")) return st.inbound_url;
  if (window.location.protocol === "https:") return `${window.location.origin}/api/inbound`;
  return "";
}

function Check({ label, part, okWhen = (v) => v === true, hint }: { label: string; part?: CfPart<unknown>; okWhen?: (v: unknown) => boolean; hint?: string }) {
  const t = useT();
  let icon = <Circle size={18} aria-hidden className="cf-i-pending" />;
  let state = t("cf.pending");
  let detail: string | undefined = hint;
  if (part && !part.ok) {
    icon = <XCircle size={18} aria-hidden className="cf-i-bad" />;
    state = t("cf.checkFailed");
    detail = part.error;
  } else if (part && part.ok && okWhen(part.value)) {
    icon = <CheckCircle2 size={18} aria-hidden className="cf-i-ok" />;
    state = t("action.done");
    detail = undefined;
  }
  return (
    <li className="cf-check">
      {icon}
      <div>
        <span>{label}</span>
        <span className="sr-only">: {state}</span>
        {detail && <small>{detail}</small>}
      </div>
    </li>
  );
}

/** `pending`: nothing failed, it just isn't finished. */
export function StepsList({ result, pending = false }: { result: CfApplyResult; pending?: boolean }) {
  const t = useT();
  const icon = (s: CfStep) =>
    s.status === "ok" ? <CheckCircle2 size={16} className="cf-i-ok" aria-hidden /> :
    s.status === "skip" ? <MinusCircle size={16} className="cf-i-pending" aria-hidden /> :
    s.status === "warn" ? <AlertTriangle size={16} className="cf-i-warn" aria-hidden /> :
    <XCircle size={16} className="cf-i-bad" aria-hidden />;
  return (
    <div className={`cf-result ${pending ? "wait" : result.ok ? "ok" : "bad"}`} role="status">
      <strong>{pending ? t("cf.pending") : result.ok ? t("cf.ready") : t("cf.stoppedAtStep")}</strong>
      <ul>
        {result.steps.map((s, i) => (
          <li key={i}>
            {icon(s)} <span>{s.detail}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function DomainSetup({
  domainId,
  domainName,
  onChanged,
  auto = false,
}: {
  domainId: string;
  domainName: string;
  onChanged: () => void;
  /** Run the whole setup as soon as the status is known (just connected). */
  auto?: boolean;
}) {
  const st = useApi(() => api.adminCloudflareDomain(domainId), [domainId]);
  const toast = useToast();
  const t = useT();
  const [url, setUrl] = useState("");
  const [replace, setReplace] = useState(false);
  const [setRelay, setSetRelay] = useState(true);
  const [busy, setBusy] = useState<"receive" | "send" | "all" | null>(null);
  const [result, setResult] = useState<{ kind: "receive" | "send" | "all"; r: CfApplyResult } | null>(null);

  useEffect(() => {
    if (st.data) {
      setUrl((u) => u || defaultInboundUrl(st.data!));
      setSetRelay(!st.data.send?.relay_is_cloudflare);
    }
  }, [st.data]);

  // Once, and only if nothing of the owner's would be replaced: other MX records or another sending server are asked about.
  const started = useRef(false);
  useEffect(() => {
    const d = st.data;
    if (!auto || started.current || !d?.zone) return;
    started.current = true;
    const inbound = defaultInboundUrl(d);
    const mx = d.receive!.conflicting_mx;
    if (d.receive!.ready && d.send!.ready) return;
    if (!inbound || !mx.ok || mx.value.length > 0) return;
    void applyAll(inbound, !d.send!.other_relay);
  }, [auto, st.data]);

  if (st.error) return <ErrorBox error={st.error} onRetry={() => void st.reload()} />;
  if (!st.data) return <Loading text={t("cf.querying")} />;
  const s = st.data;
  if (!s.zone)
    return (
      <div className="adm-banner warn">
        <AlertTriangle size={18} aria-hidden />
        <span>{t.rich("cf.noZone", { domain: <strong>{domainName}</strong> })}</span>
      </div>
    );

  const rec = s.receive!;
  const send = s.send!;
  const conflicts = rec.conflicting_mx.ok ? rec.conflicting_mx.value : [];
  const urlOk = /^https:\/\/\S+$/.test(url.trim());

  const apply = async (kind: "receive" | "send") => {
    setBusy(kind);
    setResult(null);
    try {
      const r =
        kind === "receive"
          ? await api.adminCloudflareReceive(domainId, { inbound_url: url.trim(), replace_mx: replace })
          : await api.adminCloudflareSend(domainId, { set_relay: setRelay });
      setResult({ kind, r });
      if (r.ok) toast(kind === "receive" ? t("cf.receive.done") : t("cf.send.done"));
      await st.reload();
      onChanged();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setBusy(null);
    }
  };

  /** Receiving then sending; stops at the first failure. */
  async function applyAll(inbound = url.trim(), relay = setRelay) {
    setBusy("all");
    setResult(null);
    try {
      const r1 = await api.adminCloudflareReceive(domainId, { inbound_url: inbound, replace_mx: replace });
      let r: CfApplyResult = r1;
      if (r1.ok) {
        const r2 = await api.adminCloudflareSend(domainId, { set_relay: relay });
        r = { ok: r2.ok, error: r2.error, steps: [...r1.steps, ...r2.steps] };
      }
      setResult({ kind: "all", r });
      if (r.ok) toast(t("cf.all.done", { domain: domainName }));
      await st.reload();
      onChanged();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setBusy(null);
    }
  }
  const allReady = rec.ready && send.ready;
  const blockedByMx = conflicts.length > 0 && !replace;

  return (
    <>
    <div className={`cf-oneclick ${allReady ? "ok" : ""}`}>
      <div>
        <strong>{allReady ? t("cf.all.ready", { domain: domainName }) : t("cf.all.oneClick")}</strong>
        <span className="adm-hint">
          {allReady
            ? t("cf.all.readyHint")
            : !urlOk
              ? t("cf.all.needUrl")
              : blockedByMx
                ? t("cf.all.confirmMx")
                : t("cf.all.hint")}
        </span>
      </div>
      <button type="button" className="btn primary" onClick={() => void applyAll()} disabled={busy !== null || !urlOk || blockedByMx}>
        {busy === "all" ? t("cf.configuring") : allReady ? t("cf.all.reapply") : t("cf.all.setup")}
      </button>
    </div>
    {result?.kind === "all" && <StepsList result={result.r} />}
    <div className="cf-grid">
      <div className="cf-block">
        <div className="cf-block-head">
          <h3>
            <Inbox size={18} aria-hidden /> {t("cf.receive")}
          </h3>
          <StatusChip tone={rec.ready ? "ok" : "warn"}>{rec.ready ? t("cf.ready") : t("cf.pending")}</StatusChip>
        </div>
        <ul className="cf-checks">
          {!rec.below_zone && (
            <Check label={t("cf.check.routing")} part={rec.routing} okWhen={(v) => (v as { enabled: boolean }).enabled} />
          )}
          <Check
            label={t("cf.check.mx")}
            part={rec.dns}
            okWhen={(v) => (v as { missing: unknown[] }).missing.length === 0}
          />
          <Check label={t("cf.check.worker", { name: s.worker_name })} part={rec.worker_deployed} />
          {rec.below_zone ? (
            <Check
              label={t("cf.check.rules")}
              part={rec.address_rules ?? undefined}
              okWhen={(v) => (v as { missing: string[] }).missing.length === 0}
              hint={rec.address_rules?.ok ? rec.address_rules.value.missing.slice(0, 5).join(", ") : undefined}
            />
          ) : (
            <Check label={t("cf.check.catchAll")} part={rec.catch_all_to_worker ?? undefined} />
          )}
          <Check label={t("cf.check.inboundMode")} part={{ ok: true, value: rec.inbound_mode === "cloudflare" }} />
        </ul>
        {rec.below_zone && <p className="adm-hint">{t("cf.belowZone", { domain: domainName, zone: s.zone.name })}</p>}
        {conflicts.length > 0 && (
          <div className="adm-banner warn">
            <AlertTriangle size={18} aria-hidden />
            <div>
              <p>
                {t("cf.conflicts", { domain: domainName })}{" "}
                {conflicts.map((c) => (
                  <code key={c.id ?? c.content} className="cf-code">
                    {c.priority ?? 0} {c.content}
                  </code>
                ))}
              </p>
              <label className="cf-confirm">
                <input type="checkbox" checked={replace} onChange={(e) => setReplace(e.target.checked)} /> {t("cf.replaceMx")}
              </label>
            </div>
          </div>
        )}
        <label className="field">
          <span>{t("cf.workerUrl")}</span>
          <input
            type="url"
            inputMode="url"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder={t("cf.workerUrl.placeholder")}
            spellCheck={false}
            autoCapitalize="none"
          />
          <small className="adm-hint">{t("cf.workerUrl.hint")}</small>
        </label>
        <div className="adm-form-actions">
          <button
            type="button"
            className="btn primary"
            onClick={() => void apply("receive")}
            disabled={busy !== null || !urlOk || (conflicts.length > 0 && !replace)}
          >
            {busy === "receive" ? t("cf.configuring") : rec.ready ? t("cf.reapply") : t("cf.receive.setup")}
          </button>
        </div>
        {result?.kind === "receive" && <StepsList result={result.r} />}
      </div>

      <div className="cf-block">
        <div className="cf-block-head">
          <h3>
            <Send size={18} aria-hidden /> {t("cf.send")}
          </h3>
          <StatusChip tone={send.ready ? "ok" : "warn"}>{send.ready ? t("cf.ready") : t("cf.pending")}</StatusChip>
        </div>
        <ul className="cf-checks">
          <Check label={t("cf.check.subdomain")} part={send.subdomain} okWhen={(v) => v !== null} />
          <Check
            label={t("cf.check.records")}
            part={send.records}
            okWhen={(v) => {
              const list = v as { present: boolean }[];
              return list.length > 0 && list.every((r) => r.present);
            }}
          />
          <Check label={t("cf.check.relay")} part={{ ok: true, value: send.relay_is_cloudflare }} />
        </ul>
        <label className="cf-confirm">
          <input type="checkbox" checked={setRelay} onChange={(e) => setSetRelay(e.target.checked)} /> {t("cf.useRelay")}
        </label>
        {send.other_relay && <p className="adm-hint">{t("cf.otherRelay", { host: send.other_relay })}</p>}
        <p className="adm-hint">{t("cf.send.beta")}</p>
        <div className="adm-form-actions">
          <button type="button" className="btn primary" onClick={() => void apply("send")} disabled={busy !== null}>
            {busy === "send" ? t("cf.configuring") : send.ready ? t("cf.reapply") : t("cf.send.setup")}
          </button>
        </div>
        {result?.kind === "send" && <StepsList result={result.r} />}
      </div>
    </div>
    </>
  );
}
