// RustMail Tareas (/tasks): listas, vistas (Todas, Destacadas, Hoy, Próximos 7 días), alta rápida,
// arrastrar para ordenar, detalle (lateral en escritorio, hoja inferior en móvil) y atajos de teclado.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { CalendarRange, EllipsisVertical, Keyboard, ListTodo, Pencil, Plus, Star, Sun, Trash2 } from "lucide-react";
import { AppShell } from "../shell/AppShell";
import { useHotkeys } from "../lib/hotkeys";
import { Dialog, IconButton, Spinner } from "../lib/ui";
import { MOBILE, useMedia } from "../lib/useMedia";
import { TaskBoard, type TaskBoardHandle } from "./TaskBoard";
import { TaskDetail } from "./TaskDetail";
import { childrenOf, useTaskStore } from "./useTaskStore";
import { buildView, parseScope, SCOPE_NAMES, scopeCount, scopeKey, visibleOrder, type Scope } from "./views";
import "./tasks.css";

const VIEWS: { kind: Exclude<Scope["kind"], "list">; icon: JSX.Element }[] = [
  { kind: "all", icon: <ListTodo size={18} /> },
  { kind: "starred", icon: <Star size={18} /> },
  { kind: "today", icon: <Sun size={18} /> },
  { kind: "week", icon: <CalendarRange size={18} /> },
];

const SHORTCUTS: [string, string][] = [
  ["n · c", "Nueva tarea"],
  ["j · ↓", "Siguiente tarea"],
  ["k · ↑", "Tarea anterior"],
  ["Enter · o", "Abrir el detalle"],
  ["x", "Completar / reabrir"],
  ["s", "Destacar"],
  ["Alt + ↑ / ↓", "Subir o bajar en la lista"],
  ["#", "Eliminar"],
  ["Esc", "Cerrar el detalle"],
  ["?", "Ver los atajos"],
];

