// Public /developers page: API reference generated from /api/openapi.json, with no third-party renderers.
import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link, useLocation } from "react-router-dom";
import {
  Bot,
  CalendarDays,
  CheckSquare,
  ChevronRight,
  Cloud,
  Database,
  EyeOff,
  FileText,
  FolderOpen,
  Gauge,
  Inbox,
  Key,
  KeyRound,
  Lock,
  Mail,
  PenLine,
  Presentation,
  Rocket,
  Send,
  Settings,
  Shield,
  Sparkles,
  Table,
  Tags,
  Search,
  ShieldCheck,
  Terminal,
  UserRound,
  Video,
  X,
  type LucideIcon,
} from "lucide-react";
import { api } from "../api";
import { useAuth } from "../lib/auth";
import { AppShell } from "../shell/AppShell";
import { ErrorBox, Loading, useApi, usePageTitle } from "../admin/common";
import { CodeBlock } from "./CodeBlock";
import {
  constraints,
  curlFor,
  deref,
  enumOf,
  exampleOf,
  flatten,
  haystack,
  jsonBody,
  normalize,
  objectOf,
  refName,
  slug,
  typeLabel,
  type Op,
  type OpenApiDoc,
  type Parameter,
  type Schema,
  type Scope,
} from "./openapi";
import { cliLogin, curlMe, exportToken, exportUrl, mcpAdd, origin } from "./snippets";
import { useT } from "./i18n";

// By tag name of the OpenAPI document (comes from the server: in Spanish today, in English later).
const TAG_ICONS: Record<string, LucideIcon> = {
  Authentication: KeyRound,
  Account: UserRound,
  "API keys": Key,
  Mail: Mail,
  "Labels and state": Tags,
  Compose: PenLine,
  "Mail settings": Settings,
  Calendar: CalendarDays,
  Meet: Video,
  "Account security": Shield,
  "Sending limits": Gauge,
  Privacy: EyeOff,
  "Protected mail and aliases": Lock,
  Tasks: CheckSquare,
  Drive: FolderOpen,
  Documents: FileText,
  Spreadsheets: Table,
  Presentations: Presentation,
  "Vault and PGP": Lock,
  AI: Sparkles,
  Admin: ShieldCheck,
  "Direct sending": Send,
  Cloudflare: Cloud,
  "TLS encryption": Shield,
  "Encryption at rest": Database,
  "Inbound mail": Inbox,
  MCP: Bot,
};

/** Label (`null` = the identifier itself) and explanation of each scope, as catalogue keys. */
export const SCOPE_INFO = {
  read: { label: null, help: "opScope.read.help" },
  write: { label: null, help: "opScope.write.help" },
  admin: { label: null, help: "opScope.admin.help" },
  "web-only": { label: "opScope.webOnly", help: "opScope.webOnly.help" },
  public: { label: "opScope.public", help: "opScope.public.help" },
} as const satisfies Record<Scope, { label: string | null; help: string }>;

const IN_LABEL = { path: "in.path", query: "in.query", header: "in.header", cookie: "in.cookie" } as const satisfies Record<Parameter["in"], string>;

export function ScopeChip({ scope }: { scope: Scope }) {
  const t = useT();
  const info = SCOPE_INFO[scope];
  return (
    <span className={`dev-scope ${scope}`} title={t(info.help)}>
      {info.label ? t(info.label) : scope}
    </span>
  );
}

function MethodBadge({ method }: { method: string }) {
  return <span className={`dev-method ${method}`}>{method === "delete" ? "DEL" : method.toUpperCase()}</span>;
}

