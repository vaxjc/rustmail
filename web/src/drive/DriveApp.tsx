// RustMail Drive (/drive): Mi unidad, Compartido conmigo, Recientes, Destacados, Papelera y búsqueda.
// Cuadrícula o lista, selección múltiple, arrastrar para subir o mover, menú contextual, panel de
// detalles, compartir, vistas previas y subidas con progreso. En móvil: lista, hojas inferiores y FAB.
import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent, type MouseEvent as RMouseEvent, type ReactNode } from "react";
import { Link, useLocation, useNavigate, useSearchParams } from "react-router-dom";
import {
  ArrowDown,
  ArrowUp,
  ChevronRight,
  Clock,
  Copy,
  Download,
  EllipsisVertical,
  Eye,
  FilePlus2,
  FileSpreadsheet,
  FileText,
  FileUp,
  FolderInput,
  FolderPlus,
  FolderUp,
  HardDrive,
  Info,
  LayoutGrid,
  Link2,
  List,
  Pencil,
  Plus,
  Presentation,
  RotateCcw,
  Search,
  Share2,
  Star,
  StarOff,
  Trash2,
  Upload,
  Users,
  X,
} from "lucide-react";
import { AppShell } from "../shell/AppShell";
import { Avatar, Dialog, IconButton, Spinner } from "../lib/ui";
import { useToast } from "../lib/toast";
import { MOBILE, useMedia } from "../lib/useMedia";
import { useAuth } from "../lib/auth";
import { driveApi, errText, type BatchAction, type Crumb, type Item, type Usage } from "./driveApi";
import { classify, FileIcon, humanSize, previewMode, shortDate, typeLabel } from "./fileTypes";
import { Preview } from "./Preview";
import { ShareDialog } from "./ShareDialog";
import { DetailsPanel } from "./DetailsPanel";
import { DrivePicker } from "./Picker";
import { filesFromDrop, filesFromInput, UploadPanel, useUploads } from "./uploads";
import "./drive.css";
// Editores de RustMail: abrir, crear, convertir y miniaturas (ver web/src/office y docs/office-internals.md).
import { KINDS, editorPath, isOfficeKind } from "../office/kinds";
import { convertibleKind, loadImporter } from "../office/convert";
import { officeApi, type OfficeKind } from "../office/officeApi";
import { OfficeThumb } from "../office/DriveThumb";

/** Entradas «Nuevo» de los editores. Cada editor pone `ready: true` al publicarse. */
const NEW_OFFICE: { kind: OfficeKind; ready: boolean }[] = [
  { kind: "doc", ready: true },
  { kind: "sheet", ready: true },
  { kind: "slides", ready: true },
];

type ViewKind = "my" | "folder" | "shared" | "recent" | "starred" | "trash" | "search";
type View = { kind: ViewKind; id?: string };
type SortKey = "name" | "updated" | "size";

const DRAG_MIME = "application/x-rustmail-drive";

const NAV: { kind: ViewKind; to: string; label: string; icon: ReactNode }[] = [
  { kind: "my", to: "/drive", label: "Mi unidad", icon: <HardDrive size={18} /> },
  { kind: "shared", to: "/drive/shared", label: "Compartido conmigo", icon: <Users size={18} /> },
  { kind: "recent", to: "/drive/recent", label: "Recientes", icon: <Clock size={18} /> },
  { kind: "starred", to: "/drive/starred", label: "Destacados", icon: <Star size={18} /> },
  { kind: "trash", to: "/drive/trash", label: "Papelera", icon: <Trash2 size={18} /> },
];

const TITLES: Record<ViewKind, string> = {
  my: "Mi unidad",
  folder: "",
  shared: "Compartido conmigo",
  recent: "Recientes",
  starred: "Destacados",
  trash: "Papelera",
  search: "Resultados de búsqueda",
};

function parseView(pathname: string): View {
  const rest = pathname.replace(/^\/drive\/?/, "");
  const [a, b] = rest.split("/");
  if (a === "folder" && b) return { kind: "folder", id: decodeURIComponent(b) };
  if (a === "shared" || a === "recent" || a === "starred" || a === "trash" || a === "search") return { kind: a };
  return { kind: "my" };
}

const canEdit = (it: Item | null | undefined) => !!it && (it.role === "owner" || it.role === "editor");

const DATE_FILTERS: { value: string; label: string; days: number | null }[] = [
  { value: "", label: "Cualquier fecha", days: null },
  { value: "1", label: "Hoy", days: 1 },
  { value: "7", label: "Últimos 7 días", days: 7 },
  { value: "30", label: "Últimos 30 días", days: 30 },
  { value: "365", label: "Último año", days: 365 },
];
const TYPE_FILTERS: { value: string; label: string }[] = [
  { value: "", label: "Cualquier tipo" },
  { value: "folder", label: "Carpetas" },
  { value: "doc", label: "Documentos" },
  { value: "sheet", label: "Hojas de cálculo" },
  { value: "slides", label: "Presentaciones" },
  { value: "pdf", label: "PDF" },
  { value: "image", label: "Imágenes" },
  { value: "video", label: "Vídeos" },
  { value: "audio", label: "Audio" },
  { value: "text", label: "Texto" },
  { value: "archive", label: "Comprimidos" },
];

