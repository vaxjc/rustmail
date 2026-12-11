// Armazón común de los editores de RustMail: barra superior (icono, título editable, estrella, estado de
// guardado, personas presentes, Compartir), menús, hueco para la barra de herramientas, comentarios e
// historial de versiones. Ver docs/office-internals.md.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link, useNavigate } from "react-router-dom";
import type * as Y from "yjs";
import {
  ArrowLeft,
  CloudOff,
  Copy,
  Download,
  FilePlus2,
  FolderInput,
  FolderOpen,
  History,
  Loader2,
  Lock,
  MessageSquare,
  MessageSquarePlus,
  Menu as MenuIcon,
  Printer,
  Star,
  Trash2,
  Users,
  Check,
  Tag,
} from "lucide-react";
import { Avatar, Spinner } from "../lib/ui";
import { useToast } from "../lib/toast";
import { MOBILE, useMedia } from "../lib/useMedia";
import { ShareDialog } from "../drive/ShareDialog";
import { DrivePicker } from "../drive/Picker";
import { driveApi, errText, type Crumb, type Item } from "../drive/driveApi";
import { officeApi, type OfficeKind, type OfficeVersion } from "./officeApi";
import { usePeers, type CollabState, type OfficeProvider } from "./collab";
import { Menubar, DropMenu, type MenuDef, type MenuEntry } from "./Menubar";
import { CommentsPanel, type CommentAnchorAdapter } from "./CommentsPanel";
import { VersionHistory } from "./VersionHistory";
import { downloadBlob, exportsFor, fileName, type ExportContext } from "./convert";
import { KINDS, editorPath } from "./kinds";
import "./office.css";

export type ShellPanel = "comments" | "versions" | null;

export type OfficeShellApi = {
  item: Item | null;
  canEdit: boolean;
  canComment: boolean;
  /** Abre el panel de comentarios con un comentario nuevo sobre la selección actual. */
  startComment: () => void;
  openPanel: (p: ShellPanel) => void;
  /** Hilo de comentarios activo (para resaltarlo en el documento). */
  activeComment: string | null;
  setActiveComment: (id: string | null) => void;
  /** Exporta con un formato registrado (`convert.ts`). */
  exportAs: (formatId: string) => Promise<void>;
};

const ShellCtx = createContext<OfficeShellApi | null>(null);

/** API del armazón para los componentes del editor (barra de herramientas, menú contextual…). */
export function useOfficeShell(): OfficeShellApi {
  const v = useContext(ShellCtx);
  if (!v) throw new Error("useOfficeShell fuera de EditorShell");
  return v;
}

function SaveStatus({ state }: { state: CollabState | null }) {
  const [, tick] = useState(0);
  useEffect(() => {
    const t = window.setInterval(() => tick((n) => n + 1), 5000);
    return () => window.clearInterval(t);
  }, []);
  if (!state) return null;
  if (state.status === "offline")
    return (
      <span className="ofc-status off" role="status">
        <CloudOff size={15} /> Sin conexión{state.saving ? " · cambios pendientes" : ""}
      </span>
    );
  if (!state.synced)
    return (
      <span className="ofc-status" role="status">
        <Loader2 size={15} className="spin" /> Conectando…
      </span>
    );
  if (state.role === "viewer" || state.role === "commenter")
    return (
      <span className="ofc-status" role="status">
        <Lock size={15} /> {state.role === "viewer" ? "Solo lectura" : "Solo comentarios"}
      </span>
    );
  if (state.saving)
    return (
      <span className="ofc-status" role="status">
        <Loader2 size={15} className="spin" /> Guardando…
      </span>
    );
  const secs = state.savedAt ? Math.max(0, Math.round((Date.now() - state.savedAt) / 1000)) : null;
  const ago = secs === null ? "" : secs < 5 ? " · ahora" : secs < 60 ? ` · hace ${secs} s` : secs < 3600 ? ` · hace ${Math.round(secs / 60)} min` : "";
  return (
    <span className="ofc-status ok" role="status">
      <Check size={15} /> Guardado{ago}
    </span>
  );
}