/** Minimal Markdown for descriptions: paragraphs, `code`, **bold** and *italic*. */
function Md({ text }: { text?: string }) {
  if (!text) return null;
  return (
    <>
      {text.split(/\n{2,}/).map((para, i) => (
        <p key={i} className="dev-md">
          {para.split(/(`[^`]+`|\*\*[^*]+\*\*|\*[^*\s][^*]*\*)/g).map((t, j) => {
            if (t.startsWith("`") && t.endsWith("`") && t.length > 1) return <code key={j}>{t.slice(1, -1)}</code>;
            if (t.startsWith("**") && t.endsWith("**")) return <strong key={j}>{t.slice(2, -2)}</strong>;
            if (t.startsWith("*") && t.endsWith("*") && t.length > 2) return <em key={j}>{t.slice(1, -1)}</em>;
            return <Fragment key={j}>{t}</Fragment>;
          })}
        </p>
      ))}
    </>
  );
}

export function DevelopersPage() {
  const t = useT();
  usePageTitle(t("app.developers"), null);
  const { data: doc, error, loading, reload } = useApi(() => api.openapi<OpenApiDoc>());
  const ops = useMemo(() => (doc ? flatten(doc) : []), [doc]);
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  const [active, setActive] = useState("empezar");
  const scroller = useRef<HTMLDivElement>(null);
  const location = useLocation();

  const tags = useMemo(() => {
    if (!doc) return [];
    const declared = doc.tags?.map((tg) => tg.name) ?? [];
    const extra = [...new Set(ops.map((o) => o.tag))].filter((tg) => !declared.includes(tg));
    return [...declared, ...extra].map((name) => ({ name, description: doc.tags?.find((tg) => tg.name === name)?.description, id: `tag-${slug(name)}` }));
  }, [doc, ops]);

  const q = normalize(query);
  const visible = useMemo(() => {
    if (!q) return ops;
    const words = q.split(/\s+/);
    return ops.filter((o) => {
      const h = haystack(o);
      return words.every((w) => h.includes(w));
    });
  }, [ops, q]);

  // Links with #: open the operation and scroll it into view (also when the page loads with the hash set).
  useEffect(() => {
    if (!doc) return;
    const id = decodeURIComponent(location.hash.slice(1));
    if (!id) return;
    if (id.startsWith("op-")) setOpen((s) => (s.has(id) ? s : new Set(s).add(id)));
    const timer = window.setTimeout(() => document.getElementById(id)?.scrollIntoView({ block: "start" }), 30);
    return () => window.clearTimeout(timer);
  }, [doc, location.hash]);

  // Active section in the navigation based on scroll position.
  useEffect(() => {
    const el = scroller.current;
    if (!el || !doc) return;
    const onScroll = () => {
      const top = el.getBoundingClientRect().top + 96;
      let current = "empezar";
      for (const s of el.querySelectorAll<HTMLElement>("[data-dev-section]")) {
        if (s.getBoundingClientRect().top <= top) current = s.id;
      }
      setActive(current);
    };
    onScroll();
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, [doc, q]);

  const toggle = (id: string, isOpen: boolean) =>
    setOpen((s) => {
      if (s.has(id) === isOpen) return s;
      const n = new Set(s);
      if (isOpen) n.add(id);
      else n.delete(id);
      return n;
    });

  const countFor = (tag: string) => visible.filter((o) => o.tag === tag).length;

  const sidebar = (
    <ul className="nav-list dev-nav">
      <li>
        <a href="#empezar" className={`nav-item${active === "empezar" ? " active" : ""}`} title={t("start.title")}>
          <Rocket size={18} />
          <span className="label-text">{t("start.title")}</span>
        </a>
      </li>
      {tags.map((tg) => {
        const Icon = TAG_ICONS[tg.name] ?? ChevronRight;
        const n = countFor(tg.name);
        return (
          <li key={tg.id}>
            <a href={`#${tg.id}`} className={`nav-item${active === tg.id ? " active" : ""}${n === 0 ? " dev-nav-empty" : ""}`} title={tg.name}>
              <Icon size={18} />
              <span className="label-text">{tg.name}</span>
              <span className="nav-count dev-nav-count">{n}</span>
            </a>
          </li>
        );
      })}
    </ul>
  );

  return (
    <AppShell app="developers" sidebar={sidebar}>
      <div className="dev-page" ref={scroller}>
        <div className="dev-inner">
          {loading && !doc && <Loading text={t("page.loading")} />}
          {error && !doc && <ErrorBox error={t("page.loadFailed", { error })} onRetry={() => void reload()} />}
          {doc && (
            <>
              <header className="dev-hero">
                <div className="dev-hero-text">
                  <h1>{doc.info.title}</h1>
                  <p className="muted">{t("page.lead")}</p>
                </div>
                <div className="dev-hero-meta">
                  <span className="dev-pill">v{doc.info.version}</span>
                  <span className="dev-pill">OpenAPI {doc.openapi}</span>
                  <a className="btn outline small" href="/api/openapi.json" target="_blank" rel="noreferrer">
                    openapi.json
                  </a>
                </div>
              </header>

              <div className="dev-toolbar" role="search">
                <label className="dev-search">
                  <Search size={18} aria-hidden="true" />
                  <input
                    type="search"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                    onKeyDown={(e) => e.key === "Escape" && setQuery("")}
                    placeholder={t("page.searchPlaceholder")}
                    aria-label={t("page.searchLabel")}
                    autoComplete="off"
                    spellCheck={false}
                  />
                  {query && (
                    <button type="button" className="icon-btn small" aria-label={t("page.clearSearch")} onClick={() => setQuery("")}>
                      <X size={16} />
                    </button>
                  )}
                </label>
                <span className={`muted small dev-count${q ? " searching" : ""}`} aria-live="polite">
                  {q ? t("page.countFiltered", { shown: visible.length, count: ops.length }) : t("page.count", { count: ops.length })}
                </span>
              </div>

              {!q && <GettingStarted />}

              {q && visible.length === 0 && (
                <div className="adm-empty">
                  <strong>{t("page.noMatch", { query })}</strong>
                  <div className="muted">{t("page.noMatchHint")}</div>
                </div>
              )}

              {tags.map((tg) => {
                const list = visible.filter((o) => o.tag === tg.name);
                if (!list.length) return null;
                const Icon = TAG_ICONS[tg.name] ?? ChevronRight;
                return (
                  <section key={tg.id} id={tg.id} data-dev-section className="dev-section" aria-labelledby={`${tg.id}-h`}>
                    <div className="dev-section-head">
                      <span className="dev-section-icon" aria-hidden="true">
                        <Icon size={18} />
                      </span>
                      <div>
                        <h2 id={`${tg.id}-h`}>{tg.name}</h2>
                        {tg.description && <p className="muted">{tg.description}</p>}
                      </div>
                    </div>
                    {list.map((o) => (
                      <OperationCard key={o.id} doc={doc} o={o} open={open.has(`op-${o.id}`)} onToggle={(v) => toggle(`op-${o.id}`, v)} />
                    ))}
                  </section>
                );
              })}
            </>
          )}
        </div>
      </div>
    </AppShell>
  );
}

function GettingStarted() {
  const t = useT();
  const { user } = useAuth();
  const keysLink = user ? "/settings#claves" : `/login?next=${encodeURIComponent("/settings#claves")}`;
  return (
    <section id="empezar" data-dev-section className="dev-section" aria-labelledby="empezar-h">
      <div className="dev-section-head">
        <span className="dev-section-icon" aria-hidden="true">
          <Rocket size={18} />
        </span>
        <div>
          <h2 id="empezar-h">{t("start.title")}</h2>
          <p className="muted">{t("start.lead")}</p>
        </div>
      </div>

      <ol className="dev-steps">
        <li className="dev-step">
          <span className="dev-step-num">1</span>
          <div className="dev-step-body">
            <h3>{t("start.step1")}</h3>
            <p className="muted">{t.rich("start.step1Body", { b: (c) => <strong>{c}</strong>, code: (c) => <code>{c}</code> })}</p>
            <Link className="btn primary small" to={keysLink}>
              <Key size={16} /> {user ? t("start.goToKeys") : t("start.signInToCreate")}
            </Link>
          </div>
        </li>
        <li className="dev-step">
          <span className="dev-step-num">2</span>
          <div className="dev-step-body">
            <h3>{t("start.step2")}</h3>
            <p className="muted">{t.rich("start.step2Body", { origin: origin(), code: (c) => <code>{c}</code> })}</p>
            <CodeBlock code={`${exportUrl()}\n${exportToken()}`} copyLabel={t("start.copyVars")} />
          </div>
        </li>
        <li className="dev-step">
          <span className="dev-step-num">3</span>
          <div className="dev-step-body">
            <h3>{t("start.step3")}</h3>
            <p className="muted">{t.rich("start.step3Body", { code: (c) => <code>{c}</code> })}</p>
            <CodeBlock code={curlMe()} copyLabel={t("start.copyCommand")} />
          </div>
        </li>
      </ol>

      <div className="dev-facts">
        <div className="dev-fact">
          <h3>{t("start.errors")}</h3>
          <p className="muted">{t.rich("start.errorsBody", { code: (c) => <code>{c}</code> })}</p>
          <ul className="dev-codes">
            <li><span className="dev-status c4">400</span> {t("start.e400")}</li>
            <li><span className="dev-status c4">401</span> {t("start.e401")}</li>
            <li><span className="dev-status c4">403</span> {t("start.e403")}</li>
            <li><span className="dev-status c4">404</span> {t("start.e404")}</li>
            <li><span className="dev-status c4">409</span> {t("start.e409")}</li>
            <li><span className="dev-status c4">429</span> {t("start.e429")}</li>
          </ul>
        </div>
        <div className="dev-fact">
          <h3>{t("start.scopes")}</h3>
          <p className="muted">{t("start.scopesBody")}</p>
          <ul className="dev-scopes">
            {(Object.keys(SCOPE_INFO) as Scope[]).map((s) => (
              <li key={s}>
                <ScopeChip scope={s} /> <span>{t(SCOPE_INFO[s].help)}</span>
              </li>
            ))}
          </ul>
        </div>
        <div className="dev-fact">
          <h3>{t("start.limit")}</h3>
          <p className="muted">{t.rich("start.limitBody", { b: (c) => <strong className="dev-big">{c}</strong>, code: (c) => <code>{c}</code> })}</p>
          <p className="muted">{t("start.limitOwner")}</p>
        </div>
      </div>

      <div className="dev-quick">
        <QuickCard icon={<Terminal size={20} />} title="CLI rustmail-cli" text={t("start.cliText")}>
          <CodeBlock code={cliLogin()} copyLabel={t("start.copyCommand")} compact />
          <CodeBlock code={"rustmail-cli mail list --limit 5\nrustmail cal list --from 2026-12-01 --to 2026-12-31\nrustmail meet create --name \"Demo\""} copyLabel={t("start.copyExamples")} compact />
          <p className="muted small">
            {t.rich("start.cliHint", {
              code: (c) => <code>{c}</code>,
              jq: () => <code>jq</code>,
              url: () => <code>RUSTMAIL_URL</code>,
              token: () => <code>RUSTMAIL_TOKEN</code>,
            })}
          </p>
        </QuickCard>
        <QuickCard icon={<Bot size={20} />} title={t("start.mcpTitle")} text={t("start.mcpText")}>
          <CodeBlock code={`${exportToken()}\n${mcpAdd()}`} copyLabel={t("start.copyCommand")} compact />
          <p className="muted small">
            {t.rich("start.mcpHint", {
              endpoint: `${origin()}/mcp`,
              code: (c) => <code>{c}</code>,
              post: () => <code>POST</code>,
              a: (c) => <a href="#tag-mcp">{c}</a>,
            })}
          </p>
        </QuickCard>
      </div>
    </section>
  );
}

function QuickCard({ icon, title, text, children }: { icon: ReactNode; title: string; text: string; children: ReactNode }) {
  return (
    <div className="dev-quick-card">
      <div className="dev-quick-head">
        <span className="dev-section-icon" aria-hidden="true">
          {icon}
        </span>
        <h3>{title}</h3>
      </div>
      <p className="muted">{text}</p>
      {children}
    </div>
  );
}

function OperationCard({ doc, o, open, onToggle }: { doc: OpenApiDoc; o: Op; open: boolean; onToggle: (open: boolean) => void }) {
  const scope = o.op["x-rustmail-scope"] ?? "read";
  const id = `op-${o.id}`;
  return (
    <details id={id} className={`dev-op m-${o.method}`} open={open} onToggle={(e) => onToggle((e.currentTarget as HTMLDetailsElement).open)}>
      <summary>
        <MethodBadge method={o.method} />
        <span className="dev-op-title">
          <code className="dev-path">{o.path}</code>
          <span className="dev-op-summary">{o.op.summary}</span>
        </span>
        <ScopeChip scope={scope} />
        <ChevronRight size={18} className="dev-chev" aria-hidden="true" />
      </summary>
      {open && <OperationBody doc={doc} o={o} scope={scope} />}
    </details>
  );
}

function OperationBody({ doc, o, scope }: { doc: OpenApiDoc; o: Op; scope: Scope }) {
  const t = useT();
  const params = o.op.parameters ?? [];
  const body = jsonBody(o.op);
  const otherBody = !body && o.op.requestBody?.content ? Object.keys(o.op.requestBody.content)[0] : null;
  const isSocket = !!o.op.responses?.["101"];
  return (
    <div className="dev-op-body">
      <Md text={o.op.description} />
      <div className="dev-op-links">
        <a href={`#op-${o.id}`} className="adm-link-btn">
          {t("op.link")}
        </a>
      </div>

      {params.length > 0 && (
        <div className="dev-block">
          <h4>{t("op.parameters")}</h4>
          <ul className="dev-fields">
            {params.map((p) => (
              <li key={`${p.in}-${p.name}`} className="dev-field">
                <div className="dev-field-head">
                  <code className="dev-field-name">{p.name}</code>
                  <span className="dev-in">{t(IN_LABEL[p.in])}</span>
                  <span className="dev-type">{typeLabel(doc, p.schema)}</span>
                  {p.required && <span className="dev-req">{t("op.required")}</span>}
                </div>
                {p.description && <Md text={p.description} />}
                <FieldMeta doc={doc} s={p.schema} />
              </li>
            ))}
          </ul>
        </div>
      )}

      {body && (
        <div className="dev-block">
          <h4>
            {t("op.body")} <span className="dev-type">application/json</span>
            {body.schema?.$ref && <span className="dev-type"> · {refName(body.schema.$ref)}</span>}
          </h4>
          <Fields doc={doc} schema={body.schema} depth={0} />
        </div>
      )}
      {otherBody && (
        <div className="dev-block">
          <h4>{t("op.body")}</h4>
          <p className="dev-md">{t.rich("op.binaryBody", { type: otherBody, code: (c) => <code>{c}</code> })}</p>
        </div>
      )}

      <div className="dev-block">
        <h4>{t("op.responses")}</h4>
        <Responses doc={doc} o={o} />
      </div>

      <div className="dev-block">
        <h4>{t("op.example")}</h4>
        {isSocket ? (
          <p className="dev-md muted">{t("op.socket")}</p>
        ) : scope === "web-only" ? (
          <p className="dev-md muted">{t("op.webOnly")}</p>
        ) : (
          <CodeBlock code={curlFor(doc, o)} copyLabel={t("op.copyCurl")} />
        )}
      </div>
    </div>
  );
}

/** List of an object's fields, with types, required flags, descriptions and expandable nested objects. */
function Fields({ doc, schema, depth, seen = [] }: { doc: OpenApiDoc; schema?: Schema; depth: number; seen?: string[] }) {
  const t = useT();
  const obj = objectOf(doc, schema, seen);
  if (!obj?.schema.properties) {
    return schema ? <p className="dev-md muted">{typeLabel(doc, schema)}</p> : null;
  }
  const required = new Set(obj.schema.required ?? []);
  const entries = Object.entries(obj.schema.properties);
  if (!entries.length) return <p className="dev-md muted">{t("op.noFields")}</p>;
  return (
    <ul className="dev-fields">
      {entries.map(([name, s]) => {
        const nested = depth < 4 ? objectOf(doc, s, obj.seen) : null;
        const desc = s.description ?? (s.$ref ? deref(doc, s)?.description : undefined);
        return (
          <li key={name} className="dev-field">
            <div className="dev-field-head">
              <code className="dev-field-name">{name}</code>
              <span className="dev-type">{typeLabel(doc, s)}</span>
              {required.has(name) && <span className="dev-req">{t("op.required")}</span>}
            </div>
            {desc && <Md text={desc} />}
            <FieldMeta doc={doc} s={s} />
            {nested && (
              <details className="dev-nested">
                <summary>
                  <ChevronRight size={14} className="dev-chev" aria-hidden="true" /> {t("op.fieldsOf", { name: nested.name ?? name })}
                </summary>
                <Fields doc={doc} schema={s} depth={depth + 1} seen={obj.seen} />
              </details>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function FieldMeta({ doc, s }: { doc: OpenApiDoc; s?: Schema }) {
  if (!s) return null;
  const target = s.$ref ? deref(doc, s) ?? s : s;
  const values = enumOf(doc, s) ?? (target.items ? enumOf(doc, target.items) : undefined);
  const extra = constraints(target);
  if (!values?.length && !extra.length) return null;
  return (
    <div className="dev-meta">
      {values?.map((v) => (
        <code key={String(v)} className="dev-enum">
          {String(v)}
        </code>
      ))}
      {extra.map((c) => (
        <span key={c} className="dev-constraint">
          {c}
        </span>
      ))}
    </div>
  );
}

const COMMON_LABEL: Record<string, "op.c400" | "op.c401" | "op.c403" | "op.c404" | "op.c409" | "op.c429"> = {
  400: "op.c400",
  401: "op.c401",
  403: "op.c403",
  404: "op.c404",
  409: "op.c409",
  429: "op.c429",
};

function Responses({ doc, o }: { doc: OpenApiDoc; o: Op }) {
  const t = useT();
  const all = Object.entries(o.op.responses ?? {});
  // Generic errors (references to components.responses) go together on one line so they aren't repeated in each operation.
  const specific = all.filter(([code, r]) => !(r.$ref && /^[45]/.test(code)));
  const common = all.filter(([code, r]) => r.$ref && /^[45]/.test(code));
  return (
    <ul className="dev-responses">
      {specific.map(([code, raw]) => {
        const r = deref(doc, raw) ?? raw;
        const media = r.content?.["application/json"];
        const schema = media?.schema;
        const isError = schema?.$ref === "#/components/schemas/Error";
        const example = media ? media.example ?? exampleOf(doc, schema) : undefined;
        const cls = code.startsWith("2") || code === "101" ? "c2" : code.startsWith("4") ? "c4" : "c5";
        const hasFields = !isError && !!objectOf(doc, schema);
        return (
          <li key={code} className="dev-response">
            <div className="dev-response-head">
              <span className={`dev-status ${cls}`}>{code}</span>
              <span className="dev-response-desc">{r.description}</span>
            </div>
            {isError && example != null && (
              <code className="dev-err-example">{JSON.stringify(example)}</code>
            )}
            {!isError && media && (
              <details className="dev-nested">
                <summary>
                  <ChevronRight size={14} className="dev-chev" aria-hidden="true" /> {hasFields ? t("op.fieldsAndExample") : t("op.example")}
                  {schema?.$ref && <span className="dev-type"> · {refName(schema.$ref)}</span>}
                </summary>
                {hasFields && <Fields doc={doc} schema={schema} depth={1} />}
                {example !== undefined && <CodeBlock code={JSON.stringify(example, null, 2)} label={t("op.example")} copyLabel={t("op.copyExample")} compact />}
              </details>
            )}
            {!media && r.content && <span className="dev-type">{Object.keys(r.content).join(", ")}</span>}
          </li>
        );
      })}
      {common.length > 0 && (
        <li className="dev-response dev-common">
          <span className="muted small">{t("op.commonErrors")}</span>
          {common.map(([code, raw]) => {
            const r = deref(doc, raw) ?? raw;
            return (
              <span key={code} className="dev-common-item" title={r.description}>
                <span className="dev-status c4">{code}</span>
                <span className="small muted">{COMMON_LABEL[code] ? t(COMMON_LABEL[code]) : r.description}</span>
              </span>
            );
          })}
        </li>
      )}
    </ul>
  );
}