export function DriveApp() {
  const toast = useToast();
  const { user } = useAuth();
  const nav = useNavigate();
  const loc = useLocation();
  const [params, setParams] = useSearchParams();
  const view = useMemo(() => parseView(loc.pathname), [loc.pathname]);
  const mobile = useMedia(MOBILE);

  const [items, setItems] = useState<Item[] | null>(null);
  const [path, setPath] = useState<Crumb[]>([]);
  const [folder, setFolder] = useState<Item | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [usage, setUsage] = useState<Usage | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const anchor = useRef<string | null>(null);
  const [layout, setLayout] = useState<"grid" | "list">(() => (localStorage.getItem("rustmail.drive.layout") === "grid" ? "grid" : "list"));
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: "name", dir: 1 });
  const [showDetails, setShowDetails] = useState(false);
  const [preview, setPreview] = useState<string | null>(null);
  const [shareItem, setShareItem] = useState<Item | null>(null);
  const [rename, setRename] = useState<Item | null>(null);
  const [newFolder, setNewFolder] = useState(false);
  const [moveIds, setMoveIds] = useState<string[] | null>(null);
  const [confirm, setConfirm] = useState<{ title: string; text: string; action: string; run: () => Promise<void> } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; ids: string[] } | null>(null);
  const [newMenu, setNewMenu] = useState<"side" | "sheet" | null>(null);
  const [dropping, setDropping] = useState(false);
  const [dragOver, setDragOver] = useState<string | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const folderInput = useRef<HTMLInputElement>(null);
  const loadSeq = useRef(0);

  useEffect(() => localStorage.setItem("rustmail.drive.layout", layout), [layout]);
  const effLayout = mobile ? "list" : layout;

  const q = params.get("q") ?? "";
  const fType = params.get("type") ?? "";
  const fOwner = params.get("owner") ?? "";
  const fDays = params.get("days") ?? "";

  const load = useCallback(async () => {
    const my = ++loadSeq.current;
    setError(null);
    try {
      let r: { items: Item[]; path?: Crumb[]; folder?: Item | null };
      switch (view.kind) {
        case "my":
          r = await driveApi.list(null);
          break;
        case "folder":
          r = await driveApi.list(view.id);
          break;
        case "shared":
          r = await driveApi.shared();
          break;
        case "recent":
          r = await driveApi.recent();
          break;
        case "starred":
          r = await driveApi.starred();
          break;
        case "trash":
          r = await driveApi.trash();
          break;
        case "search": {
          const days = DATE_FILTERS.find((d) => d.value === fDays)?.days;
          r = await driveApi.search({ q, type: fType || undefined, owner: fOwner || undefined, after: days ? Math.floor(Date.now() / 1000) - days * 86400 : undefined });
          break;
        }
      }
      if (my !== loadSeq.current) return;
      setItems(r.items);
      setPath(r.path ?? []);
      setFolder(r.folder ?? null);
    } catch (e) {
      if (my !== loadSeq.current) return;
      setItems([]);
      setError(errText(e));
    }
  }, [view, q, fType, fOwner, fDays]);

  const loadUsage = useCallback(() => {
    driveApi
      .usage()
      .then((r) => setUsage(r.usage))
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    setItems(null);
    setSelected([]);
    setPreview(null);
    void load();
  }, [load]);
  useEffect(loadUsage, [loadUsage]);
  useEffect(() => {
    const t = view.kind === "folder" ? folder?.name : view.kind === "search" ? `«${q}»` : TITLES[view.kind];
    document.title = t ? `${t} · Drive · RustMail` : "Drive · RustMail";
  }, [view, folder, q]);

  const refresh = useCallback(() => {
    void load();
    loadUsage();
  }, [load, loadUsage]);

  const uploads = useUploads((done) => {
    toast(done.length === 1 ? `«${done[0].name}» subido` : `${done.length} archivos subidos`);
    refresh();
  });

  // Ordenación local (en Recientes se respeta el orden del servidor salvo que se elija otro).
  const sorted = useMemo(() => {
    if (!items) return null;
    if (view.kind === "recent" && sort.key === "name" && sort.dir === 1) return items;
    const list = [...items];
    list.sort((a, b) => {
      if ((a.kind === "folder") !== (b.kind === "folder")) return a.kind === "folder" ? -1 : 1;
      const v = sort.key === "name" ? a.name.localeCompare(b.name, "es", { numeric: true, sensitivity: "base" }) : sort.key === "updated" ? a.updated_at - b.updated_at : a.size - b.size;
      return v * sort.dir;
    });
    return list;
  }, [items, sort, view.kind]);

  const byId = useMemo(() => new Map((items ?? []).map((i) => [i.id, i])), [items]);
  const selItems = selected.map((id) => byId.get(id)).filter((x): x is Item => !!x);
  const single = selItems.length === 1 ? selItems[0] : null;
  const inTrash = view.kind === "trash";
  // Dónde van las subidas y carpetas nuevas: la carpeta abierta si se puede escribir; si no, Mi unidad.
  const target: { id: string | null; writable: boolean; name: string } =
    view.kind === "folder" ? { id: view.id ?? null, writable: canEdit(folder), name: folder?.name ?? "" } : { id: null, writable: true, name: "Mi unidad" };

  // ---------- Acciones ----------

  const openItem = (it: Item) => {
    if (it.trashed_at) {
      setSelected([it.id]);
      setShowDetails(true);
      return;
    }
    if (it.kind === "folder") nav(`/drive/folder/${encodeURIComponent(it.id)}`);
    else if (isOfficeKind(it.kind)) {
      if (NEW_OFFICE.find((n) => n.kind === it.kind)?.ready) nav(editorPath(it)!);
      else toast("El editor de este tipo de documento llegará pronto");
    } else setPreview(it.id);
  };

  /** Crea un documento de RustMail en la carpeta abierta (o en Mi unidad) y lo abre. */
  const createOffice = async (kind: OfficeKind) => {
    try {
      const r = await officeApi.create({ kind, parent_id: target.writable ? target.id : null });
      nav(r.url);
    } catch (e) {
      toast(errText(e));
    }
  };

  /** «Abrir con…»: convierte un archivo (p. ej. .docx) en un documento de RustMail nuevo junto al original. */
  const openWith = async (it: Item) => {
    const kind = convertibleKind(it.name, it.mime);
    if (!kind) return;
    toast(`Convirtiendo «${it.name}»…`);
    try {
      const imp = await loadImporter(it.name, it.mime);
      if (!imp) throw new Error("Formato no admitido");
      const res = await fetch(driveApi.contentUrl(it.id), { credentials: "same-origin" });
      if (!res.ok) throw new Error(`Error ${res.status}`);
      const conv = await imp.import(await res.blob(), it.name);
      const parent = it.role === "owner" || it.role === "editor" ? it.parent_id : null;
      const r = await officeApi.create({ kind, name: it.name.replace(/\.[^.]+$/, ""), parent_id: parent, ydoc: conv.update, preview: conv.preview });
      nav(r.url);
    } catch (e) {
      toast(`No se pudo convertir: ${errText(e)}`);
    }
  };

  const batch = async (ids: string[], action: BatchAction, parent?: string, msg?: (n: number) => string, undo?: () => Promise<unknown>) => {
    try {
      const r = await driveApi.actions(ids, action, parent);
      if (r.errors.length) toast(r.errors.length === 1 ? r.errors[0].error : `${r.errors.length} elementos no se pudieron cambiar: ${r.errors[0].error}`);
      if (r.done && msg) toast(msg(r.done), undo ? { label: "Deshacer", run: () => void undo().then(refresh) } : undefined);
    } catch (e) {
      toast(errText(e));
    }
    setSelected((s) => s.filter((id) => !ids.includes(id)));
    refresh();
  };

  const trash = (ids: string[]) =>
    batch(ids, "trash", undefined, (n) => (n === 1 ? "Se movió a la papelera" : `${n} elementos movidos a la papelera`), () => driveApi.actions(ids, "restore"));
  const restore = (ids: string[]) => batch(ids, "restore", undefined, (n) => (n === 1 ? "Restaurado" : `${n} elementos restaurados`));
  const deleteForever = (ids: string[]) =>
    setConfirm({
      title: ids.length === 1 ? "¿Eliminar para siempre?" : `¿Eliminar ${ids.length} elementos para siempre?`,
      text: "No se podrá deshacer. Se borrarán también todas sus versiones.",
      action: "Eliminar para siempre",
      run: () => batch(ids, "delete_forever", undefined, (n) => (n === 1 ? "Eliminado para siempre" : `${n} elementos eliminados`)),
    });
  const star = (ids: string[], on: boolean) => batch(ids, on ? "star" : "unstar", undefined, (n) => (on ? (n === 1 ? "Destacado" : `${n} destacados`) : "Ya no está destacado"));
  const moveTo = async (ids: string[], parent: string | null, parentName?: string) => {
    const from = ids.map((id) => byId.get(id)?.parent_id ?? "root");
    await batch(ids, "move", parent ?? "root", (n) => (n === 1 ? `Movido a «${parentName ?? "Mi unidad"}»` : `${n} elementos movidos a «${parentName ?? "Mi unidad"}»`), async () => {
      for (let i = 0; i < ids.length; i++) await driveApi.patch(ids[i], { parent_id: from[i] });
    });
  };
  const copy = async (ids: string[]) => {
    for (const id of ids) {
      try {
        await driveApi.copy(id, byId.get(id)?.owner_id === user?.id ? byId.get(id)?.parent_id : null);
      } catch (e) {
        toast(errText(e));
      }
    }
    toast(ids.length === 1 ? "Copia creada" : `${ids.length} copias creadas`);
    refresh();
  };
  const download = (ids: string[]) => {
    const files = ids.map((id) => byId.get(id)).filter((i): i is Item => !!i && i.kind !== "folder");
    if (!files.length) {
      toast("Las carpetas no se pueden descargar enteras: abre la carpeta y descarga sus archivos");
      return;
    }
    files.forEach((f, i) =>
      window.setTimeout(() => {
        const a = document.createElement("a");
        a.href = driveApi.contentUrl(f.id, true);
        a.download = f.name;
        document.body.appendChild(a);
        a.click();
        a.remove();
      }, i * 400),
    );
  };
  const copyLink = async (it: Item) => {
    try {
      const s = await driveApi.shares(it.id);
      let url = s.link && s.link.audience !== "off" ? s.link_url : null;
      if (!url) {
        const r = await driveApi.setLink(it.id, { audience: "org" });
        url = r.link_url;
        toast("Enlace activado para tu organización");
      }
      if (url) await navigator.clipboard?.writeText(url);
      toast("Enlace copiado");
    } catch (e) {
      toast(errText(e));
    }
  };

  // ---------- Selección ----------

  const order = sorted?.map((i) => i.id) ?? [];
  const select = (id: string, e: { shiftKey: boolean; metaKey: boolean; ctrlKey: boolean }) => {
    if (e.shiftKey && anchor.current && order.includes(anchor.current)) {
      const [a, b] = [order.indexOf(anchor.current), order.indexOf(id)].sort((x, y) => x - y);
      setSelected(order.slice(a, b + 1));
    } else if (e.metaKey || e.ctrlKey) {
      setSelected((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id]));
      anchor.current = id;
    } else {
      setSelected([id]);
      anchor.current = id;
    }
  };
  const toggle = (id: string) => setSelected((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id]));

  const onRowClick = (it: Item, e: RMouseEvent) => {
    // En móvil (o con la selección ya iniciada por casillas) un toque abre; con selección activa, marca.
    if (mobile) {
      if (selected.length) toggle(it.id);
      else openItem(it);
      return;
    }
    select(it.id, e);
  };
  const onContext = (it: Item, e: RMouseEvent) => {
    e.preventDefault();
    const ids = selected.includes(it.id) ? selected : [it.id];
    if (!selected.includes(it.id)) setSelected([it.id]);
    setMenu({ x: e.clientX, y: e.clientY, ids });
  };
  const openMenuFor = (it: Item, el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    const ids = selected.includes(it.id) ? selected : [it.id];
    if (!selected.includes(it.id) && !mobile) setSelected([it.id]);
    setMenu({ x: r.right, y: r.bottom, ids });
  };

  // Teclado: Supr, Esc, Ctrl+A, Enter, F2.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable)) return;
      if (preview || shareItem || rename || newFolder || moveIds || confirm || menu) return;
      if (e.key === "Escape" && selected.length) setSelected([]);
      else if ((e.key === "Delete" || e.key === "Backspace") && selected.length && !inTrash) {
        e.preventDefault();
        void trash(selected);
      } else if (e.key === "a" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        setSelected(order);
      } else if (e.key === "Enter" && single) openItem(single);
      else if (e.key === "F2" && single && canEdit(single) && !inTrash) setRename(single);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  // ---------- Arrastrar ----------

  const onDragStart = (it: Item, e: DragEvent) => {
    if (inTrash) return e.preventDefault();
    const ids = selected.includes(it.id) ? selected : [it.id];
    if (!selected.includes(it.id)) setSelected([it.id]);
    e.dataTransfer.setData(DRAG_MIME, JSON.stringify(ids));
    e.dataTransfer.effectAllowed = "move";
  };
  const folderDrop = (destId: string | null, destName: string) => ({
    onDragOver: (e: DragEvent) => {
      if (e.dataTransfer.types.includes(DRAG_MIME)) {
        e.preventDefault();
        e.stopPropagation();
        e.dataTransfer.dropEffect = "move";
        setDragOver(destId ?? "root");
      }
    },
    onDragLeave: () => setDragOver((d) => (d === (destId ?? "root") ? null : d)),
    onDrop: (e: DragEvent) => {
      const raw = e.dataTransfer.getData(DRAG_MIME);
      setDragOver(null);
      if (!raw) return;
      e.preventDefault();
      e.stopPropagation();
      const ids = (JSON.parse(raw) as string[]).filter((id) => id !== destId);
      if (ids.length) void moveTo(ids, destId, destName);
    },
  });

  const paneDrop = {
    onDragOver: (e: DragEvent) => {
      if (e.dataTransfer.types.includes("Files")) {
        e.preventDefault();
        e.dataTransfer.dropEffect = target.writable ? "copy" : "none";
        setDropping(true);
      }
    },
    onDragLeave: (e: DragEvent) => {
      if (!(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node)) setDropping(false);
    },
    onDrop: async (e: DragEvent) => {
      if (!e.dataTransfer.types.includes("Files")) return;
      e.preventDefault();
      setDropping(false);
      if (!target.writable) {
        toast("No puedes subir archivos a esta carpeta");
        return;
      }
      const files = await filesFromDrop(e.dataTransfer);
      uploads.add(files, target.id);
    },
  };

  // ---------- Barra lateral ----------

  const newMenuItems = (close: () => void) => (
    <>
      <button type="button" className="menu-item" role="menuitem" onClick={() => { close(); setNewFolder(true); }}>
        <FolderPlus size={18} /> Carpeta nueva
      </button>
      <div className="drv-menu-sep" role="separator" />
      <button type="button" className="menu-item" role="menuitem" onClick={() => { close(); fileInput.current?.click(); }}>
        <FileUp size={18} /> Subir archivo
      </button>
      <button type="button" className="menu-item" role="menuitem" onClick={() => { close(); folderInput.current?.click(); }}>
        <FolderUp size={18} /> Subir carpeta
      </button>
      <div className="drv-menu-sep" role="separator" />
      {NEW_OFFICE.map((x) => {
        const icon = x.kind === "doc" ? <FileText size={18} className="drv-ic-doc" /> : x.kind === "sheet" ? <FileSpreadsheet size={18} className="drv-ic-sheet" /> : <Presentation size={18} className="drv-ic-slides" />;
        return x.ready ? (
          <button key={x.kind} type="button" className="menu-item" role="menuitem" disabled={!target.writable && view.kind === "folder"} onClick={() => { close(); void createOffice(x.kind); }}>
            {icon} {KINDS[x.kind].noun}
          </button>
        ) : (
          <button key={x.kind} type="button" className="menu-item drv-soon" role="menuitem" disabled aria-disabled="true">
            {icon} {KINDS[x.kind].noun} <span className="drv-soon-tag">Próximamente</span>
          </button>
        );
      })}
    </>
  );

  const sidebar = (
    <>
      <div className="popover-anchor drv-new-anchor">
        <button type="button" className="compose-btn drv-new" onClick={() => setNewMenu(newMenu ? null : "side")} aria-haspopup="menu" aria-expanded={newMenu === "side"}>
          <Plus size={22} /> <span className="label-text">Nuevo</span>
        </button>
        {newMenu === "side" && (
          <>
            <div className="drv-catcher" onClick={() => setNewMenu(null)} aria-hidden="true" />
            <div className="popover menu drv-new-menu" role="menu">
              {newMenuItems(() => setNewMenu(null))}
            </div>
          </>
        )}
      </div>
      <ul className="nav-list" aria-label="Secciones de Drive">
        {NAV.map((n) => {
          const active = view.kind === n.kind || (n.kind === "my" && view.kind === "folder" && folder?.role === "owner") || (n.kind === "shared" && view.kind === "folder" && !!folder && folder.role !== "owner");
          const drop = n.kind === "my" ? folderDrop(null, "Mi unidad") : {};
          return (
            <li key={n.kind}>
              <Link
                to={n.to}
                className={`nav-item${active ? " active" : ""}${dragOver === "root" && n.kind === "my" ? " drv-drop-on" : ""}`}
                aria-current={active ? "page" : undefined}
                title={n.label}
                {...drop}
              >
                {n.icon}
                <span className="label-text">{n.label}</span>
              </Link>
            </li>
          );
        })}
      </ul>
      {usage && <StorageBar usage={usage} />}
    </>
  );

  // ---------- Cabecera de la vista ----------

  const title =
    view.kind === "folder" ? (
      <nav className="drv-crumbs" aria-label="Ruta">
        <Link to={folder?.role === "owner" || !folder ? "/drive" : "/drive/shared"} className="drv-crumb" {...folderDrop(null, "Mi unidad")}>
          {folder && folder.role !== "owner" ? "Compartido conmigo" : "Mi unidad"}
        </Link>
        {path.map((c, i) => (
          <span key={c.id} className="drv-crumb-wrap">
            <ChevronRight size={18} aria-hidden="true" className="drv-crumb-sep" />
            {i === path.length - 1 ? (
              <span className="drv-crumb current" aria-current="page">
                {c.name}
              </span>
            ) : (
              <Link to={`/drive/folder/${encodeURIComponent(c.id)}`} className={`drv-crumb${dragOver === c.id ? " drv-drop-on" : ""}`} {...(folder?.role === "owner" ? folderDrop(c.id, c.name) : {})}>
                {c.name}
              </Link>
            )}
          </span>
        ))}
      </nav>
    ) : (
      <h1 className="drv-title">{view.kind === "search" ? (q ? `Resultados de «${q}»` : "Búsqueda") : TITLES[view.kind]}</h1>
    );

  const selBar = selected.length > 0 && (
    <div className="drv-selbar" role="toolbar" aria-label="Acciones de la selección">
      <IconButton label="Quitar selección" onClick={() => setSelected([])}>
        <X size={18} />
      </IconButton>
      <span className="drv-selcount">{selected.length === 1 ? "1 seleccionado" : `${selected.length} seleccionados`}</span>
      {inTrash ? (
        <>
          <IconButton label="Restaurar" onClick={() => void restore(selected)}>
            <RotateCcw size={18} />
          </IconButton>
          <IconButton label="Eliminar para siempre" onClick={() => deleteForever(selected)}>
            <Trash2 size={18} />
          </IconButton>
        </>
      ) : (
        <>
          {single && canEdit(single) && (
            <IconButton label="Compartir" onClick={() => setShareItem(single)}>
              <Share2 size={18} />
            </IconButton>
          )}
          {selItems.some((i) => i.kind !== "folder") && (
            <IconButton label="Descargar" onClick={() => download(selected)}>
              <Download size={18} />
            </IconButton>
          )}
          {selItems.every(canEdit) && (
            <IconButton label="Mover" onClick={() => setMoveIds(selected)}>
              <FolderInput size={18} />
            </IconButton>
          )}
          {selItems.every((i) => i.role === "owner" || i.role === "editor") && (
            <IconButton label="Mover a la papelera" onClick={() => void trash(selected)}>
              <Trash2 size={18} />
            </IconButton>
          )}
          <IconButton
            label="Más acciones"
            onClick={() => {
              const el = document.querySelector<HTMLElement>(".drv-selbar");
              const r = el?.getBoundingClientRect();
              setMenu({ x: r ? r.right - 8 : 200, y: r ? r.bottom : 120, ids: selected });
            }}
          >
            <EllipsisVertical size={18} />
          </IconButton>
        </>
      )}
    </div>
  );

  const previewList = (sorted ?? []).filter((i) => i.kind !== "folder" && !i.trashed_at && classify(i) !== "doc" && classify(i) !== "sheet" && classify(i) !== "slides");
  const pIdx = preview ? previewList.findIndex((i) => i.id === preview) : -1;
  const pItem = pIdx >= 0 ? previewList[pIdx] : null;
  const detailsItem = single ?? (view.kind === "folder" && !selected.length ? folder : null);

  const searchBox = <DriveSearch key={q} initial={q} onSearch={(v) => nav(`/drive/search?q=${encodeURIComponent(v)}`)} />;

  return (
    <AppShell app="drive" sidebar={sidebar} headerCenter={searchBox}>
      <input ref={fileInput} type="file" multiple hidden onChange={(e) => { uploads.add(filesFromInput(e.target.files), target.id); e.target.value = ""; }} />
      <input
        ref={folderInput}
        type="file"
        hidden
        // @ts-expect-error: atributo no estándar para elegir carpetas.
        webkitdirectory=""
        onChange={(e) => {
          uploads.add(filesFromInput(e.target.files), target.id);
          e.target.value = "";
        }}
      />
      {!inTrash && (
        <button type="button" className="fab drv-fab" aria-label="Nuevo" onClick={() => setNewMenu("sheet")}>
          <Plus size={24} />
        </button>
      )}
      <div className={`drv-pane${showDetails && !mobile ? " with-details" : ""}`}>
        <section className="drv-main" aria-label="Archivos" {...paneDrop} onClick={(e) => e.target === e.currentTarget && setSelected([])}>
          <header className="drv-head">
            {selBar || (
              <>
                {title}
                <div className="drv-head-actions">
                  {inTrash && (items?.length ?? 0) > 0 && (
                    <button
                      type="button"
                      className="btn text danger"
                      onClick={() =>
                        setConfirm({
                          title: "¿Vaciar la papelera?",
                          text: "Todo lo que hay en la papelera se eliminará para siempre. No se podrá deshacer.",
                          action: "Vaciar papelera",
                          run: async () => {
                            const r = await driveApi.emptyTrash();
                            toast(r.deleted === 1 ? "1 elemento eliminado" : `${r.deleted} elementos eliminados`);
                            refresh();
                          },
                        })
                      }
                    >
                      Vaciar papelera
                    </button>
                  )}
                  {!mobile && (
                    <div className="segmented drv-layout" role="group" aria-label="Vista">
                      <button type="button" className={layout === "list" ? "on" : ""} aria-pressed={layout === "list"} aria-label="Lista" title="Lista" onClick={() => setLayout("list")}>
                        <List size={18} />
                      </button>
                      <button type="button" className={layout === "grid" ? "on" : ""} aria-pressed={layout === "grid"} aria-label="Cuadrícula" title="Cuadrícula" onClick={() => setLayout("grid")}>
                        <LayoutGrid size={18} />
                      </button>
                    </div>
                  )}
                  <IconButton label={showDetails ? "Ocultar detalles" : "Ver detalles"} active={showDetails} onClick={() => setShowDetails(!showDetails)}>
                    <Info size={20} />
                  </IconButton>
                </div>
              </>
            )}
          </header>
          {view.kind === "search" && (
            <div className="drv-filters" role="group" aria-label="Filtros">
              <select aria-label="Tipo" value={fType} onChange={(e) => setParams((p) => { e.target.value ? p.set("type", e.target.value) : p.delete("type"); return p; })} className={fType ? "on" : ""}>
                {TYPE_FILTERS.map((t) => (
                  <option key={t.value} value={t.value}>
                    {t.label}
                  </option>
                ))}
              </select>
              <select aria-label="Propietario" value={fOwner} onChange={(e) => setParams((p) => { e.target.value ? p.set("owner", e.target.value) : p.delete("owner"); return p; })} className={fOwner ? "on" : ""}>
                <option value="">Cualquier propietario</option>
                <option value="me">Míos</option>
                <option value="others">De otras personas</option>
              </select>
              <select aria-label="Fecha de modificación" value={fDays} onChange={(e) => setParams((p) => { e.target.value ? p.set("days", e.target.value) : p.delete("days"); return p; })} className={fDays ? "on" : ""}>
                {DATE_FILTERS.map((d) => (
                  <option key={d.value} value={d.value}>
                    {d.label}
                  </option>
                ))}
              </select>
            </div>
          )}
          {inTrash && <p className="drv-banner">Los elementos de la papelera se eliminan para siempre después de 30 días.</p>}
          <div className={`drv-body${dropping ? " dropping" : ""}`} onClick={(e) => e.target === e.currentTarget && setSelected([])}>
            {!sorted ? (
              <div className="drv-center">
                <Spinner />
              </div>
            ) : error ? (
              <div className="empty error">{error}</div>
            ) : sorted.length === 0 ? (
              <EmptyState kind={view.kind} canUpload={target.writable && !inTrash && view.kind !== "shared"} onUpload={() => fileInput.current?.click()} />
            ) : effLayout === "grid" ? (
              <GridView
                items={sorted}
                selected={selected}
                dragOver={dragOver}
                onClick={onRowClick}
                onOpen={openItem}
                onContext={onContext}
                onMenu={openMenuFor}
                onDragStart={onDragStart}
                folderDrop={folderDrop}
                draggable={!mobile && !inTrash}
              />
            ) : (
              <ListView
                items={sorted}
                selected={selected}
                dragOver={dragOver}
                sort={sort}
                setSort={setSort}
                showOwner={view.kind !== "my" && !(view.kind === "folder" && folder?.role === "owner")}
                trash={inTrash}
                mobile={mobile}
                onClick={onRowClick}
                onOpen={openItem}
                onToggle={toggle}
                onContext={onContext}
                onMenu={openMenuFor}
                onDragStart={onDragStart}
                folderDrop={folderDrop}
                draggable={!mobile && !inTrash}
                myId={user?.id ?? ""}
              />
            )}
            {dropping && (
              <div className="drv-dropzone" aria-hidden="true">
                <Upload size={28} />
                <span>{target.writable ? `Suelta para subir a «${target.name}»` : "No puedes subir archivos aquí"}</span>
              </div>
            )}
          </div>
        </section>
        {showDetails && !mobile && <DetailsPanel item={detailsItem} onClose={() => setShowDetails(false)} onShare={setShareItem} onChanged={refresh} />}
      </div>
      {showDetails && mobile && detailsItem && (
        <Sheet onClose={() => setShowDetails(false)} label="Detalles">
          <DetailsPanel item={detailsItem} onClose={() => setShowDetails(false)} onShare={setShareItem} onChanged={refresh} />
        </Sheet>
      )}

      <UploadPanel up={uploads} />

      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          mobile={mobile}
          title={menu.ids.length === 1 ? byId.get(menu.ids[0])?.name : `${menu.ids.length} elementos`}
          onClose={() => setMenu(null)}
        >
          {menuActions(menu.ids.map((id) => byId.get(id)).filter((x): x is Item => !!x))}
        </ContextMenu>
      )}
      {newMenu === "sheet" && (
        <Sheet onClose={() => setNewMenu(null)} label="Nuevo">
          <div className="drv-sheet-menu" role="menu">
            {newMenuItems(() => setNewMenu(null))}
          </div>
        </Sheet>
      )}

      {pItem && (
        <Preview
          item={pItem}
          url={driveApi.contentUrl(pItem.id)}
          downloadUrl={driveApi.contentUrl(pItem.id, true)}
          onClose={() => setPreview(null)}
          onPrev={pIdx > 0 ? () => setPreview(previewList[pIdx - 1].id) : undefined}
          onNext={pIdx < previewList.length - 1 ? () => setPreview(previewList[pIdx + 1].id) : undefined}
          onShare={canEdit(pItem) ? () => setShareItem(pItem) : undefined}
          onInfo={() => {
            setSelected([pItem.id]);
            setPreview(null);
            setShowDetails(true);
          }}
        />
      )}
      {shareItem && <ShareDialog item={shareItem} onClose={() => setShareItem(null)} onChanged={refresh} />}
      {rename && (
        <NameDialog
          title="Cambiar nombre"
          initial={rename.name}
          selectStem={rename.kind !== "folder"}
          action="Aceptar"
          onClose={() => setRename(null)}
          onSave={async (name) => {
            await driveApi.patch(rename.id, { name });
            setRename(null);
            refresh();
          }}
        />
      )}
      {newFolder && (
        <NameDialog
          title="Carpeta nueva"
          initial="Carpeta sin título"
          action="Crear"
          onClose={() => setNewFolder(false)}
          onSave={async (name) => {
            if (!target.writable) throw new Error("No puedes crear carpetas aquí");
            await driveApi.createFolder(name, target.id);
            setNewFolder(false);
            refresh();
          }}
        />
      )}
      {moveIds && (
        <DrivePicker
          title={moveIds.length === 1 ? `Mover «${byId.get(moveIds[0])?.name ?? ""}»` : `Mover ${moveIds.length} elementos`}
          mode="folder"
          confirmLabel="Mover aquí"
          disabledIds={moveIds}
          onClose={() => setMoveIds(null)}
          onPick={async (folderId) => {
            const ids = moveIds;
            setMoveIds(null);
            let name = "Mi unidad";
            if (folderId) name = (await driveApi.get(folderId).catch(() => null))?.item.name ?? "la carpeta";
            await moveTo(ids, folderId, name);
          }}
        />
      )}
      {confirm && (
        <Dialog
          title={confirm.title}
          onClose={() => setConfirm(null)}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => setConfirm(null)}>
                Cancelar
              </button>
              <button
                type="button"
                className="btn primary drv-danger"
                onClick={async () => {
                  const c = confirm;
                  setConfirm(null);
                  try {
                    await c.run();
                  } catch (e) {
                    toast(errText(e));
                  }
                }}
              >
                {confirm.action}
              </button>
            </>
          }
        >
          <p>{confirm.text}</p>
        </Dialog>
      )}
    </AppShell>
  );

  function menuActions(list: Item[]): ReactNode {
    const close = () => setMenu(null);
    const ids = list.map((i) => i.id);
    const one = list.length === 1 ? list[0] : null;
    const edit = list.length > 0 && list.every(canEdit);
    const act = (fn: () => void) => () => {
      close();
      fn();
    };
    if (inTrash)
      return (
        <>
          <MenuItem icon={<RotateCcw size={18} />} label="Restaurar" onClick={act(() => void restore(ids))} />
          <MenuItem icon={<Trash2 size={18} />} label="Eliminar para siempre" danger onClick={act(() => deleteForever(ids))} />
          {one && <MenuItem icon={<Info size={18} />} label="Detalles" onClick={act(() => setShowDetails(true))} />}
        </>
      );
    const allStarred = list.every((i) => i.starred);
    return (
      <>
        {one && <MenuItem icon={one.kind === "folder" ? <FolderInput size={18} /> : <Eye size={18} />} label={one.kind === "folder" || isOfficeKind(one.kind) ? "Abrir" : "Vista previa"} onClick={act(() => openItem(one))} />}
        {one && one.kind === "file" && convertibleKind(one.name, one.mime) && NEW_OFFICE.find((n) => n.kind === convertibleKind(one.name, one.mime))?.ready && (
          <MenuItem icon={<FilePlus2 size={18} />} label={`Abrir con ${KINDS[convertibleKind(one.name, one.mime)!].app}`} onClick={act(() => void openWith(one))} />
        )}
        {list.some((i) => i.kind !== "folder") && <MenuItem icon={<Download size={18} />} label="Descargar" onClick={act(() => download(ids))} />}
        <div className="drv-menu-sep" role="separator" />
        {one && canEdit(one) && <MenuItem icon={<Share2 size={18} />} label="Compartir" onClick={act(() => setShareItem(one))} />}
        {one && canEdit(one) && <MenuItem icon={<Link2 size={18} />} label="Copiar enlace" onClick={act(() => void copyLink(one))} />}
        {edit && <MenuItem icon={<FolderInput size={18} />} label="Mover" onClick={act(() => setMoveIds(ids))} />}
        {one && canEdit(one) && <MenuItem icon={<Pencil size={18} />} label="Cambiar nombre" onClick={act(() => setRename(one))} />}
        <MenuItem icon={allStarred ? <StarOff size={18} /> : <Star size={18} />} label={allStarred ? "Quitar de destacados" : "Añadir a destacados"} onClick={act(() => void star(ids, !allStarred))} />
        <MenuItem icon={<Copy size={18} />} label="Hacer una copia" onClick={act(() => void copy(ids))} />
        {one && (
          <MenuItem
            icon={<Info size={18} />}
            label="Detalles"
            onClick={act(() => {
              setSelected([one.id]);
              setShowDetails(true);
            })}
          />
        )}
        {edit && (
          <>
            <div className="drv-menu-sep" role="separator" />
            <MenuItem icon={<Trash2 size={18} />} label="Mover a la papelera" danger onClick={act(() => void trash(ids))} />
          </>
        )}
      </>
    );
  }
}