function Presence({ provider, generation }: { provider: OfficeProvider | null; generation: number }) {
  const peers = usePeers(provider, generation).filter((p) => !p.self);
  if (!peers.length) return null;
  const shown = peers.slice(0, 4);
  return (
    <div className="ofc-presence" aria-label={`También aquí: ${peers.map((p) => p.name).join(", ")}`}>
      {shown.map((p) => (
        <span key={p.clientId} className="ofc-peer" title={`${p.name} (${p.email})`} style={{ boxShadow: `0 0 0 2px ${p.color}` }}>
          <Avatar name={p.name} email={p.email} size={30} />
        </span>
      ))}
      {peers.length > shown.length && <span className="ofc-peer-more">+{peers.length - shown.length}</span>}
    </div>
  );
}

export type EditorShellProps = {
  kind: OfficeKind;
  itemId: string;
  provider: OfficeProvider | null;
  state: CollabState | null;
  /** Menús propios (Editar, Ver, Insertar, Formato, Herramientas…). «Archivo» lo pone el armazón. */
  menus: MenuDef[];
  /** Entradas extra al final de «Archivo» (p. ej. «Configurar página»). */
  fileExtra?: MenuEntry[];
  /** Datos del editor para los exportadores (p. ej. la instancia de TipTap). */
  exportApp?: () => unknown;
  /** Imprimir (por defecto `window.print()`). */
  onPrint?: () => void;
  toolbar?: ReactNode;
  /** Panel lateral izquierdo propio (p. ej. el esquema del documento). */
  leftPanel?: ReactNode;
  /** Botones extra en la barra superior (p. ej. la IA). */
  headerExtra?: ReactNode;
  comments?: CommentAnchorAdapter;
  /** Vista de solo lectura de una versión anterior (Y.Doc de esa versión). */
  renderPreview?: (doc: Y.Doc) => ReactNode;
  children: ReactNode;
};

