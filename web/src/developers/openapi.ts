// Minimal OpenAPI 3.1 types and helpers to render the /developers reference.
import { t } from "./i18n";

export type Schema = {
  $ref?: string;
  type?: string | string[];
  format?: string;
  description?: string;
  properties?: Record<string, Schema>;
  required?: string[];
  items?: Schema;
  enum?: unknown[];
  const?: unknown;
  oneOf?: Schema[];
  anyOf?: Schema[];
  allOf?: Schema[];
  additionalProperties?: boolean | Schema;
  example?: unknown;
  default?: unknown;
  minimum?: number;
  maximum?: number;
  minLength?: number;
  maxLength?: number;
  minItems?: number;
  maxItems?: number;
  pattern?: string;
};

export type MediaType = { schema?: Schema; example?: unknown };
export type Parameter = { name: string; in: "path" | "query" | "header" | "cookie"; required?: boolean; description?: string; schema?: Schema; example?: unknown };
export type Response = { $ref?: string; description?: string; content?: Record<string, MediaType> };
export type Operation = {
  tags?: string[];
  summary?: string;
  description?: string;
  operationId?: string;
  "x-rustmail-scope"?: Scope;
  security?: Record<string, string[]>[];
  parameters?: Parameter[];
  requestBody?: { required?: boolean; content?: Record<string, MediaType> };
  responses?: Record<string, Response>;
};
export type OpenApiDoc = {
  openapi: string;
  info: { title: string; version: string; description?: string; summary?: string };
  tags?: { name: string; description?: string }[];
  paths: Record<string, Record<string, Operation>>;
  components?: { schemas?: Record<string, Schema>; responses?: Record<string, Response> };
};

export type Scope = "read" | "write" | "admin" | "web-only" | "public";
export const METHODS = ["get", "post", "put", "patch", "delete"] as const;

/** Flattened operation, with what's needed to list, search and link. */
export type Op = { id: string; method: string; path: string; tag: string; op: Operation };

export function flatten(doc: OpenApiDoc): Op[] {
  const out: Op[] = [];
  for (const [path, item] of Object.entries(doc.paths)) {
    for (const method of METHODS) {
      const op = item[method];
      if (!op) continue;
      out.push({ id: op.operationId ?? `${method}-${path}`, method, path, tag: op.tags?.[0] ?? t("schema.other"), op });
    }
  }
  return out;
}

export function slug(s: string): string {
  return s
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
}

export function refName(ref: string): string {
  return ref.split("/").pop() ?? ref;
}