// ---------- Piezas ----------

function MenuItem({ icon, label, onClick, danger }: { icon: ReactNode; label: string; onClick: () => void; danger?: boolean }) {
  return (
    <button type="button" className={`menu-item${danger ? " danger" : ""}`} role="menuitem" onClick={onClick}>
      {icon} {label}
    </button>
  );
}

function ContextMenu({ x, y, mobile, title, onClose, children }: { x: number; y: number; mobile: boolean; title?: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });
  useEffect(() => {
    const el = ref.current;
    if (!el || mobile) return;
    const r = el.getBoundingClientRect();
    setPos({ left: Math.max(8, Math.min(x, window.innerWidth - r.width - 8)), top: Math.max(8, Math.min(y, window.innerHeight - r.height - 8)) });
    el.querySelector<HTMLElement>(".menu-item")?.focus();
  }, [x, y, mobile]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const items = Array.from(ref.current?.querySelectorAll<HTMLElement>(".menu-item:not(:disabled)") ?? []);
        const i = items.indexOf(document.activeElement as HTMLElement);
        items[(i + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  if (mobile)
    return (
      <Sheet onClose={onClose} label={title ?? "Acciones"}>
        {title && <div className="drv-sheet-title">{title}</div>}
        <div className="drv-sheet-menu" role="menu" ref={ref}>
          {children}
        </div>
      </Sheet>
    );
  return (
    <>
      <div className="drv-catcher" onMouseDown={onClose} onContextMenu={(e) => { e.preventDefault(); onClose(); }} aria-hidden="true" />
      <div className="drv-ctx menu" role="menu" ref={ref} style={pos}>
        {children}
      </div>
    </>
  );
}

/** Hoja inferior (móvil). */
function Sheet({ onClose, label, children }: { onClose: () => void; label: string; children: ReactNode }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <>
      <div className="drv-sheet-backdrop" onClick={onClose} aria-hidden="true" />
      <div className="drv-sheet" role="dialog" aria-modal="true" aria-label={label}>
        <div className="drv-sheet-grip" aria-hidden="true" />
        {children}
      </div>
    </>
  );
}

function StorageBar({ usage }: { usage: Usage }) {
  const pct = usage.quota ? Math.min(100, (usage.used / usage.quota) * 100) : 0;
  return (
    <div className="drv-storage" aria-label="Almacenamiento">
      <div className="drv-storage-head">
        <HardDrive size={16} aria-hidden="true" /> <span className="label-text">Almacenamiento</span>
      </div>
      {usage.quota ? (
        <>
          <div className={`drv-storage-bar${pct > 90 ? " full" : pct > 75 ? " warn" : ""}`} role="progressbar" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100}>
            <span style={{ width: `${pct}%` }} />
          </div>
          <span className="drv-storage-text label-text">
            {humanSize(usage.used)} de {humanSize(usage.quota)} usados
          </span>
        </>
      ) : (
        <span className="drv-storage-text label-text">{humanSize(usage.used)} usados</span>
      )}
      {usage.trash > 0 && <span className="drv-storage-text label-text muted">{humanSize(usage.trash)} en la papelera</span>}
    </div>
  );
}

