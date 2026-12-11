// Upload queue with progress: single files and whole folders (with their structure).
import { useCallback, useEffect, useRef, useState } from "react";
import { CheckCircle2, ChevronDown, ChevronUp, CircleAlert, X } from "lucide-react";
import { IconButton } from "../lib/ui";
import { driveApi, errText, uploadFile, type Item } from "./driveApi";
import { FileIcon, humanSize } from "./fileTypes";
import { useT } from "./i18n";

export type PendingFile = { file: File; /** Relative path with folders, e.g. "Photos/2026/a.jpg". */ path: string };

type Task = {
  id: number;
  name: string;
  size: number;
  loaded: number;
  state: "queued" | "uploading" | "done" | "error" | "cancelled";
  error?: string;
  abort?: () => void;
};

const PARALLEL = 3;
let seq = 0;

/** Reads what was dropped (files and folders) keeping the paths. */
export async function filesFromDrop(dt: DataTransfer): Promise<PendingFile[]> {
  const entries = Array.from(dt.items ?? [])
    .map((i) => (i.kind === "file" ? i.webkitGetAsEntry?.() : null))
    .filter((e): e is FileSystemEntry => !!e);
  if (!entries.length) return Array.from(dt.files).map((f) => ({ file: f, path: f.name }));
  const out: PendingFile[] = [];
  const walk = async (entry: FileSystemEntry, prefix: string): Promise<void> => {
    if (entry.isFile) {
      const file = await new Promise<File>((res, rej) => (entry as FileSystemFileEntry).file(res, rej));
      out.push({ file, path: prefix + file.name });
    } else if (entry.isDirectory) {
      const reader = (entry as FileSystemDirectoryEntry).createReader();
      // readEntries returns in batches: repeat until it comes back empty.
      for (;;) {
        const batch = await new Promise<FileSystemEntry[]>((res, rej) => reader.readEntries(res, rej));
        if (!batch.length) break;
        for (const child of batch) await walk(child, `${prefix}${entry.name}/`);
      }
    }
  };
  for (const e of entries) await walk(e, "");
  return out;
}

export function filesFromInput(list: FileList | null): PendingFile[] {
  return Array.from(list ?? []).map((f) => ({ file: f, path: (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name }));
}

export function useUploads(onUploaded: (items: Item[]) => void) {
  const [tasks, setTasks] = useState<Task[]>([]);
  const queue = useRef<{ id: number; file: File; name: string; parent: Promise<string | null> }[]>([]);
  const running = useRef(0);
  const doneItems = useRef<Item[]>([]);
  const flush = useRef<number | null>(null);
  const cb = useRef(onUploaded);
  cb.current = onUploaded;

  const patch = (id: number, p: Partial<Task>) => setTasks((ts) => ts.map((t) => (t.id === id ? { ...t, ...p } : t)));

  const pump = useCallback(() => {
    while (running.current < PARALLEL && queue.current.length) {
      const job = queue.current.shift()!;
      running.current++;
      void (async () => {
        try {
          const parent = await job.parent;
          const h = uploadFile(job.file, parent, (loaded) => patch(job.id, { loaded }), job.name);
          patch(job.id, { state: "uploading", abort: h.abort });
          const item = await h.promise;
          patch(job.id, { state: "done", loaded: job.file.size, abort: undefined });
          doneItems.current.push(item);
        } catch (e) {
          const cancelled = e instanceof DOMException && e.name === "AbortError";
          patch(job.id, { state: cancelled ? "cancelled" : "error", error: cancelled ? undefined : errText(e), abort: undefined });
        } finally {
          running.current--;
          // Notify once per batch so the list isn't reloaded with every file.
          if (flush.current) window.clearTimeout(flush.current);
          flush.current = window.setTimeout(() => {
            if (doneItems.current.length) cb.current(doneItems.current.splice(0));
          }, 250);
          pump();
        }
      })();
    }
  }, []);

  const add = useCallback(
    (files: PendingFile[], parentId: string | null) => {
      if (!files.length) return;
      // Folders: created once per path, in order, before uploading what's inside.
      const folders = new Map<string, Promise<string | null>>();
      const folderFor = (dir: string): Promise<string | null> => {
        if (!dir) return Promise.resolve(parentId);
        const hit = folders.get(dir);
        if (hit) return hit;
        const cut = dir.lastIndexOf("/");
        const parentDir = cut === -1 ? "" : dir.slice(0, cut);
        const name = cut === -1 ? dir : dir.slice(cut + 1);
        const p = folderFor(parentDir).then(async (pid) => (await driveApi.createFolder(name, pid)).item.id);
        folders.set(dir, p);
        return p;
      };
      const newTasks: Task[] = [];
      for (const f of files) {
        const id = ++seq;
        const cut = f.path.lastIndexOf("/");
        const dir = cut === -1 ? "" : f.path.slice(0, cut);
        const name = cut === -1 ? f.path : f.path.slice(cut + 1);
        newTasks.push({ id, name, size: f.file.size, loaded: 0, state: "queued" });
        queue.current.push({ id, file: f.file, name, parent: folderFor(dir) });
      }
      setTasks((ts) => [...ts.filter((t) => t.state === "queued" || t.state === "uploading"), ...newTasks]);
      pump();
    },
    [pump],
  );

  const cancel = (id: number) => {
    const queued = queue.current.findIndex((q) => q.id === id);
    if (queued !== -1) {
      queue.current.splice(queued, 1);
      patch(id, { state: "cancelled" });
      return;
    }
    tasks.find((t) => t.id === id)?.abort?.();
  };
  const cancelAll = () => {
    for (const q of queue.current) patch(q.id, { state: "cancelled" });
    queue.current = [];
    tasks.forEach((t) => t.abort?.());
  };
  const clear = () => setTasks([]);

  // Warning when closing the tab with uploads in progress.
  const busy = tasks.some((t) => t.state === "queued" || t.state === "uploading");
  useEffect(() => {
    if (!busy) return;
    const onUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
    };
    window.addEventListener("beforeunload", onUnload);
    return () => window.removeEventListener("beforeunload", onUnload);
  }, [busy]);

  return { tasks, add, cancel, cancelAll, clear, busy };
}

