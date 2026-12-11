// Página de inicio común de los editores (/docs, /sheets, /slides): galería de plantillas, importar y
// documentos recientes del tipo (propios y compartidos), con miniatura de texto.
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { Search, Upload, Star } from "lucide-react";
import { AppShell, type AppId } from "../shell/AppShell";
import { Spinner } from "../lib/ui";
import { listDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { driveApi, errText, type Item } from "../drive/driveApi";
import { officeApi, type OfficeKind } from "./officeApi";
import { loadImporter } from "./convert";
import { KINDS, editorPath } from "./kinds";
import "./office.css";

export type OfficeTemplate = {
  id: string;
  name: string;
  /** Miniatura (un esquema en miniatura del contenido). */
  thumb: ReactNode;
  /** Estado inicial (Y.encodeStateAsUpdate) y texto de vista previa; sin `build`, documento en blanco. */
  build?: () => Promise<{ update: Uint8Array; preview?: string }>;
  /** Título del documento creado (por defecto, el nombre de la plantilla). */
  title?: string;
};

type Owner = "any" | "me" | "others";

export function OfficeHome({ kind, app, templates, accept }: { kind: OfficeKind; app: AppId; templates: OfficeTemplate[]; accept?: string }) {
  const info = KINDS[kind];
  const nav = useNavigate();
  const toast = useToast();
  const [items, setItems] = useState<Item[] | null>(null);
  const [previews, setPreviews] = useState<Record<string, string>>({});
  const [q, setQ] = useState("");
  const [owner, setOwner] = useState<Owner>("any");
  const [busy, setBusy] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  const tplRef = useRef<HTMLElement>(null);

  useEffect(() => {
    document.title = `${info.app} · RustMail`;
    if (location.hash === "#plantillas") tplRef.current?.scrollIntoView();
  }, [info.app]);

  useEffect(() => {
    let live = true;
    const t = window.setTimeout(() => {
      driveApi.search({ q, type: kind, owner: owner === "any" ? undefined : owner }).then(
        (r) => {
          if (!live) return;
          const list = [...r.items].sort((a, b) => b.updated_at - a.updated_at).slice(0, 60);
          setItems(list);
          const missing = list.map((i) => i.id).filter((id) => !(id in previews)).slice(0, 40);
          if (missing.length) officeApi.previews(missing).then((p) => live && setPreviews((old) => ({ ...old, ...p.previews })), () => {});
        },
        (e) => {
          if (live) {
            setItems([]);
            toast(errText(e));
          }
        },
      );
    }, 200);
    return () => {
      live = false;
      window.clearTimeout(t);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [q, owner, kind]);

  const create = async (t?: OfficeTemplate) => {
    if (busy) return;
    setBusy(true);
    try {
      const built = t?.build ? await t.build() : undefined;
      const r = await officeApi.create({ kind, name: t?.build ? (t.title ?? t.name) : undefined, ydoc: built?.update, preview: built?.preview });
      nav(r.url);
    } catch (e) {
      toast(errText(e));
      setBusy(false);
    }
  };

  const importFile = async (f: File) => {
    setBusy(true);
    try {
      const imp = await loadImporter(f.name, f.type);
      if (!imp || imp.kind !== kind) throw new Error("Formato no admitido");
      const r = await imp.import(f, f.name);
      const name = f.name.replace(/\.[^.]+$/, "");
      const c = await officeApi.create({ kind, name, ydoc: r.update, preview: r.preview });
      nav(c.url);
    } catch (e) {
      toast(`No se pudo importar: ${errText(e)}`);
      setBusy(false);
    }
  };

  const grouped = useMemo(() => items ?? [], [items]);

  return (
    <AppShell app={app}>
      <div className="ofc-home">
        <section className="ofc-home-new" ref={tplRef} id="plantillas" aria-label="Crear">
          <div className="ofc-home-new-head">
            <h1>Empezar {info.fem ? "una" : "un"} {info.noun.toLowerCase()} {info.fem ? "nueva" : "nuevo"}</h1>
            {accept && (
              <>
                <button type="button" className="btn outline small" disabled={busy} onClick={() => fileRef.current?.click()}>
                  <Upload size={16} /> Importar archivo
                </button>
                <input ref={fileRef} type="file" hidden accept={accept} onChange={(e) => e.target.files?.[0] && void importFile(e.target.files[0])} />
              </>
            )}
          </div>
          <div className="ofc-templates">
            {templates.map((t) => (
              <button key={t.id} type="button" className="ofc-template" disabled={busy} onClick={() => void create(t)}>
                <span className="ofc-template-thumb">{t.thumb}</span>
                <span className="ofc-template-name">{t.name}</span>
              </button>
            ))}
          </div>
        </section>
        <section className="ofc-home-recent" aria-label="Recientes">
          <div className="ofc-home-recent-head">
            <h2>{info.app} recientes</h2>
            <div className="ofc-home-filters">
              <label className="ofc-search">
                <Search size={16} />
                <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar por nombre" aria-label="Buscar por nombre" />
              </label>
              <select value={owner} onChange={(e) => setOwner(e.target.value as Owner)} aria-label="Propietario">
                <option value="any">De cualquiera</option>
                <option value="me">Míos</option>
                <option value="others">Compartidos conmigo</option>
              </select>
            </div>
          </div>
          {items === null ? (
            <Spinner />
          ) : grouped.length === 0 ? (
            <p className="muted ofc-home-empty">{q ? "Nada coincide con la búsqueda." : `Aún no hay ${info.app.toLowerCase()}. Crea uno con una plantilla.`}</p>
          ) : (
            <div className="ofc-recent-grid">
              {grouped.map((it) => (
                <button key={it.id} type="button" className="ofc-recent" onClick={() => nav(editorPath(it)!)}>
                  <span className={`ofc-recent-thumb ofc-thumb-${kind}`}>
                    <span className="ofc-recent-text">{previews[it.id] ?? ""}</span>
                  </span>
                  <span className="ofc-recent-meta">
                    <span className="ofc-recent-icon" style={{ color: info.color }}>
                      {info.icon(18)}
                    </span>
                    <span className="ofc-recent-name" title={it.name}>
                      {it.name}
                    </span>
                    {it.starred && <Star size={14} className="ofc-recent-star" />}
                  </span>
                  <span className="ofc-recent-sub muted">
                    {it.role === "owner" ? "Tú" : it.owner_name} · {listDate(it.updated_at)}
                  </span>
                </button>
              ))}
            </div>
          )}
        </section>
      </div>
    </AppShell>
  );
}