function DriveSearch({ initial, onSearch }: { initial: string; onSearch: (q: string) => void }) {
  const [v, setV] = useState(initial);
  return (
    <form
      className="search drv-search"
      role="search"
      onSubmit={(e) => {
        e.preventDefault();
        onSearch(v.trim());
      }}
    >
      <IconButton label="Buscar" onClick={() => onSearch(v.trim())}>
        <Search size={20} />
      </IconButton>
      <input value={v} onChange={(e) => setV(e.target.value)} placeholder="Buscar en Drive" aria-label="Buscar en Drive" />
      {v && (
        <IconButton label="Borrar búsqueda" onClick={() => setV("")}>
          <X size={18} />
        </IconButton>
      )}
    </form>
  );
}

function EmptyState({ kind, canUpload, onUpload }: { kind: ViewKind; canUpload: boolean; onUpload: () => void }) {
  const text: Record<ViewKind, [string, string]> = {
    my: ["Aquí aparecerán tus archivos", "Arrastra archivos o carpetas aquí, o usa el botón «Nuevo»."],
    folder: ["Esta carpeta está vacía", "Arrastra archivos aquí para subirlos."],
    shared: ["Nada compartido contigo todavía", "Cuando alguien comparta un archivo o carpeta contigo, aparecerá aquí."],
    recent: ["Sin actividad reciente", "Los archivos que abras o cambies aparecerán aquí."],
    starred: ["No hay nada destacado", "Destaca archivos y carpetas para encontrarlos rápido."],
    trash: ["La papelera está vacía", "Lo que muevas a la papelera se borra para siempre a los 30 días."],
    search: ["Sin resultados", "Prueba con otras palabras o quita algún filtro."],
  };
  const [t, s] = text[kind];
  return (
    <div className="drv-empty">
      <span className="drv-empty-art" aria-hidden="true">
        {kind === "trash" ? <Trash2 size={40} /> : kind === "starred" ? <Star size={40} /> : kind === "shared" ? <Users size={40} /> : kind === "search" ? <Search size={40} /> : <FilePlus2 size={40} />}
      </span>
      <h2>{t}</h2>
      <p className="muted">{s}</p>
      {canUpload && (kind === "my" || kind === "folder") && (
        <button type="button" className="btn outline" onClick={onUpload}>
          <Upload size={16} /> Subir archivos
        </button>
      )}
    </div>
  );
}