export function TasksApp() {
  const store = useTaskStore();
  const [params, setParams] = useSearchParams();
  const scope = useMemo(() => parseScope(params.get("v"), store.lists), [params, store.lists]);
  const openId = params.get("t");
  const [selected, setSelected] = useState<string | null>(openId);
  const [listDialog, setListDialog] = useState<{ id?: string; name: string } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [help, setHelp] = useState(false);
  const [menu, setMenu] = useState(false);
  const board = useRef<TaskBoardHandle>(null);
  const mobile = useMedia(MOBILE);

  useEffect(() => {
    document.title = "Tareas · RustMail";
  }, []);
  useEffect(() => {
    if (openId) setSelected(openId);
  }, [openId]);

  const currentList = scope.kind === "list" ? store.lists?.find((l) => l.id === scope.id) : undefined;
  // Lista inexistente (borrada en otra pestaña): a la predeterminada.
  useEffect(() => {
    if (store.lists && scope.kind === "list" && !currentList) setParams({}, { replace: true });
  }, [store.lists, scope, currentList, setParams]);

  const go = (s: Scope) => {
    const p = new URLSearchParams();
    p.set("v", scopeKey(s));
    setParams(p);
    setSelected(null);
  };
  const openTask = useCallback(
    (id: string | null) => {
      const p = new URLSearchParams(params);
      if (id) p.set("t", id);
      else p.delete("t");
      setParams(p, { replace: !!id === !!params.get("t") });
      if (id) setSelected(id);
    },
    [params, setParams],
  );

  const lists = store.lists ?? [];
  const { groups } = useMemo(() => buildView(store.tasks, lists, scope), [store.tasks, lists, scope]);
  const order = useMemo(() => visibleOrder(groups, store.tasks), [groups, store.tasks]);
  const detail = openId ? store.tasks.find((t) => t.id === openId) ?? null : null;
  const sel = selected ? store.tasks.find((t) => t.id === selected) ?? null : null;

  const step = (d: 1 | -1) => {
    if (!order.length) return;
    const i = selected ? order.indexOf(selected) : -1;
    const next = order[Math.max(0, Math.min(order.length - 1, i === -1 ? (d === 1 ? 0 : order.length - 1) : i + d))];
    setSelected(next);
    if (openId) openTask(next);
    window.requestAnimationFrame(() => document.querySelector(`[data-task-row="${CSS.escape(next)}"]`)?.scrollIntoView({ block: "nearest" }));
  };

  /** Alt+↑/↓: mueve la tarea seleccionada entre sus hermanas (vistas por lista). */
  const nudge = useCallback(
    (d: 1 | -1) => {
      if (!sel || sel.completed) return;
      const g = groups.find((x) => x.sortable && (x.items.some((t) => t.id === sel.id) || (sel.parent_id && x.items.some((t) => t.id === sel.parent_id))));
      if (!g) return;
      const sibs = sel.parent_id ? childrenOf(store.tasks, sel.parent_id).filter((t) => !t.completed) : g.items;
      const ids = sibs.map((t) => t.id);
      const i = ids.indexOf(sel.id);
      const j = i + d;
      if (i < 0 || j < 0 || j >= ids.length) return;
      const rest = ids.filter((x) => x !== sel.id);
      const orderIds = [...rest.slice(0, j), sel.id, ...rest.slice(j)];
      void store.move(sel.id, { after_id: j === 0 ? null : rest[j - 1] }, orderIds);
    },
    [sel, groups, store],
  );
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey || e.metaKey || e.ctrlKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      e.preventDefault();
      nudge(e.key === "ArrowUp" ? -1 : 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [nudge]);

  const toggleSel = () => sel && void store.setDone(sel, !sel.completed);
  useHotkeys({
    n: () => board.current?.focusAdd(),
    c: () => board.current?.focusAdd(),
    j: () => step(1),
    k: () => step(-1),
    ArrowDown: () => step(1),
    ArrowUp: () => step(-1),
    Enter: () => selected && openTask(selected),
    o: () => selected && openTask(selected),
    x: toggleSel,
    s: () => sel && void store.update(sel.id, { starred: !sel.starred }),
    "#": () => {
      if (!sel) return;
      store.remove(sel);
      if (openId === sel.id) openTask(null);
    },
    Delete: () => {
      if (!sel) return;
      store.remove(sel);
      if (openId === sel.id) openTask(null);
    },
    Escape: () => (openId ? openTask(null) : setSelected(null)),
    "?": () => setHelp(true),
  });

  const title = scope.kind === "list" ? currentList?.name ?? "" : SCOPE_NAMES[scope.kind];
  const count = scopeCount(store.tasks, scope);
  const completedInList = scope.kind === "list" ? store.tasks.filter((t) => t.list_id === scope.id && t.completed).length : 0;

  const sidebar = (
    <>
      <button type="button" className="compose-btn" onClick={() => board.current?.focusAdd()}>
        <Plus size={22} /> <span className="label-text">Crear tarea</span>
      </button>
      <ul className="nav-list" aria-label="Vistas">
        {VIEWS.map((v) => {
          const n = scopeCount(store.tasks, { kind: v.kind });
          const active = scope.kind === v.kind;
          return (
            <li key={v.kind}>
              <Link to={`/tasks?v=${v.kind}`} className={`nav-item${active ? " active" : ""}`} aria-current={active ? "page" : undefined} onClick={() => setSelected(null)} title={SCOPE_NAMES[v.kind]}>
                {v.icon}
                <span className="label-text">{v.kind === "all" ? "Todas" : SCOPE_NAMES[v.kind]}</span>
                {n > 0 && <span className="nav-count">{n}</span>}
              </Link>
            </li>
          );
        })}
      </ul>
      <div className="nav-section">
        <span className="label-text">Listas</span>
        <IconButton label="Nueva lista" className="small" onClick={() => setListDialog({ name: "" })}>
          <Plus size={16} />
        </IconButton>
      </div>
      <ul className="nav-list" aria-label="Listas">
        {lists.map((l) => {
          const active = scope.kind === "list" && scope.id === l.id;
          const n = scopeCount(store.tasks, { kind: "list", id: l.id });
          return (
            <li key={l.id}>
              <Link
                to={`/tasks?v=list:${l.id}`}
                className={`nav-item tsk-nav-list${active ? " active" : ""}`}
                aria-current={active ? "page" : undefined}
                data-drop-list={l.id}
                onClick={() => setSelected(null)}
                title={l.name}
              >
                <span className="tsk-list-dot" aria-hidden="true" />
                <span className="label-text tsk-nav-name">{l.name}</span>
                {n > 0 && <span className="nav-count">{n}</span>}
              </Link>
            </li>
          );
        })}
      </ul>
    </>
  );

  return (
    <AppShell app="tasks" sidebar={sidebar}>
      <button type="button" className="fab" aria-label="Nueva tarea" onClick={() => board.current?.focusAdd()}>
        <Plus size={24} />
      </button>
      <div className={`tsk-pane${detail ? " has-detail" : ""}`}>
        <section className="tsk-main" aria-label={title}>
          <header className="tsk-head">
            <div className="tsk-head-text">
              <h1>{title}</h1>
              <span className="muted small">{count === 0 ? "Todo al día" : count === 1 ? "1 pendiente" : `${count} pendientes`}</span>
            </div>
            <div className="tsk-head-actions">
              <IconButton label="Atajos de teclado (?)" onClick={() => setHelp(true)} className="desktop-only">
                <Keyboard size={18} />
              </IconButton>
              {currentList && (
                <div className="popover-anchor">
                  <IconButton label="Opciones de la lista" onClick={() => setMenu((m) => !m)} active={menu}>
                    <EllipsisVertical size={18} />
                  </IconButton>
                  {menu && (
                    <>
                      <div className="tsk-menu-catcher" onClick={() => setMenu(false)} aria-hidden="true" />
                      <div className="popover menu tsk-menu" role="menu">
                        <button type="button" className="menu-item" role="menuitem" onClick={() => { setMenu(false); setListDialog({ id: currentList.id, name: currentList.name }); }}>
                          <Pencil size={16} /> Cambiar nombre
                        </button>
                        <button
                          type="button"
                          className="menu-item"
                          role="menuitem"
                          disabled={!completedInList}
                          onClick={() => {
                            setMenu(false);
                            void store.clearCompleted(currentList.id);
                          }}
                        >
                          <Trash2 size={16} /> Borrar completadas{completedInList ? ` (${completedInList})` : ""}
                        </button>
                        {!currentList.is_default && (
                          <button type="button" className="menu-item danger" role="menuitem" onClick={() => { setMenu(false); setConfirmDelete(true); }}>
                            <Trash2 size={16} /> Eliminar lista
                          </button>
                        )}
                        {currentList.is_default && <div className="menu-title">La lista predeterminada no se puede eliminar</div>}
                      </div>
                    </>
                  )}
                </div>
              )}
            </div>
          </header>
          {!store.lists && !store.error ? (
            <div className="empty">
              <Spinner />
            </div>
          ) : (
            <TaskBoard
              ref={board}
              store={store}
              scope={scope}
              selectedId={openId ?? selected}
              onSelect={(id) => {
                setSelected(id);
                openTask(id);
              }}
            />
          )}
        </section>
        {detail && (
          <>
            {mobile && <div className="tsk-sheet-backdrop" onClick={() => openTask(null)} aria-hidden="true" />}
            <aside className={`tsk-detail-wrap${mobile ? " sheet" : ""}`} key={detail.id}>
              {mobile && <div className="tsk-sheet-grip" aria-hidden="true" />}
              <TaskDetail task={detail} store={store} onClose={() => openTask(null)} onOpenTask={(id) => openTask(id)} />
            </aside>
          </>
        )}
      </div>

      {listDialog && (
        <ListNameDialog
          initial={listDialog.name}
          title={listDialog.id ? "Cambiar nombre de la lista" : "Nueva lista"}
          onClose={() => setListDialog(null)}
          onSave={async (name) => {
            if (listDialog.id) await store.renameList(listDialog.id, name);
            else {
              const l = await store.createList(name);
              if (l) go({ kind: "list", id: l.id });
            }
            setListDialog(null);
          }}
        />
      )}
      {confirmDelete && currentList && (
        <Dialog
          title="¿Eliminar la lista?"
          onClose={() => setConfirmDelete(false)}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => setConfirmDelete(false)}>
                Cancelar
              </button>
              <button
                type="button"
                className="btn primary tsk-danger-btn"
                onClick={async () => {
                  setConfirmDelete(false);
                  if (await store.deleteList(currentList.id)) go({ kind: "list", id: store.defaultList?.id ?? "" });
                }}
              >
                Eliminar
              </button>
            </>
          }
        >
          <p>
            Se eliminarán «{currentList.name}» y sus {store.tasks.filter((t) => t.list_id === currentList.id).length} tareas. No se puede deshacer.
          </p>
        </Dialog>
      )}
      {help && (
        <Dialog title="Atajos de teclado" onClose={() => setHelp(false)}>
          <dl className="tsk-shortcuts">
            {SHORTCUTS.map(([k, d]) => (
              <div key={k} className="shortcut-row">
                <dt>
                  {k.split(" · ").map((x, i) => (
                    <span key={x}>
                      {i > 0 && " "}
                      <kbd>{x}</kbd>
                    </span>
                  ))}
                </dt>
                <dd>{d}</dd>
              </div>
            ))}
          </dl>
        </Dialog>
      )}
    </AppShell>
  );
}

function ListNameDialog({ initial, title, onClose, onSave }: { initial: string; title: string; onClose: () => void; onSave: (name: string) => Promise<void> }) {
  const [name, setName] = useState(initial);
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (!name.trim() || busy) return;
    setBusy(true);
    await onSave(name.trim());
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
          <button type="button" className="btn primary" disabled={!name.trim() || busy} onClick={() => void submit()}>
            Guardar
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
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={100} placeholder="p. ej. Trabajo" />
        </label>
      </form>
    </Dialog>
  );
}
