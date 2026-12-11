// Página pública /developers: referencia de la API generada desde /api/openapi.json, sin renderizadores de terceros.
import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link, useLocation } from "react-router-dom";
import {
  Bot,
  CalendarDays,
  ChevronRight,
  Inbox,
  Key,
  KeyRound,
  Mail,
  Rocket,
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

const TAG_ICONS: Record<string, LucideIcon> = {
  Autenticación: KeyRound,
  Cuenta: UserRound,
  "Claves de API": Key,
  Correo: Mail,
  Calendario: CalendarDays,
  Reuniones: Video,
  Administración: ShieldCheck,
  "Entrada de correo": Inbox,
  MCP: Bot,
};

export const SCOPE_INFO: Record<Scope, { label: string; help: string }> = {
  read: { label: "read", help: "Cualquier clave sirve: solo lee." },
  write: { label: "write", help: "Clave con alcance write o admin." },
  admin: { label: "admin", help: "Clave admin de un administrador." },
  "web-only": { label: "solo web", help: "Solo con sesión en la web; las claves reciben 403." },
  public: { label: "pública", help: "Sin autenticación." },
};

const IN_LABEL: Record<Parameter["in"], string> = { path: "ruta", query: "consulta", header: "cabecera", cookie: "cookie" };

export function ScopeChip({ scope }: { scope: Scope }) {
  return (
    <span className={`dev-scope ${scope}`} title={SCOPE_INFO[scope].help}>
      {SCOPE_INFO[scope].label}
    </span>
  );
}

function MethodBadge({ method }: { method: string }) {
  return <span className={`dev-method ${method}`}>{method === "delete" ? "DEL" : method.toUpperCase()}</span>;
}

/** Markdown mínimo de las descripciones: párrafos, `código`, **negrita** y *cursiva*. */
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
  usePageTitle("Desarrolladores", null);
  const { data: doc, error, loading, reload } = useApi(() => api.openapi<OpenApiDoc>());
  const ops = useMemo(() => (doc ? flatten(doc) : []), [doc]);
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  const [active, setActive] = useState("empezar");
  const scroller = useRef<HTMLDivElement>(null);
  const location = useLocation();

  const tags = useMemo(() => {
    if (!doc) return [];
    const declared = doc.tags?.map((t) => t.name) ?? [];
    const extra = [...new Set(ops.map((o) => o.tag))].filter((t) => !declared.includes(t));
    return [...declared, ...extra].map((name) => ({ name, description: doc.tags?.find((t) => t.name === name)?.description, id: `tag-${slug(name)}` }));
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

  // Enlaces con #: abre la operación y la lleva a la vista (también al cargar la página con el hash puesto).
  useEffect(() => {
    if (!doc) return;
    const id = decodeURIComponent(location.hash.slice(1));
    if (!id) return;
    if (id.startsWith("op-")) setOpen((s) => (s.has(id) ? s : new Set(s).add(id)));
    const t = window.setTimeout(() => document.getElementById(id)?.scrollIntoView({ block: "start" }), 30);
    return () => window.clearTimeout(t);
  }, [doc, location.hash]);

  // Sección activa en la navegación según el desplazamiento.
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
        <a href="#empezar" className={`nav-item${active === "empezar" ? " active" : ""}`} title="Empezar">
          <Rocket size={18} />
          <span className="label-text">Empezar</span>
        </a>
      </li>
      {tags.map((t) => {
        const Icon = TAG_ICONS[t.name] ?? ChevronRight;
        const n = countFor(t.name);
        return (
          <li key={t.id}>
            <a href={`#${t.id}`} className={`nav-item${active === t.id ? " active" : ""}${n === 0 ? " dev-nav-empty" : ""}`} title={t.name}>
              <Icon size={18} />
              <span className="label-text">{t.name}</span>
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
          {loading && !doc && <Loading text="Cargando la referencia de la API…" />}
          {error && !doc && <ErrorBox error={`No se pudo cargar /api/openapi.json: ${error}`} onRetry={() => void reload()} />}
          {doc && (
            <>
              <header className="dev-hero">
                <div className="dev-hero-text">
                  <h1>{doc.info.title}</h1>
                  <p className="muted">
                    La misma API que usa la web, para tus scripts, integraciones y asistentes de IA. Todo es JSON y las fechas son segundos Unix.
                  </p>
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
                    placeholder="Buscar operaciones: enviar, eventos, POST, admin…"
                    aria-label="Buscar operaciones"
                    autoComplete="off"
                    spellCheck={false}
                  />
                  {query && (
                    <button type="button" className="icon-btn small" aria-label="Borrar búsqueda" onClick={() => setQuery("")}>
                      <X size={16} />
                    </button>
                  )}
                </label>
                <span className={`muted small dev-count${q ? " searching" : ""}`} aria-live="polite">
                  {q ? `${visible.length} de ${ops.length} operaciones` : `${ops.length} operaciones`}
                </span>
              </div>

              {!q && <GettingStarted />}

              {q && visible.length === 0 && (
                <div className="adm-empty">
                  <strong>Ninguna operación coincide con «{query}»</strong>
                  <div className="muted">Prueba con otra palabra, una ruta (/mail/send) o un método (DELETE).</div>
                </div>
              )}

              {tags.map((t) => {
                const list = visible.filter((o) => o.tag === t.name);
                if (!list.length) return null;
                const Icon = TAG_ICONS[t.name] ?? ChevronRight;
                return (
                  <section key={t.id} id={t.id} data-dev-section className="dev-section" aria-labelledby={`${t.id}-h`}>
                    <div className="dev-section-head">
                      <span className="dev-section-icon" aria-hidden="true">
                        <Icon size={18} />
                      </span>
                      <div>
                        <h2 id={`${t.id}-h`}>{t.name}</h2>
                        {t.description && <p className="muted">{t.description}</p>}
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
  const { user } = useAuth();
  const keysLink = user ? "/settings#claves" : `/login?next=${encodeURIComponent("/settings#claves")}`;
  return (
    <section id="empezar" data-dev-section className="dev-section" aria-labelledby="empezar-h">
      <div className="dev-section-head">
        <span className="dev-section-icon" aria-hidden="true">
          <Rocket size={18} />
        </span>
        <div>
          <h2 id="empezar-h">Empezar</h2>
          <p className="muted">Tres pasos y estás haciendo peticiones.</p>
        </div>
      </div>

      <ol className="dev-steps">
        <li className="dev-step">
          <span className="dev-step-num">1</span>
          <div className="dev-step-body">
            <h3>Crea una clave de API</h3>
            <p className="muted">
              En <strong>Mi cuenta → Claves de API</strong>. Elige el alcance justo (lectura, escritura o administración) y una caducidad. La clave
              empieza por <code>obk_</code> y solo se muestra una vez.
            </p>
            <Link className="btn primary small" to={keysLink}>
              <Key size={16} /> {user ? "Ir a mis claves" : "Inicia sesión para crear una"}
            </Link>
          </div>
        </li>
        <li className="dev-step">
          <span className="dev-step-num">2</span>
          <div className="dev-step-body">
            <h3>Guarda la URL y la clave</h3>
            <p className="muted">
              La URL base es este mismo servidor: <code>{origin()}</code>. Los ejemplos de esta página usan estas dos variables.
            </p>
            <CodeBlock code={`${exportUrl()}\n${exportToken()}`} copyLabel="Copiar variables" />
          </div>
        </li>
        <li className="dev-step">
          <span className="dev-step-num">3</span>
          <div className="dev-step-body">
            <h3>Envía la clave en cada petición</h3>
            <p className="muted">
              Con la cabecera <code>Authorization: Bearer $RUSTMAIL_TOKEN</code>. Prueba que funciona:
            </p>
            <CodeBlock code={curlMe()} copyLabel="Copiar comando" />
          </div>
        </li>
      </ol>

      <div className="dev-facts">
        <div className="dev-fact">
          <h3>Errores</h3>
          <p className="muted">
            Siempre <code>{'{"error": "mensaje legible"}'}</code> con un código 4xx o 5xx.
          </p>
          <ul className="dev-codes">
            <li><span className="dev-status c4">400</span> Datos no válidos</li>
            <li><span className="dev-status c4">401</span> Sin clave, o clave caducada o revocada</li>
            <li><span className="dev-status c4">403</span> Alcance insuficiente o solo web</li>
            <li><span className="dev-status c4">404</span> No existe o no es tuyo</li>
            <li><span className="dev-status c4">409</span> Ya existe</li>
            <li><span className="dev-status c4">429</span> Límite de peticiones</li>
          </ul>
        </div>
        <div className="dev-fact">
          <h3>Alcances</h3>
          <p className="muted">Cada operación indica qué necesita:</p>
          <ul className="dev-scopes">
            {(Object.keys(SCOPE_INFO) as Scope[]).map((s) => (
              <li key={s}>
                <ScopeChip scope={s} /> <span>{SCOPE_INFO[s].help}</span>
              </li>
            ))}
          </ul>
        </div>
        <div className="dev-fact">
          <h3>Límite</h3>
          <p className="muted">
            <strong className="dev-big">120</strong> peticiones por minuto por clave. Si lo superas recibes <code>429</code>: espera y reintenta.
          </p>
          <p className="muted">
            Las claves actúan como su dueño: un administrador que pierde el rol deja de poder administrar también con sus claves.
          </p>
        </div>
      </div>

      <div className="dev-quick">
        <QuickCard icon={<Terminal size={20} />} title="CLI rustmail-cli" text="Tu correo, calendario y administración desde la terminal. Pide la clave sin mostrarla y la guarda con permisos 0600.">
          <CodeBlock code={cliLogin()} copyLabel="Copiar comando" compact />
          <CodeBlock code={"rustmail-cli mail list --limit 5\nrustmail cal list --from 2026-12-01 --to 2026-12-31\nrustmail meet create --name \"Demo\""} copyLabel="Copiar ejemplos" compact />
          <p className="muted small">
            Añade <code>--json</code> a cualquier comando para obtener la respuesta cruda (para <code>jq</code>). En CI usa <code>RUSTMAIL_URL</code> y{" "}
            <code>RUSTMAIL_TOKEN</code>.
          </p>
        </QuickCard>
        <QuickCard icon={<Bot size={20} />} title="Servidor MCP" text="Conecta un asistente de IA a tu correo y calendario. Las herramientas disponibles dependen del alcance de la clave.">
          <CodeBlock code={`${exportToken()}\n${mcpAdd()}`} copyLabel="Copiar comando" compact />
          <p className="muted small">
            Punto de acceso: <code>{origin()}/mcp</code> (JSON-RPC por <code>POST</code>, sin estado). Con una clave de lectura el asistente solo puede
            consultar. Más detalles en la sección <a href="#tag-mcp">MCP</a>.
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
  const params = o.op.parameters ?? [];
  const body = jsonBody(o.op);
  const otherBody = !body && o.op.requestBody?.content ? Object.keys(o.op.requestBody.content)[0] : null;
  const isSocket = !!o.op.responses?.["101"];
  return (
    <div className="dev-op-body">
      <Md text={o.op.description} />
      <div className="dev-op-links">
        <a href={`#op-${o.id}`} className="adm-link-btn">
          Enlace a esta operación
        </a>
      </div>

      {params.length > 0 && (
        <div className="dev-block">
          <h4>Parámetros</h4>
          <ul className="dev-fields">
            {params.map((p) => (
              <li key={`${p.in}-${p.name}`} className="dev-field">
                <div className="dev-field-head">
                  <code className="dev-field-name">{p.name}</code>
                  <span className="dev-in">{IN_LABEL[p.in]}</span>
                  <span className="dev-type">{typeLabel(doc, p.schema)}</span>
                  {p.required && <span className="dev-req">obligatorio</span>}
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
            Cuerpo <span className="dev-type">application/json</span>
            {body.schema?.$ref && <span className="dev-type"> · {refName(body.schema.$ref)}</span>}
          </h4>
          <Fields doc={doc} schema={body.schema} depth={0} />
        </div>
      )}
      {otherBody && (
        <div className="dev-block">
          <h4>Cuerpo</h4>
          <p className="dev-md">
            <code>{otherBody}</code> (binario: el mensaje tal cual).
          </p>
        </div>
      )}

      <div className="dev-block">
        <h4>Respuestas</h4>
        <Responses doc={doc} o={o} />
      </div>

      <div className="dev-block">
        <h4>Ejemplo</h4>
        {isSocket ? (
          <p className="dev-md muted">Es un WebSocket que usa la web; no se puede llamar con una clave de API.</p>
        ) : scope === "web-only" ? (
          <p className="dev-md muted">Solo desde la web con la sesión iniciada: las claves de API reciben 403.</p>
        ) : (
          <CodeBlock code={curlFor(doc, o)} copyLabel="Copiar curl" />
        )}
      </div>
    </div>
  );
}

/** Lista de campos de un objeto, con tipos, obligatorios, descripciones y objetos anidados desplegables. */
function Fields({ doc, schema, depth, seen = [] }: { doc: OpenApiDoc; schema?: Schema; depth: number; seen?: string[] }) {
  const obj = objectOf(doc, schema, seen);
  if (!obj?.schema.properties) {
    return schema ? <p className="dev-md muted">{typeLabel(doc, schema)}</p> : null;
  }
  const required = new Set(obj.schema.required ?? []);
  const entries = Object.entries(obj.schema.properties);
  if (!entries.length) return <p className="dev-md muted">Sin campos.</p>;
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
              {required.has(name) && <span className="dev-req">obligatorio</span>}
            </div>
            {desc && <Md text={desc} />}
            <FieldMeta doc={doc} s={s} />
            {nested && (
              <details className="dev-nested">
                <summary>
                  <ChevronRight size={14} className="dev-chev" aria-hidden="true" /> Campos de {nested.name ?? name}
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

const COMMON_LABEL: Record<string, string> = {
  400: "datos no válidos",
  401: "sin autenticar",
  403: "sin permiso",
  404: "no existe",
  409: "ya existe",
  429: "límite de peticiones",
};

function Responses({ doc, o }: { doc: OpenApiDoc; o: Op }) {
  const all = Object.entries(o.op.responses ?? {});
  // Los errores genéricos (referencias a components.responses) van juntos en una línea para no repetirlos en cada operación.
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
                  <ChevronRight size={14} className="dev-chev" aria-hidden="true" /> {hasFields ? "Campos y ejemplo" : "Ejemplo"}
                  {schema?.$ref && <span className="dev-type"> · {refName(schema.$ref)}</span>}
                </summary>
                {hasFields && <Fields doc={doc} schema={schema} depth={1} />}
                {example !== undefined && <CodeBlock code={JSON.stringify(example, null, 2)} label="Ejemplo" copyLabel="Copiar ejemplo" compact />}
              </details>
            )}
            {!media && r.content && <span className="dev-type">{Object.keys(r.content).join(", ")}</span>}
          </li>
        );
      })}
      {common.length > 0 && (
        <li className="dev-response dev-common">
          <span className="muted small">Errores comunes:</span>
          {common.map(([code, raw]) => {
            const r = deref(doc, raw) ?? raw;
            return (
              <span key={code} className="dev-common-item" title={r.description}>
                <span className="dev-status c4">{code}</span>
                <span className="small muted">{COMMON_LABEL[code] ?? r.description}</span>
              </span>
            );
          })}
        </li>
      )}
    </ul>
  );
}
