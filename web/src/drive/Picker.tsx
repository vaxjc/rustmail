// Selector de Drive en un diálogo: elegir una carpeta (mover, «Guardar en Drive») o archivos
// («Insertar desde Drive» en Redactar).
import { useEffect, useState, type ReactNode } from "react";
import { ChevronRight, FolderPlus, HardDrive, Search, Users } from "lucide-react";
import { Dialog, Spinner } from "../lib/ui";
import { driveApi, errText, type Crumb, type Item } from "./driveApi";
import { FileIcon, humanSize, shortDate } from "./fileTypes";
import "./drive.css";

type Place = { kind: "my"; folder: string | null } | { kind: "shared" } | { kind: "search"; q: string };

function canWrite(it: Item | null) {
  return !it || it.role === "owner" || it.role === "editor";
}

export function DrivePicker({
  title,
  mode,
  confirmLabel,
  onClose,
  onPick,
  disabledIds = [],
  extraFooter,
}: {
  title: string;
  /** folder: devuelve la carpeta abierta; files: los archivos marcados. */
  mode: "folder" | "files";
  confirmLabel: string;
  onClose: () => void;
  onPick: (folderId: string | null, files: Item[]) => void | Promise<void>;
  /** Carpetas que no se pueden abrir (p. ej. las que se están moviendo). */
  disabledIds?: string[];
  extraFooter?: ReactNode;
}) {
  const [place, setPlace] = useState<Place>({ kind: "my", folder: null });
  const [items, setItems] = useState<Item[] | null>(null);
  const [path, setPath] = useState<Crumb[]>([]);
  const [folder, setFolder] = useState<Item | null>(null);
  const [picked, setPicked] = useState<Item[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [q, setQ] = useState("");
  const [busy, setBusy] = useState(false);
  const [newName, setNewName] = useState<string | null>(null);

  useEffect(() => {
    setItems(null);
    setError(null);
    const p =
      place.kind === "my"
        ? driveApi.list(place.folder).then((r) => {
            setPath(r.path);
            setFolder(r.folder);
            return r.items;
          })
        : place.kind === "shared"
          ? driveApi.shared().then((r) => {
              setPath([]);
              setFolder(null);
              return r.items;
            })
          : driveApi.search({ q: place.q }).then((r) => {
              setPath([]);
              setFolder(null);
              return r.items;
            });
    p.then((list) => setItems(mode === "folder" ? list.filter((i) => i.kind === "folder") : list)).catch((e) => setError(errText(e)));
  }, [place, mode]);

  const open = (it: Item) => {
    if (it.kind === "folder") {
      if (!disabledIds.includes(it.id)) setPlace({ kind: "my", folder: it.id });
    } else if (mode === "files") {
      setPicked((p) => (p.some((x) => x.id === it.id) ? p.filter((x) => x.id !== it.id) : [...p, it]));
    }
  };
  const inShared = place.kind === "shared" || (place.kind === "my" && folder && folder.role !== "owner");
  const folderOk = mode === "folder" && place.kind === "my" && canWrite(folder);

  const confirm = async () => {
    setBusy(true);
    try {
      await onPick(place.kind === "my" ? place.folder : null, picked);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={title}
      onClose={onClose}
      width={600}
      footer={
        <>
          {extraFooter}
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy || (mode === "folder" ? !folderOk : picked.length === 0)} onClick={() => void confirm()}>
            {busy ? "Un momento…" : confirmLabel}
          </button>
        </>
      }
    >
      <div className="drv-picker">
        <div className="drv-picker-tabs" role="tablist">
          <button type="button" role="tab" aria-selected={place.kind === "my" && !inShared} className={place.kind === "my" && !inShared ? "on" : ""} onClick={() => setPlace({ kind: "my", folder: null })}>
            <HardDrive size={16} /> Mi unidad
          </button>
          <button type="button" role="tab" aria-selected={!!inShared} className={inShared ? "on" : ""} onClick={() => setPlace({ kind: "shared" })}>
            <Users size={16} /> Compartido conmigo
          </button>
          {mode === "files" && (
            <form
              className="drv-picker-search"
              onSubmit={(e) => {
                e.preventDefault();
                if (q.trim()) setPlace({ kind: "search", q: q.trim() });
              }}
            >
              <Search size={16} aria-hidden="true" />
              <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar" aria-label="Buscar en Drive" />
            </form>
          )}
        </div>
        {place.kind === "my" && (
          <nav className="drv-picker-crumbs" aria-label="Ruta">
            <button type="button" onClick={() => setPlace({ kind: "my", folder: null })}>
              {path.length && folder?.role !== "owner" ? "Compartido" : "Mi unidad"}
            </button>
            {path.map((c) => (
              <span key={c.id} className="drv-picker-crumb">
                <ChevronRight size={14} aria-hidden="true" />
                <button type="button" onClick={() => setPlace({ kind: "my", folder: c.id })}>
                  {c.name}
                </button>
              </span>
            ))}
          </nav>
        )}
        <div className="drv-picker-list" role="listbox" aria-multiselectable={mode === "files"}>
          {error && <p className="drv-error">{error}</p>}
          {!items && !error && (
            <div className="drv-center">
              <Spinner />
            </div>
          )}
          {items && items.length === 0 && <p className="drv-picker-empty muted">{mode === "folder" ? "No hay carpetas aquí" : "No hay archivos aquí"}</p>}
          {items?.map((it) => {
            const sel = picked.some((p) => p.id === it.id);
            const disabled = disabledIds.includes(it.id);
            return (
              <button
                key={it.id}
                type="button"
                role="option"
                aria-selected={sel}
                disabled={disabled}
                className={`drv-picker-row${sel ? " sel" : ""}`}
                onClick={() => open(it)}
                onDoubleClick={() => it.kind === "folder" && open(it)}
              >
                <FileIcon item={it} size={20} />
                <span className="drv-picker-name">{it.name}</span>
                <span className="muted small">{it.kind === "folder" ? "" : humanSize(it.size)}</span>
                <span className="muted small drv-picker-date">{shortDate(it.updated_at)}</span>
                {it.kind === "folder" && <ChevronRight size={16} className="muted" aria-hidden="true" />}
              </button>
            );
          })}
        </div>
        {mode === "folder" && place.kind === "my" && canWrite(folder) && (
          <div className="drv-picker-new">
            {newName === null ? (
              <button type="button" className="btn text small" onClick={() => setNewName("")}>
                <FolderPlus size={16} /> Nueva carpeta
              </button>
            ) : (
              <form
                onSubmit={async (e) => {
                  e.preventDefault();
                  if (!newName.trim()) return;
                  try {
                    const r = await driveApi.createFolder(newName.trim(), place.folder);
                    setNewName(null);
                    setPlace({ kind: "my", folder: r.item.id });
                  } catch (err) {
                    setError(errText(err));
                  }
                }}
              >
                <input autoFocus value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="Nombre de la carpeta" aria-label="Nombre de la carpeta nueva" />
                <button type="submit" className="btn text small">
                  Crear
                </button>
              </form>
            )}
          </div>
        )}
        {mode === "files" && picked.length > 0 && <p className="drv-picker-count small muted">{picked.length === 1 ? "1 archivo seleccionado" : `${picked.length} archivos seleccionados`}</p>}
      </div>
    </Dialog>
  );
}
