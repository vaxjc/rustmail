// Shared shell for the RustMail editors: top bar (icon, editable title, star, save
// status, people present, Share), menus, slot for the toolbar, comments and
// version history. See docs/office-internals.md.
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
import { useT } from "./i18n";
import "./office.css";

export type ShellPanel = "comments" | "versions" | null;

export type OfficeShellApi = {
  item: Item | null;
  canEdit: boolean;
  canComment: boolean;
  /** Opens the comments panel with a new comment on the current selection. */
  startComment: () => void;
  openPanel: (p: ShellPanel) => void;
  /** Active comment thread (to highlight it in the document). */
  activeComment: string | null;
  setActiveComment: (id: string | null) => void;
  /** Exports with a registered format (`convert.ts`). */
  exportAs: (formatId: string) => Promise<void>;
};

const ShellCtx = createContext<OfficeShellApi | null>(null);

/** Shell API for the editor's components (toolbar, context menu…). */
export function useOfficeShell(): OfficeShellApi {
  const v = useContext(ShellCtx);
  if (!v) throw new Error("useOfficeShell fuera de EditorShell");
  return v;
}

function SaveStatus({ state }: { state: CollabState | null }) {
  const t = useT();
  const [, tick] = useState(0);
  useEffect(() => {
    const t = window.setInterval(() => tick((n) => n + 1), 5000);
    return () => window.clearInterval(t);
  }, []);
  if (!state) return null;
  if (state.status === "offline")
    return (
      <span className="ofc-status off" role="status">
        <CloudOff size={15} /> {state.saving ? t("status.offlinePending") : t("status.offline")}
      </span>
    );
  if (!state.synced)
    return (
      <span className="ofc-status" role="status">
        <Loader2 size={15} className="spin" /> {t("status.connecting")}
      </span>
    );
  if (state.role === "viewer" || state.role === "commenter")
    return (
      <span className="ofc-status" role="status">
        <Lock size={15} /> {state.role === "viewer" ? t("status.readOnly") : t("status.commentOnly")}
      </span>
    );
  if (state.saving)
    return (
      <span className="ofc-status" role="status">
        <Loader2 size={15} className="spin" /> {t("status.saving")}
      </span>
    );
  const secs = state.savedAt ? Math.max(0, Math.round((Date.now() - state.savedAt) / 1000)) : null;
  const label =
    secs === null || secs >= 3600
      ? t("status.saved")
      : secs < 5
        ? t("status.savedNow")
        : secs < 60
          ? t("status.savedSecs", { n: secs })
          : t("status.savedMins", { n: Math.round(secs / 60) });
  return (
    <span className="ofc-status ok" role="status">
      <Check size={15} /> {label}
    </span>
  );
}