export function UploadPanel({ up }: { up: ReturnType<typeof useUploads> }) {
  const t = useT();
  const [min, setMin] = useState(false);
  if (!up.tasks.length) return null;
  const active = up.tasks.filter((t) => t.state === "queued" || t.state === "uploading");
  const done = up.tasks.filter((t) => t.state === "done").length;
  const failed = up.tasks.filter((t) => t.state === "error").length;
  const total = active.reduce((s, t) => s + t.size, 0);
  const loaded = active.reduce((s, t) => s + t.loaded, 0);
  const title = active.length ? t("up.uploading", { count: active.length }) : failed ? t("up.withErrors", { done, failed }) : t("up.completed", { count: done });
  return (
    <section className="drv-uploads" aria-label={t("up.label")}>
      <header className="drv-uploads-head">
        <span className="drv-uploads-title" role="status" aria-live="polite">
          {title}
        </span>
        <IconButton label={min ? t("action.show") : t("up.minimize")} onClick={() => setMin(!min)} className="dark">
          {min ? <ChevronUp size={18} /> : <ChevronDown size={18} />}
        </IconButton>
        <IconButton label={active.length ? t("up.cancelAll") : t("action.close")} onClick={() => (active.length ? up.cancelAll() : up.clear())} className="dark">
          <X size={18} />
        </IconButton>
      </header>
      {active.length > 0 && total > 0 && (
        <div className="drv-uploads-total">
          <span style={{ width: `${Math.round((loaded / total) * 100)}%` }} />
        </div>
      )}
      {!min && (
        <ul className="drv-uploads-list">
          {up.tasks.map((task) => (
            <li key={task.id} className={`drv-up ${task.state}`}>
              <FileIcon item={{ kind: "file", mime: "", name: task.name }} size={18} />
              <span className="drv-up-name" title={task.name}>
                {task.name}
                <span className="drv-up-sub">
                  {task.state === "error" ? task.error : task.state === "cancelled" ? t("up.cancelled") : task.state === "queued" ? t("up.queued") : task.state === "done" ? humanSize(task.size) : t("up.progress", { loaded: humanSize(task.loaded), total: humanSize(task.size) })}
                </span>
              </span>
              {task.state === "uploading" && <Ring value={task.size ? task.loaded / task.size : 0} />}
              {task.state === "done" && <CheckCircle2 size={20} className="drv-up-ok" aria-label={t("up.done")} />}
              {task.state === "error" && <CircleAlert size={20} className="drv-up-err" aria-label={t("up.error")} />}
              {(task.state === "uploading" || task.state === "queued") && (
                <button type="button" className="drv-up-cancel" aria-label={t("up.cancel", { name: task.name })} onClick={() => up.cancel(task.id)}>
                  <X size={16} />
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Ring({ value }: { value: number }) {
  const r = 8;
  const c = 2 * Math.PI * r;
  return (
    <svg width="22" height="22" viewBox="0 0 22 22" className="drv-ring" role="progressbar" aria-valuenow={Math.round(value * 100)} aria-valuemin={0} aria-valuemax={100}>
      <circle cx="11" cy="11" r={r} fill="none" stroke="var(--border)" strokeWidth="3" />
      <circle cx="11" cy="11" r={r} fill="none" stroke="var(--brand)" strokeWidth="3" strokeDasharray={c} strokeDashoffset={c * (1 - value)} transform="rotate(-90 11 11)" strokeLinecap="round" />
    </svg>
  );
}
