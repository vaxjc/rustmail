// A view's list: quick add, groups of pending tasks (drag to reorder or change list)
// and a collapsible "Completed (N)".
import { forwardRef, useEffect, useImperativeHandle, useMemo, useRef, useState, type PointerEvent as RPointerEvent, type JSX } from "react";
import { ChevronDown, Plus } from "lucide-react";
import { useToast } from "../lib/toast";
import { TaskRow } from "./TaskItem";
import type { Task } from "./tasksApi";
import { childrenOf, type TaskStore } from "./useTaskStore";
import { addDefaults, buildView, scopeKey, type Group, type Scope } from "./views";
import { useT } from "./i18n";

export type TaskBoardHandle = { focusAdd: () => void };

type Drag = { id: string; group: string; ids: string[]; index: number; overList: string | null; x: number; y: number; title: string };

const EMPTY = {
  list: "empty.list",
  all: "empty.all",
  starred: "empty.starred",
  today: "empty.today",
  week: "empty.week",
} as const satisfies Record<Scope["kind"], string>;

export const TaskBoard = forwardRef<
  TaskBoardHandle,
  {
    store: TaskStore;
    scope: Scope;
    selectedId: string | null;
    onSelect: (id: string) => void;
    compact?: boolean;
  }
>(function TaskBoard({ store, scope, selectedId, onSelect, compact }, ref) {
  const toast = useToast();
  const tr = useT();
  const lists = store.lists ?? [];
  // `tr` changes with the language: group titles are recomputed.
  const { groups, completed } = useMemo(() => buildView(store.tasks, lists, scope), [store.tasks, lists, scope, tr]);
  const [title, setTitle] = useState("");
  const [showDone, setShowDone] = useState(() => localStorage.getItem("rustmail.tasks.showDone") === "1");
  useEffect(() => localStorage.setItem("rustmail.tasks.showDone", showDone ? "1" : "0"), [showDone]);
  const addRef = useRef<HTMLInputElement>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  useImperativeHandle(ref, () => ({ focusAdd: () => addRef.current?.focus() }), []);

  const listName = (id: string) => lists.find((l) => l.id === id)?.name ?? "";
  const mixed = scope.kind !== "list" && scope.kind !== "all" && lists.length > 1;
  const pendingTotal = groups.reduce((n, g) => n + g.items.length, 0);

  const add = async () => {
    const t = title.trim();
    if (!t) return;
    setTitle("");
    const d = addDefaults(scope, store.defaultList?.id);
    const created = await store.create({ title: t, ...d });
    if (created && scope.kind !== "list" && scope.kind !== "all") toast(tr("board.addedTo", { list: listName(created.list_id) }));
  };

  // ---- Drag (mouse and touch): drop line between rows; dropping on a list moves it there. ----
  const startDrag = (e: RPointerEvent<HTMLElement>, t: Task, groupKey: string, ids: string[]) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const start = { id: t.id, group: groupKey, ids, index: ids.indexOf(t.id), overList: null, x: e.clientX, y: e.clientY, title: t.title };
    let cur: Drag = start;
    let lastOver: HTMLElement | null = null;
    let moved = false;
    setDrag(cur);
    document.body.classList.add("tsk-dragging");
    const onMove = (ev: PointerEvent) => {
      if (!moved && Math.abs(ev.clientY - start.y) + Math.abs(ev.clientX - start.x) < 4) return;
      moved = true;
      const rows = Array.from(document.querySelectorAll<HTMLElement>(`[data-group="${CSS.escape(groupKey)}"]`)).filter((r) => r.dataset.taskRow !== t.id);
      let index = 0;
      for (const r of rows) {
        const b = r.getBoundingClientRect();
        if (b.top + b.height / 2 < ev.clientY) index++;
      }
      const target = (document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null)?.closest<HTMLElement>("[data-drop-list]") ?? null;
      if (target !== lastOver) {
        lastOver?.classList.remove("drop-over");
        target?.classList.add("drop-over");
        lastOver = target;
      }
      // Auto-scroll near the edges.
      const sc = scrollRef.current;
      if (sc) {
        const b = sc.getBoundingClientRect();
        if (ev.clientY < b.top + 40) sc.scrollBy(0, -12);
        else if (ev.clientY > b.bottom - 40) sc.scrollBy(0, 12);
      }
      cur = { ...cur, index, overList: target?.dataset.dropList ?? null, x: ev.clientX, y: ev.clientY };
      setDrag(cur);
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      lastOver?.classList.remove("drop-over");
      document.body.classList.remove("tsk-dragging");
      setDrag(null);
      if (!moved) return;
      if (cur.overList) {
        if (cur.overList !== t.list_id || t.parent_id) {
          void store.move(t.id, { list_id: cur.overList, parent_id: null, after_id: null });
          toast(tr("board.movedTo", { list: listName(cur.overList) }));
        }
        return;
      }
      const rest = ids.filter((x) => x !== t.id);
      const order = [...rest.slice(0, cur.index), t.id, ...rest.slice(cur.index)];
      if (order.join() === ids.join()) return;
      void store.move(t.id, { after_id: cur.index === 0 ? null : rest[cur.index - 1] }, order);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  const rowFor = (t: Task, g: Group, opts: { sub?: boolean; groupKey: string; siblings: string[] }) => {
    const kids = !g.flat && !opts.sub ? childrenOf(store.tasks, t.id) : [];
    const parentTitle = g.flat && t.parent_id ? store.tasks.find((p) => p.id === t.parent_id)?.title : undefined;
    return (
      <TaskRow
        key={t.id}
        task={t}
        sub={opts.sub}
        compact={compact}
        group={opts.groupKey}
        selected={selectedId === t.id}
        completing={store.completing.has(t.id)}
        dragging={drag?.id === t.id}
        subtasks={kids.length ? { total: kids.length, done: kids.filter((k) => k.completed).length } : undefined}
        listName={mixed ? listName(t.list_id) : undefined}
        parentTitle={parentTitle}
        onOpen={() => onSelect(t.id)}
        onToggle={() => void store.setDone(t, !t.completed)}
        onStar={() => void store.update(t.id, { starred: !t.starred })}
        onDragStart={g.sortable && !t.completed ? (e) => startDrag(e, t, opts.groupKey, opts.siblings) : undefined}
      />
    );
  };

  /** Rows of a set of siblings with the drop line if dragging there. */
  const withDropLine = (groupKey: string, items: Task[], render: (t: Task) => JSX.Element) => {
    const out: JSX.Element[] = [];
    const active = drag && drag.group === groupKey && !drag.overList;
    let k = 0;
    for (const t of items) {
      if (active && t.id !== drag.id && k === drag.index) out.push(<div key="drop" className="tsk-drop-line" />);
      out.push(render(t));
      if (t.id !== drag?.id) k++;
    }
    if (active && drag.index >= k) out.push(<div key="drop" className="tsk-drop-line" />);
    return out;
  };

  const renderGroup = (g: Group) => {
    const ids = g.items.map((t) => t.id);
    return withDropLine(g.key, g.items, (t) => {
      const kids = g.flat ? [] : childrenOf(store.tasks, t.id);
      const pendingKids = kids.filter((k) => !k.completed || store.completing.has(k.id));
      const doneKids = kids.filter((k) => k.completed && !store.completing.has(k.id));
      const subKey = `sub:${t.id}`;
      return (
        <div key={t.id} className="tsk-item">
          {rowFor(t, g, { groupKey: g.key, siblings: ids })}
          {kids.length > 0 && (
            <div className="tsk-children" role="list">
              {withDropLine(subKey, pendingKids, (c) => rowFor(c, g, { sub: true, groupKey: subKey, siblings: pendingKids.map((x) => x.id) }))}
              {doneKids.map((c) => rowFor(c, { ...g, sortable: false }, { sub: true, groupKey: `${subKey}:done`, siblings: [] }))}
            </div>
          )}
        </div>
      );
    });
  };

  return (
    <div className={`tsk-board${compact ? " compact" : ""}`} ref={scrollRef}>
      <form
        className="tsk-add"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <Plus size={20} className="tsk-add-icon" aria-hidden="true" />
        <input
          ref={addRef}
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          placeholder={tr("board.addPlaceholder")}
          aria-label={tr("board.addLabel")}
          maxLength={1000}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              setTitle("");
              (e.target as HTMLInputElement).blur();
            }
          }}
        />
        {title.trim() && <span className="tsk-add-hint">Enter ↵</span>}
      </form>

      {store.error && !store.lists ? (
        <div className="empty error">{store.error}</div>
      ) : (
        <>
          {groups.map((g) =>
            g.title && !g.items.length && scope.kind === "week" ? (
              <div key={g.key} className="tsk-group empty-day">
                <div className="tsk-group-title">{g.title}</div>
              </div>
            ) : (
              (g.items.length > 0 || !g.title || scope.kind === "all") && (
                <section key={g.key} className={`tsk-group${g.tone ? ` ${g.tone}` : ""}`} aria-label={g.title ?? tr("group.pending")}>
                  {g.title && (
                    <div className="tsk-group-title">
                      {g.title}
                      {scope.kind === "all" && <span className="tsk-group-count">{g.items.length}</span>}
                    </div>
                  )}
                  <div role="list" className="tsk-rows">
                    {renderGroup(g)}
                  </div>
                </section>
              )
            ),
          )}
          {store.lists && pendingTotal === 0 && scope.kind !== "week" && (
            <div className="tsk-empty">
              <EmptyArt />
              <p>{tr(EMPTY[scope.kind])}</p>
            </div>
          )}
          {completed.length > 0 && (
            <section className="tsk-done" aria-label={tr("board.completed")}>
              <button type="button" className="tsk-done-toggle" aria-expanded={showDone} onClick={() => setShowDone((v) => !v)}>
                <ChevronDown size={18} className={showDone ? "" : "rot"} aria-hidden="true" />
                {tr("board.completedCount", { count: completed.length })}
              </button>
              {showDone && (
                <div role="list" className="tsk-rows" key={scopeKey(scope)}>
                  {completed.map((t) => rowFor(t, { key: "done", sortable: false, flat: true, items: [] }, { groupKey: "done", siblings: [] }))}
                </div>
              )}
            </section>
          )}
        </>
      )}
      {drag && (drag.x || drag.y) ? (
        <div className={`tsk-ghost${drag.overList ? " to-list" : ""}`} style={{ transform: `translate(${drag.x + 12}px, ${drag.y - 14}px)` }} aria-hidden="true">
          {drag.title}
        </div>
      ) : null}
    </div>
  );
});

function EmptyArt() {
  return (
    <svg width="120" height="96" viewBox="0 0 120 96" aria-hidden="true" className="tsk-empty-art">
      <ellipse cx="60" cy="86" rx="40" ry="5" fill="var(--surface-2)" />
      <rect x="28" y="14" width="64" height="66" rx="10" fill="var(--surface)" stroke="var(--border)" strokeWidth="2" />
      <circle cx="44" cy="34" r="6" fill="none" stroke="var(--brand)" strokeWidth="2.5" />
      <path d="M41.5 34.2l1.8 1.8 3.4-3.6" fill="none" stroke="var(--brand)" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
      <rect x="56" y="31" width="26" height="6" rx="3" fill="var(--brand-soft)" />
      <circle cx="44" cy="52" r="6" fill="none" stroke="var(--border)" strokeWidth="2.5" />
      <rect x="56" y="49" width="20" height="6" rx="3" fill="var(--surface-2)" />
      <circle cx="44" cy="68" r="6" fill="none" stroke="var(--border)" strokeWidth="2.5" />
      <rect x="56" y="65" width="16" height="6" rx="3" fill="var(--surface-2)" />
      <circle cx="96" cy="16" r="6" fill="var(--amber)" opacity="0.85" />
    </svg>
  );
}