export function EditorShell(props: EditorShellProps) {
  const { kind, itemId, provider, state } = props;
  const info = KINDS[kind];
  const nav = useNavigate();
  const toast = useToast();
  const mobile = useMedia(MOBILE);
  const [item, setItem] = useState<Item | null>(null);
  const [path, setPath] = useState<Crumb[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [panel, setPanel] = useState<ShellPanel>(() => (new URLSearchParams(location.search).get("comment") ? "comments" : null));
  const [activeComment, setActiveComment] = useState<string | null>(() => new URLSearchParams(location.search).get("comment"));
  const [draft, setDraft] = useState<{ anchor: string; quote: string } | null>(null);
  const [share, setShare] = useState(false);
  const [picker, setPicker] = useState<"open" | "move" | null>(null);
  const [preview, setPreview] = useState<{ v: OfficeVersion; doc: Y.Doc } | null>(null);
  const [title, setTitle] = useState("");
  const titleRef = useRef<HTMLInputElement>(null);

  const role = state?.role ?? item?.role ?? null;
  // Carpetas que contienen el documento (la ruta de Drive incluye el propio elemento al final).
  const folders = path.filter((c) => c.id !== itemId);
  const canEdit = role === "editor" || role === "owner";
  const canComment = canEdit || role === "commenter";

  const load = useCallback(() => {
    officeApi.info(itemId).then(
      (r) => {
        setItem(r.item);
        setPath(r.path);
        setTitle(r.item.name);
        document.title = `${r.item.name} · ${info.app} · RustMail`;
      },
      (e) => setError(errText(e)),
    );
  }, [itemId, info.app]);
  useEffect(load, [load]);
  useEffect(() => provider?.onControl((m) => m.t === "meta" && load()), [provider, load]);
  useEffect(() => () => void (document.title = "RustMail"), []);

  const rename = async () => {
    const t = title.trim();
    if (!item || !t || t === item.name) {
      setTitle(item?.name ?? "");
      return;
    }
    try {
      const r = await driveApi.patch(item.id, { name: t });
      setItem(r.item);
      document.title = `${r.item.name} · ${info.app} · RustMail`;
      provider?.sendControl({ t: "meta" });
    } catch (e) {
      toast(errText(e));
      setTitle(item.name);
    }
  };

  const toggleStar = async () => {
    if (!item) return;
    const r = await driveApi.patch(item.id, { starred: !item.starred }).catch((e) => void toast(errText(e)));
    if (r) setItem(r.item);
  };

  const exportCtx = useCallback((): ExportContext | null => (provider ? { doc: provider.doc, title: item?.name ?? info.untitled, app: props.exportApp?.() } : null), [provider, item, info.untitled, props]);

  const exportAs = useCallback(
    async (id: string) => {
      const f = exportsFor(kind).find((x) => x.id === id);
      const ctx = exportCtx();
      if (!f || !ctx) return;
      try {
        const blob = await f.export(ctx);
        if (blob) downloadBlob(blob, fileName(ctx.title, f.ext));
      } catch (e) {
        toast(`No se pudo exportar: ${errText(e)}`);
      }
    },
    [kind, exportCtx, toast],
  );

  const startComment = useCallback(() => {
    if (!canComment) return;
    const a = props.comments?.capture();
    if (!a) {
      toast("Selecciona el texto que quieres comentar");
      return;
    }
    setDraft(a);
    setPanel("comments");
  }, [canComment, props.comments, toast]);

  const print = useCallback(() => (props.onPrint ? props.onPrint() : window.print()), [props]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.altKey && (e.key === "m" || e.key === "M" || e.code === "KeyM")) {
        e.preventDefault();
        startComment();
      } else if (mod && !e.altKey && (e.key === "p" || e.key === "P")) {
        e.preventDefault();
        print();
      } else if (mod && !e.altKey && !e.shiftKey && (e.key === "o" || e.key === "O")) {
        e.preventDefault();
        setPicker("open");
      } else if (mod && !e.altKey && (e.key === "s" || e.key === "S")) {
        e.preventDefault();
        if (canEdit) officeApi.flush(itemId).then(() => toast("Todos los cambios se han guardado en Drive"), (er) => toast(errText(er)));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [startComment, print, canEdit, itemId, toast]);

  const createNew = async () => {
    try {
      const r = await officeApi.create({ kind, parent_id: item?.parent_id ?? null });
      nav(r.url);
    } catch (e) {
      toast(errText(e));
    }
  };

  const makeCopy = async () => {
    if (!item) return;
    try {
      if (canEdit) await officeApi.flush(item.id);
      const r = await driveApi.copy(item.id, null);
      const p = editorPath(r.item);
      toast(`Se creó «${r.item.name}» en Mi unidad`, p ? { label: "Abrir", run: () => nav(p) } : undefined);
    } catch (e) {
      toast(errText(e));
    }
  };

  const trash = async () => {
    if (!item || !confirm(`¿Mover «${item.name}» a la papelera?`)) return;
    try {
      await driveApi.trashItem(item.id);
      toast("Movido a la papelera");
      nav(info.path);
    } catch (e) {
      toast(errText(e));
    }
  };

  const selectVersion = async (v: OfficeVersion | null) => {
    if (!v) {
      setPreview(null);
      return;
    }
    try {
      const r = await officeApi.readVersion(itemId, v.version);
      if (r) setPreview({ v, doc: r.doc });
      else toast("Esta versión no se puede previsualizar");
    } catch (e) {
      toast(errText(e));
    }
  };

  const restore = async () => {
    if (!preview) return;
    if (!confirm("¿Restaurar esta versión? La versión actual se conserva en el historial.")) return;
    try {
      await officeApi.restore(itemId, preview.v.version);
      setPreview(null);
      toast("Versión restaurada");
    } catch (e) {
      toast(errText(e));
    }
  };

  const formats = exportsFor(kind);
  const fileMenu: MenuDef = {
    id: "file",
    label: "Archivo",
    items: [
      { label: `${info.fem ? "Nueva" : "Nuevo"} ${info.noun.toLowerCase()}`, icon: <FilePlus2 size={16} />, onClick: () => void createNew() },
      { label: "Desde una plantilla…", icon: <FilePlus2 size={16} />, onClick: () => nav(`${info.path}#plantillas`) },
      { label: "Abrir…", icon: <FolderOpen size={16} />, shortcut: "Ctrl+O", onClick: () => setPicker("open") },
      { label: "Hacer una copia", icon: <Copy size={16} />, onClick: () => void makeCopy() },
      "sep",
      { label: "Compartir", icon: <Users size={16} />, onClick: () => setShare(true) },
      { label: "Descargar como", icon: <Download size={16} />, disabled: !formats.length, submenu: formats.map((f) => ({ label: f.label, onClick: () => void exportAs(f.id) })) },
      { label: "Imprimir", icon: <Printer size={16} />, shortcut: "Ctrl+P", onClick: print },
      "sep",
      { label: "Historial de versiones", icon: <History size={16} />, onClick: () => setPanel("versions") },
      {
        label: "Poner nombre a la versión actual",
        icon: <Tag size={16} />,
        hidden: !canEdit,
        onClick: () => {
          const n = prompt("Nombre de la versión");
          if (n) officeApi.nameVersion(itemId, null, n).then(() => toast("Versión guardada con nombre"), (e) => toast(errText(e)));
        },
      },
      "sep",
      { label: "Mover…", icon: <FolderInput size={16} />, hidden: !canEdit, onClick: () => setPicker("move") },
      { label: "Mover a la papelera", icon: <Trash2 size={16} />, hidden: !canEdit, onClick: () => void trash() },
      ...(props.fileExtra?.length ? (["sep", ...props.fileExtra] as MenuEntry[]) : []),
    ],
  };
  const menus = [fileMenu, ...props.menus];

  const api = useMemo<OfficeShellApi>(
    () => ({ item, canEdit, canComment, startComment, openPanel: setPanel, activeComment, setActiveComment, exportAs }),
    [item, canEdit, canComment, startComment, activeComment, exportAs],
  );

  if (error)
    return (
      <div className="ofc-error">
        <h1>No se puede abrir</h1>
        <p>{error}</p>
        <Link className="btn primary" to={info.path}>
          Ir a {info.app}
        </Link>
      </div>
    );

  return (
    <ShellCtx.Provider value={api}>
      <div className={`ofc-shell ofc-${kind}${mobile ? " is-mobile" : ""}`}>
        <header className="ofc-top">
          <Link to={info.path} className="ofc-app-icon" style={{ background: info.color }} aria-label={`RustMail ${info.app}`} title={`RustMail ${info.app}`}>
            {mobile ? <ArrowLeft size={20} /> : info.icon(22)}
          </Link>
          <div className="ofc-titlebox">
            <div className="ofc-title-row">
              <input
                ref={titleRef}
                className="ofc-title"
                value={title}
                aria-label="Nombre del documento"
                readOnly={!canEdit}
                onChange={(e) => setTitle(e.target.value)}
                onBlur={() => void rename()}
                onKeyDown={(e) => {
                  if (e.key === "Enter") titleRef.current?.blur();
                  if (e.key === "Escape") {
                    setTitle(item?.name ?? "");
                    setTimeout(() => titleRef.current?.blur());
                  }
                }}
                size={Math.max(8, Math.min(40, title.length + 1))}
              />
              {!mobile && (
                <button type="button" className={`icon-btn ofc-star${item?.starred ? " on" : ""}`} aria-label={item?.starred ? "Quitar de destacados" : "Destacar"} title="Destacar" onClick={() => void toggleStar()}>
                  <Star size={18} />
                </button>
              )}
              {!mobile && item && (
                <span className="ofc-path muted" title={folders.map((c) => c.name).join(" / ") || "Mi unidad"}>
                  {folders.length ? folders[folders.length - 1].name : item.role === "owner" ? "Mi unidad" : "Compartido conmigo"}
                </span>
              )}
              <SaveStatus state={state} />
            </div>
            {!mobile && <Menubar menus={menus} />}
          </div>
          <div className="ofc-top-right">
            {!mobile && <Presence provider={provider} generation={state?.generation ?? 0} />}
            {props.headerExtra}
            <button type="button" className={`icon-btn${panel === "versions" ? " active" : ""}`} aria-label="Historial de versiones" title="Historial de versiones" onClick={() => setPanel(panel === "versions" ? null : "versions")}>
              <History size={20} />
            </button>
            <button type="button" className={`icon-btn${panel === "comments" ? " active" : ""}`} aria-label="Comentarios" title="Comentarios" onClick={() => setPanel(panel === "comments" ? null : "comments")}>
              <MessageSquare size={20} />
            </button>
            {mobile ? (
              <DropMenu label="Menú" align="right" trigger={<MenuIcon size={20} />} items={menus.map((m) => ({ label: m.label, submenu: m.items }))} />
            ) : (
              <button type="button" className="btn primary ofc-share" onClick={() => setShare(true)}>
                <Users size={16} /> Compartir
              </button>
            )}
          </div>
        </header>
        {props.toolbar && !preview && <div className="ofc-toolbar">{props.toolbar}</div>}
        {preview && (
          <div className="ofc-preview-bar" role="status">
            <span>
              Viendo {preview.v.name ? `«${preview.v.name}»` : `la versión ${preview.v.version}`} (solo lectura)
            </span>
            {canEdit && (
              <button type="button" className="btn primary small" onClick={() => void restore()}>
                Restaurar esta versión
              </button>
            )}
            <button type="button" className="btn outline small" onClick={() => setPreview(null)}>
              Volver a la versión actual
            </button>
          </div>
        )}
        <div className="ofc-body">
          {props.leftPanel && !preview && props.leftPanel}
          <div className="ofc-canvas">
            {!provider || !state ? (
              <div className="center-screen">
                <Spinner />
              </div>
            ) : (
              <>
                {/* El editor sigue montado mientras se ve una versión anterior (no se pierde el estado). */}
                <div className="ofc-live" hidden={!!(preview && props.renderPreview)}>
                  {props.children}
                </div>
                {preview && props.renderPreview && props.renderPreview(preview.doc)}
              </>
            )}
          </div>
          {panel === "comments" && (
            <CommentsPanel
              itemId={itemId}
              provider={provider}
              adapter={props.comments}
              canComment={canComment}
              canEditDoc={canEdit}
              draft={draft}
              onDraftDone={() => setDraft(null)}
              active={activeComment}
              onActive={setActiveComment}
              onClose={() => {
                setPanel(null);
                setDraft(null);
              }}
            />
          )}
          {panel === "versions" && (
            <VersionHistory
              itemId={itemId}
              provider={provider}
              canEdit={canEdit}
              selected={preview?.v.version ?? null}
              onSelect={(v) => void selectVersion(v)}
              onClose={() => {
                setPanel(null);
                setPreview(null);
              }}
            />
          )}
        </div>
        {canComment && !preview && props.comments && (
          <button type="button" className="ofc-fab-comment" aria-label="Añadir comentario (Ctrl+Alt+M)" title="Añadir comentario (Ctrl+Alt+M)" onMouseDown={(e) => e.preventDefault()} onClick={startComment}>
            <MessageSquarePlus size={20} />
          </button>
        )}
        {share && item && <ShareDialog item={item} onClose={() => setShare(false)} onChanged={load} />}
        {picker === "open" && (
          <DrivePicker
            title="Abrir"
            mode="files"
            confirmLabel="Abrir"
            onClose={() => setPicker(null)}
            onPick={(_f, files) => {
              setPicker(null);
              const p = files[0] && editorPath(files[0]);
              if (p) nav(p);
              else if (files[0]) toast("Ese archivo no es un documento de RustMail; ábrelo desde Drive.");
            }}
          />
        )}
        {picker === "move" && item && (
          <DrivePicker
            title={`Mover «${item.name}»`}
            mode="folder"
            confirmLabel="Mover aquí"
            onClose={() => setPicker(null)}
            onPick={async (folder) => {
              setPicker(null);
              try {
                await driveApi.patch(item.id, { parent_id: folder ?? "root" });
                toast("Movido");
                load();
              } catch (e) {
                toast(errText(e));
              }
            }}
          />
        )}
      </div>
    </ShellCtx.Provider>
  );
}