type RowHandlers = {
  items: Item[];
  selected: string[];
  dragOver: string | null;
  onClick: (it: Item, e: RMouseEvent) => void;
  onOpen: (it: Item) => void;
  onContext: (it: Item, e: RMouseEvent) => void;
  onMenu: (it: Item, el: HTMLElement) => void;
  onDragStart: (it: Item, e: DragEvent) => void;
  folderDrop: (id: string | null, name: string) => object;
  draggable: boolean;
};

function GridView({ items, selected, dragOver, onClick, onOpen, onContext, onMenu, onDragStart, folderDrop, draggable }: RowHandlers) {
  const folders = items.filter((i) => i.kind === "folder");
  const files = items.filter((i) => i.kind !== "folder");
  return (
    <div className="drv-grid-wrap">
      {folders.length > 0 && (
        <>
          <h2 className="drv-group">Carpetas</h2>
          <div className="drv-grid folders" role="listbox" aria-multiselectable="true" aria-label="Carpetas">
            {folders.map((f) => (
              <div
                key={f.id}
                role="option"
                aria-selected={selected.includes(f.id)}
                tabIndex={0}
                className={`drv-folder-card${selected.includes(f.id) ? " sel" : ""}${dragOver === f.id ? " drv-drop-on" : ""}`}
                onClick={(e) => onClick(f, e)}
                onDoubleClick={() => onOpen(f)}
                onContextMenu={(e) => onContext(f, e)}
                onKeyDown={(e) => e.key === "Enter" && onOpen(f)}
                draggable={draggable}
                onDragStart={(e) => onDragStart(f, e)}
                {...(f.trashed_at ? {} : folderDrop(f.id, f.name))}
              >
                <FileIcon item={f} size={22} open={dragOver === f.id} />
                <span className="drv-card-name" title={f.name}>
                  {f.name}
                </span>
                {f.shared && <Users size={14} className="drv-badge" aria-label="Compartida" />}
                <button type="button" className="drv-more" aria-label={`Acciones de ${f.name}`} onClick={(e) => { e.stopPropagation(); onMenu(f, e.currentTarget); }}>
                  <EllipsisVertical size={16} />
                </button>
              </div>
            ))}
          </div>
        </>
      )}
      {files.length > 0 && (
        <>
          <h2 className="drv-group">Archivos</h2>
          <div className="drv-grid files" role="listbox" aria-multiselectable="true" aria-label="Archivos">
            {files.map((f) => (
              <div
                key={f.id}
                role="option"
                aria-selected={selected.includes(f.id)}
                tabIndex={0}
                className={`drv-file-card${selected.includes(f.id) ? " sel" : ""}`}
                onClick={(e) => onClick(f, e)}
                onDoubleClick={() => onOpen(f)}
                onContextMenu={(e) => onContext(f, e)}
                onKeyDown={(e) => e.key === "Enter" && onOpen(f)}
                draggable={draggable}
                onDragStart={(e) => onDragStart(f, e)}
              >
                <div className="drv-card-top">
                  <FileIcon item={f} size={18} />
                  <span className="drv-card-name" title={f.name}>
                    {f.name}
                  </span>
                  <button type="button" className="drv-more" aria-label={`Acciones de ${f.name}`} onClick={(e) => { e.stopPropagation(); onMenu(f, e.currentTarget); }}>
                    <EllipsisVertical size={16} />
                  </button>
                </div>
                <div className={`drv-thumb drv-thumb-${classify(f)}`}>
                  {isOfficeKind(f.kind) && !f.trashed_at ? (
                    <OfficeThumb item={f} />
                  ) : previewMode(f) === "image" && !f.trashed_at && f.size < 25 * 1024 * 1024 ? (
                    <img src={driveApi.contentUrl(f.id)} alt="" loading="lazy" draggable={false} />
                  ) : (
                    <FileIcon item={f} size={56} />
                  )}
                </div>
                <div className="drv-card-meta muted small">
                  {f.starred && <Star size={12} className="drv-star" aria-label="Destacado" />}
                  {f.shared && <Users size={12} aria-label="Compartido" />}
                  <span>
                    {humanSize(f.size)} · {shortDate(f.updated_at)}
                  </span>
                </div>
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}

function ListView({
  items,
  selected,
  dragOver,
  sort,
  setSort,
  showOwner,
  trash,
  mobile,
  onClick,
  onOpen,
  onToggle,
  onContext,
  onMenu,
  onDragStart,
  folderDrop,
  draggable,
  myId,
}: RowHandlers & {
  sort: { key: SortKey; dir: 1 | -1 };
  setSort: (s: { key: SortKey; dir: 1 | -1 }) => void;
  showOwner: boolean;
  trash: boolean;
  mobile: boolean;
  onToggle: (id: string) => void;
  myId: string;
}) {
  const head = (key: SortKey, label: string, cls: string) => (
    <button
      type="button"
      className={`drv-th ${cls}${sort.key === key ? " on" : ""}`}
      onClick={() => setSort({ key, dir: sort.key === key ? (sort.dir === 1 ? -1 : 1) : key === "name" ? 1 : -1 })}
      aria-label={`Ordenar por ${label.toLowerCase()}`}
    >
      {label}
      {sort.key === key && (sort.dir === 1 ? <ArrowUp size={14} /> : <ArrowDown size={14} />)}
    </button>
  );
  return (
    <div className={`drv-list${showOwner ? " with-owner" : ""}`} role="grid" aria-multiselectable="true" aria-label="Archivos">
      {!mobile && (
        <div className="drv-row drv-row-head" role="row">
          <span className="drv-check-cell" />
          {head("name", "Nombre", "c-name")}
          {showOwner && <span className="drv-th c-owner">Propietario</span>}
          {head("updated", trash ? "Fecha" : "Última modificación", "c-date")}
          {head("size", "Tamaño", "c-size")}
          <span className="c-more" />
        </div>
      )}
      {items.map((it) => {
        const sel = selected.includes(it.id);
        const isFolder = it.kind === "folder";
        return (
          <div
            key={it.id}
            role="row"
            aria-selected={sel}
            tabIndex={0}
            className={`drv-row${sel ? " sel" : ""}${dragOver === it.id ? " drv-drop-on" : ""}`}
            onClick={(e) => onClick(it, e)}
            onDoubleClick={() => onOpen(it)}
            onContextMenu={(e) => onContext(it, e)}
            onKeyDown={(e) => e.key === "Enter" && onOpen(it)}
            draggable={draggable}
            onDragStart={(e) => onDragStart(it, e)}
            {...(isFolder && !it.trashed_at ? folderDrop(it.id, it.name) : {})}
          >
            <span className="drv-check-cell">
              <input
                type="checkbox"
                className="drv-check-box"
                checked={sel}
                aria-label={`Seleccionar ${it.name}`}
                onClick={(e) => e.stopPropagation()}
                onChange={() => onToggle(it.id)}
              />
            </span>
            <span className="c-name" role="gridcell">
              <span className="drv-row-icon">
                <FileIcon item={it} size={20} open={dragOver === it.id} />
              </span>
              <span className="drv-row-text">
                <span className="drv-row-name" title={it.name}>
                  {it.name}
                </span>
                {mobile && (
                  <span className="drv-row-sub muted small">
                    {it.starred && <Star size={11} className="drv-star" aria-label="Destacado" />}
                    {it.shared && <Users size={11} aria-label="Compartido" />}
                    {isFolder ? "Carpeta" : humanSize(it.size)} · {shortDate(it.updated_at)}
                    {it.owner_id !== myId ? ` · ${it.owner_name}` : ""}
                  </span>
                )}
              </span>
              {!mobile && it.shared && <Users size={14} className="drv-badge" aria-label="Compartido" />}
              {!mobile && it.starred && <Star size={14} className="drv-badge drv-star" aria-label="Destacado" />}
            </span>
            {!mobile && showOwner && (
              <span className="c-owner muted" role="gridcell">
                <Avatar name={it.owner_name || it.owner_email} email={it.owner_email} size={22} />
                <span className="drv-ellipsis">{it.owner_id === myId ? "yo" : it.owner_name || it.owner_email}</span>
              </span>
            )}
            {!mobile && (
              <span className="c-date muted" role="gridcell" title={new Date((trash && it.trashed_at ? it.trashed_at : it.updated_at) * 1000).toLocaleString("es")}>
                {shortDate(trash && it.trashed_at ? it.trashed_at : it.updated_at)}
                {!trash && it.modified_by_name && <span className="drv-by"> · {it.modified_by === myId ? "yo" : it.modified_by_name}</span>}
              </span>
            )}
            {!mobile && (
              <span className="c-size muted" role="gridcell">
                {isFolder ? "—" : humanSize(it.size)}
              </span>
            )}
            <span className="c-more">
              <button type="button" className="drv-more" aria-label={`Acciones de ${it.name}`} title={typeLabel(it)} onClick={(e) => { e.stopPropagation(); onMenu(it, e.currentTarget); }}>
                <EllipsisVertical size={18} />
              </button>
            </span>
          </div>
        );
      })}
    </div>
  );
}

function NameDialog({
  title,
  initial,
  action,
  selectStem,
  onClose,
  onSave,
}: {
  title: string;
  initial: string;
  action: string;
  selectStem?: boolean;
  onClose: () => void;
  onSave: (name: string) => Promise<void>;
}) {
  const [v, setV] = useState(initial);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const el = input.current;
    if (!el) return;
    const dot = initial.lastIndexOf(".");
    window.requestAnimationFrame(() => el.setSelectionRange(0, selectStem && dot > 0 ? dot : initial.length));
  }, [initial, selectStem]);
  const submit = async () => {
    if (!v.trim()) return;
    setBusy(true);
    try {
      await onSave(v.trim());
    } catch (e) {
      setErr(errText(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={title}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy || !v.trim()} onClick={() => void submit()}>
            {action}
          </button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <label className="field">
          <span>Nombre</span>
          <input ref={input} value={v} onChange={(e) => setV(e.target.value)} maxLength={255} />
        </label>
        {err && <p className="drv-error">{err}</p>}
      </form>
    </Dialog>
  );
}