function Presence({ provider, generation }: { provider: OfficeProvider | null; generation: number }) {
  const t = useT();
  const peers = usePeers(provider, generation).filter((p) => !p.self);
  if (!peers.length) return null;
  const shown = peers.slice(0, 4);
  return (
    <div className="ofc-presence" aria-label={t("presence.alsoHere", { names: peers.map((p) => p.name).join(", ") })}>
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
  /** Editor-specific menus (Edit, View, Insert, Format, Tools…). "File" is added by the shell. */
  menus: MenuDef[];
  /** Extra entries at the end of "File" (e.g. "Page setup"). */
  fileExtra?: MenuEntry[];
  /** Editor data for the exporters (e.g. the TipTap instance). */
  exportApp?: () => unknown;
  /** Print (by default `window.print()`). */
  onPrint?: () => void;
  toolbar?: ReactNode;
  /** Custom left side panel (e.g. the document outline). */
  leftPanel?: ReactNode;
  /** Extra buttons in the top bar (e.g. AI). */
  headerExtra?: ReactNode;
  comments?: CommentAnchorAdapter;
  /** Read-only view of an earlier version (that version's Y.Doc). */
  renderPreview?: (doc: Y.Doc) => ReactNode;
  children: ReactNode;
};

export function EditorShell(props: EditorShellProps) {
  const { kind, itemId, provider, state } = props;
  const t = useT();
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
  // Folders containing the document (the Drive path includes the item itself at the end).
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
    const name = title.trim();
    if (!item || !name || name === item.name) {
      setTitle(item?.name ?? "");
      return;
    }
    try {
      const r = await driveApi.patch(item.id, { name });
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
        toast(t("shell.exportFailed", { error: errText(e) }));
      }
    },
    [kind, exportCtx, toast, t],
  );

  const startComment = useCallback(() => {
    if (!canComment) return;
    const a = props.comments?.capture();
    if (!a) {
      toast(t("shell.selectToComment"));
      return;
    }
    setDraft(a);
    setPanel("comments");
  }, [canComment, props.comments, toast, t]);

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
        if (canEdit) officeApi.flush(itemId).then(() => toast(t("shell.allSaved")), (er) => toast(errText(er)));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [startComment, print, canEdit, itemId, toast, t]);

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
      toast(t("shell.copyCreated", { name: r.item.name }), p ? { label: t("shell.open"), run: () => nav(p) } : undefined);
    } catch (e) {
      toast(errText(e));
    }
  };

  const trash = async () => {
    if (!item || !confirm(t("shell.trashConfirm", { name: item.name }))) return;
    try {
      await driveApi.trashItem(item.id);
      toast(t("shell.trashed"));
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
      else toast(t("shell.noPreview"));
    } catch (e) {
      toast(errText(e));
    }
  };

  const restore = async () => {
    if (!preview) return;
    if (!confirm(t("shell.restoreConfirm"))) return;
    try {
      await officeApi.restore(itemId, preview.v.version);
      setPreview(null);
      toast(t("shell.restored"));
    } catch (e) {
      toast(errText(e));
    }
  };

  const formats = exportsFor(kind);
  const fileMenu: MenuDef = {
    id: "file",
    label: t("menu.file"),
    items: [
      { label: info.newLabel, icon: <FilePlus2 size={16} />, onClick: () => void createNew() },
      { label: t("menu.fromTemplate"), icon: <FilePlus2 size={16} />, onClick: () => nav(`${info.path}#plantillas`) },
      { label: t("menu.open"), icon: <FolderOpen size={16} />, shortcut: "Ctrl+O", onClick: () => setPicker("open") },
      { label: t("menu.makeCopy"), icon: <Copy size={16} />, onClick: () => void makeCopy() },
      "sep",
      { label: t("menu.share"), icon: <Users size={16} />, onClick: () => setShare(true) },
      { label: t("menu.downloadAs"), icon: <Download size={16} />, disabled: !formats.length, submenu: formats.map((f) => ({ label: f.label, onClick: () => void exportAs(f.id) })) },
      { label: t("menu.print"), icon: <Printer size={16} />, shortcut: "Ctrl+P", onClick: print },
      "sep",
      { label: t("menu.versionHistory"), icon: <History size={16} />, onClick: () => setPanel("versions") },
      {
        label: t("menu.nameCurrentVersion"),
        icon: <Tag size={16} />,
        hidden: !canEdit,
        onClick: () => {
          const n = prompt(t("menu.versionName"));
          if (n) officeApi.nameVersion(itemId, null, n).then(() => toast(t("menu.versionNamed")), (e) => toast(errText(e)));
        },
      },
      "sep",
      { label: t("menu.move"), icon: <FolderInput size={16} />, hidden: !canEdit, onClick: () => setPicker("move") },
      { label: t("menu.moveToTrash"), icon: <Trash2 size={16} />, hidden: !canEdit, onClick: () => void trash() },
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
        <h1>{t("shell.cantOpen")}</h1>
        <p>{error}</p>
        <Link className="btn primary" to={info.path}>
          {t("shell.goTo", { app: info.app })}
        </Link>
      </div>
    );

  return (
    <ShellCtx.Provider value={api}>
      <div className={`ofc-shell ofc-${kind}${mobile ? " is-mobile" : ""}`}>
        <header className="ofc-top">
          <Link to={info.path} className="ofc-app-icon" style={{ background: info.color }} aria-label={t("shell.appLink", { app: info.app })} title={t("shell.appLink", { app: info.app })}>
            {mobile ? <ArrowLeft size={20} /> : info.icon(22)}
          </Link>
          <div className="ofc-titlebox">
            <div className="ofc-title-row">
              <input
                ref={titleRef}
                className="ofc-title"
                value={title}
                aria-label={t("shell.docName")}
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
                <button type="button" className={`icon-btn ofc-star${item?.starred ? " on" : ""}`} aria-label={item?.starred ? t("shell.unstar") : t("shell.star")} title={t("shell.star")} onClick={() => void toggleStar()}>
                  <Star size={18} />
                </button>
              )}
              {!mobile && item && (
                <span className="ofc-path muted" title={folders.map((c) => c.name).join(" / ") || t("shell.myDrive")}>
                  {folders.length ? folders[folders.length - 1].name : item.role === "owner" ? t("shell.myDrive") : t("shell.sharedWithMe")}
                </span>
              )}
              <SaveStatus state={state} />
            </div>
            {!mobile && <Menubar menus={menus} />}
          </div>
          <div className="ofc-top-right">
            {!mobile && <Presence provider={provider} generation={state?.generation ?? 0} />}
            {props.headerExtra}
            <button type="button" className={`icon-btn${panel === "versions" ? " active" : ""}`} aria-label={t("menu.versionHistory")} title={t("menu.versionHistory")} onClick={() => setPanel(panel === "versions" ? null : "versions")}>
              <History size={20} />
            </button>
            <button type="button" className={`icon-btn${panel === "comments" ? " active" : ""}`} aria-label={t("shell.comments")} title={t("shell.comments")} onClick={() => setPanel(panel === "comments" ? null : "comments")}>
              <MessageSquare size={20} />
            </button>
            {mobile ? (
              <DropMenu label={t("menu.menu")} align="right" trigger={<MenuIcon size={20} />} items={menus.map((m) => ({ label: m.label, submenu: m.items }))} />
            ) : (
              <button type="button" className="btn primary ofc-share" onClick={() => setShare(true)}>
                <Users size={16} /> {t("shell.share")}
              </button>
            )}
          </div>
        </header>
        {props.toolbar && !preview && <div className="ofc-toolbar">{props.toolbar}</div>}
        {preview && (
          <div className="ofc-preview-bar" role="status">
            <span>
              {preview.v.name ? t("shell.viewingNamed", { name: preview.v.name }) : t("shell.viewingVersion", { version: preview.v.version })}
            </span>
            {canEdit && (
              <button type="button" className="btn primary small" onClick={() => void restore()}>
                {t("shell.restoreThis")}
              </button>
            )}
            <button type="button" className="btn outline small" onClick={() => setPreview(null)}>
              {t("shell.backToCurrent")}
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
                {/* The editor stays mounted while an earlier version is viewed (no state is lost). */}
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
          <button type="button" className="ofc-fab-comment" aria-label={t("shell.addComment")} title={t("shell.addComment")} onMouseDown={(e) => e.preventDefault()} onClick={startComment}>
            <MessageSquarePlus size={20} />
          </button>
        )}
        {share && item && <ShareDialog item={item} onClose={() => setShare(false)} onChanged={load} />}
        {picker === "open" && (
          <DrivePicker
            title={t("shell.openTitle")}
            mode="files"
            confirmLabel={t("shell.openTitle")}
            onClose={() => setPicker(null)}
            onPick={(_f, files) => {
              setPicker(null);
              const p = files[0] && editorPath(files[0]);
              if (p) nav(p);
              else if (files[0]) toast(t("shell.notRustmailDoc"));
            }}
          />
        )}
        {picker === "move" && item && (
          <DrivePicker
            title={t("shell.moveTitle", { name: item.name })}
            mode="folder"
            confirmLabel={t("shell.moveHere")}
            onClose={() => setPicker(null)}
            onPick={async (folder) => {
              setPicker(null);
              try {
                await driveApi.patch(item.id, { parent_id: folder ?? "root" });
                toast(t("shell.moved"));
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