/** Follows a local `$ref` (`#/components/...`). Returns the object as is if it isn't a reference. */
export function deref<T extends { $ref?: string }>(doc: OpenApiDoc, x: T | undefined, depth = 0): T | undefined {
  if (!x?.$ref || depth > 10) return x;
  let cur: unknown = doc;
  for (const k of x.$ref.replace(/^#\//, "").split("/")) cur = (cur as Record<string, unknown> | undefined)?.[k];
  return deref(doc, cur as T | undefined, depth + 1);
}

/** Readable type: `string`, `string | null`, `Thread[]`, `"read" | "write"`… */
export function typeLabel(doc: OpenApiDoc, s: Schema | undefined): string {
  if (!s) return t("schema.any");
  if (s.$ref) {
    const target = deref(doc, s);
    // Simple type aliases (UnixTime, Folder…) are shown by their name and base type.
    if (target && !target.properties && target.type && !Array.isArray(target.type) && target.type !== "object") {
      return `${refName(s.$ref)} (${target.type})`;
    }
    return refName(s.$ref);
  }
  const alts = s.oneOf ?? s.anyOf;
  if (alts) return alts.map((a) => typeLabel(doc, a)).join(" | ");
  if (s.const !== undefined) return JSON.stringify(s.const);
  const types = Array.isArray(s.type) ? s.type : s.type ? [s.type] : [];
  const parts = types.map((ty) => {
    if (ty === "array") return `${wrap(typeLabel(doc, s.items))}[]`;
    if (ty === "integer" || ty === "number") return s.format === "int64" ? "integer" : ty;
    if (ty === "string" && s.format === "binary") return t("schema.binary");
    return ty;
  });
  return parts.length ? parts.join(" | ") : s.properties ? "object" : t("schema.any");
}

const wrap = (t: string) => (t.includes(" | ") ? `(${t})` : t);

/** Object schema with properties (following `$ref`, arrays and the non-null alternative). */
export function objectOf(doc: OpenApiDoc, s: Schema | undefined, seen: string[] = []): { schema: Schema; name?: string; seen: string[] } | null {
  if (!s) return null;
  if (s.$ref) {
    if (seen.includes(s.$ref)) return null;
    const target = deref(doc, s);
    const r = objectOf(doc, target, [...seen, s.$ref]);
    return r ? { ...r, name: r.name ?? refName(s.$ref) } : null;
  }
  if (s.properties) return { schema: s, seen };
  const types = Array.isArray(s.type) ? s.type : [s.type];
  if (types.includes("array") && s.items) return objectOf(doc, s.items, seen);
  const alts = s.oneOf ?? s.anyOf;
  if (alts) {
    for (const a of alts) {
      const r = objectOf(doc, a, seen);
      if (r) return r;
    }
  }
  return null;
}

/** Constraints as text: "1–100", "default 50", "max. 500 items"… */
export function constraints(s: Schema): string[] {
  const out: string[] = [];
  if (s.minimum !== undefined && s.maximum !== undefined) out.push(`${s.minimum}–${s.maximum}`);
  else if (s.minimum !== undefined) out.push(`≥ ${s.minimum}`);
  else if (s.maximum !== undefined) out.push(`≤ ${s.maximum}`);
  if (s.minLength !== undefined && s.maxLength !== undefined) out.push(t("schema.lengthRange", { min: s.minLength, max: s.maxLength }));
  else if (s.minLength !== undefined) out.push(t("schema.minLength", { min: s.minLength }));
  else if (s.maxLength !== undefined) out.push(t("schema.maxLength", { max: s.maxLength }));
  if (s.minItems !== undefined) out.push(t("schema.minItems", { count: s.minItems }));
  if (s.maxItems !== undefined) out.push(t("schema.maxItems", { max: s.maxItems }));
  if (s.format && !["int64", "binary"].includes(s.format)) out.push(s.format);
  if (s.default !== undefined) out.push(t("schema.default", { value: JSON.stringify(s.default) }));
  return out;
}

/** Allowed values, following `$ref` to named enums (Folder, ThreadAction…). */
export function enumOf(doc: OpenApiDoc, s: Schema): unknown[] | undefined {
  if (s.enum) return s.enum;
  if (s.$ref) return deref(doc, s)?.enum;
  return undefined;
}

/** Example from the schema: the declared `example` or one built field by field. */
export function exampleOf(doc: OpenApiDoc, s: Schema | undefined, depth = 0): unknown {
  if (!s || depth > 6) return null;
  if (s.example !== undefined) return s.example;
  if (s.$ref) return exampleOf(doc, deref(doc, s), depth + 1);
  if (s.const !== undefined) return s.const;
  if (s.default !== undefined) return s.default;
  if (s.enum?.length) return s.enum[0];
  const alts = s.oneOf ?? s.anyOf;
  if (alts?.length) return exampleOf(doc, alts[0], depth + 1);
  if (s.properties) {
    const o: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(s.properties)) o[k] = exampleOf(doc, v, depth + 1);
    return o;
  }
  const ty = Array.isArray(s.type) ? s.type.find((x) => x !== "null") : s.type;
  switch (ty) {
    case "array":
      return [exampleOf(doc, s.items, depth + 1)];
    case "integer":
    case "number":
      return s.minimum ?? 0;
    case "boolean":
      return true;
    case "string":
      return s.format === "email" ? t("schema.exampleEmail") : t("schema.exampleText");
    case "object":
      return {};
    default:
      return null;
  }
}

export function jsonBody(op: Operation): MediaType | undefined {
  return op.requestBody?.content?.["application/json"];
}

const shellQuote = (s: string) => `'${s.replace(/'/g, `'\\''`)}'`;

/** `curl` example with `$RUSTMAIL_URL` and `$RUSTMAIL_TOKEN`. */
export function curlFor(doc: OpenApiDoc, o: Op): string {
  const params = o.op.parameters ?? [];
  let path = o.path;
  for (const p of params.filter((p) => p.in === "path")) {
    const v = p.example !== undefined ? String(p.example) : `<${p.name}>`;
    path = path.replace(`{${p.name}}`, encodeURI(v));
  }
  const lines = [`curl${o.method === "get" ? "" : ` -X ${o.method.toUpperCase()}`} "$RUSTMAIL_URL${path}"`];
  const query = params.filter((p) => p.in === "query" && (p.required || p.example !== undefined));
  if (query.length) {
    lines[0] = lines[0].replace(/^curl( -X GET)?/, "curl -G");
    for (const p of query) lines.push(`--data-urlencode ${shellQuote(`${p.name}=${p.example ?? `<${p.name}>`}`)}`);
  }
  const sec = o.op.security ?? [];
  if (sec.some((s) => "inboundSecret" in s)) lines.push(`-H "Authorization: Bearer $RUSTMAIL_INBOUND_SECRET"`);
  else if (sec.some((s) => "bearerAuth" in s)) lines.push(`-H "Authorization: Bearer $RUSTMAIL_TOKEN"`);
  for (const p of params.filter((p) => p.in === "header" && (p.required || p.example !== undefined))) {
    lines.push(`-H ${shellQuote(`${p.name}: ${p.example ?? `<${p.name}>`}`)}`);
  }
  const content = o.op.requestBody?.content;
  if (content?.["application/json"]) {
    const m = content["application/json"];
    const ex = m.example ?? exampleOf(doc, m.schema);
    lines.push(`-H "Content-Type: application/json"`);
    lines.push(`-d ${shellQuote(JSON.stringify(ex, null, 2))}`);
  } else if (content) {
    const type = Object.keys(content)[0];
    lines.push(`-H "Content-Type: ${type}"`);
    lines.push(`--data-binary @${type === "message/rfc822" ? t("curl.messageFile") : t("curl.file")}`);
  }
  if (o.path.includes("/attachments/")) lines.push(`-o ${t("curl.attachment")}`);
  return lines.join(" \\\n  ");
}

/** Search text: method, path, summary, description, tag and scope. */
export function haystack(o: Op): string {
  // Without the scope note added to every description (otherwise "key" would match everything).
  const description = (o.op.description ?? "")
    .split(/\n{2,}/)
    .filter((p) => !/^(With an API key|Web session only|Public:)/.test(p))
    .join(" ");
  return [o.method, o.path, o.op.summary, description, o.tag, o.op["x-rustmail-scope"], o.op.operationId]
    .filter(Boolean)
    .join(" ")
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase();
}

export function normalize(q: string): string {
  return q.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().trim();
}
