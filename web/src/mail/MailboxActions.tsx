// Mailbox management actions in the list and in the conversation: snooze, move to label,
// label, "More" (important, mute, filter messages like this, block).
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import {
  AlarmClock, AlarmClockOff, Ban, BellOff, Bell, Bookmark, BookmarkX, Check, Filter, FolderInput, Layers, MoreVertical, Tag, UserPlus,
} from "lucide-react";
import type { Label } from "../api";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { flattenTree, labelTree, mbox } from "./settings/mailboxApi";
import { intlLocale } from "../lib/i18n";
import { t as tGlobal, useT, type MailKey } from "./i18n";
import { CategoryDialog } from "./features/CategoryDialog";
import { ContactDialog } from "./features/ContactDialog";
import { useT as useFeaturesT } from "./features/features.i18n";

/** Closes on a click outside or with Escape. */
function useDismiss(open: boolean, close: () => void) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent | TouchEvent) => {
      if (!ref.current?.contains(e.target as Node)) close();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("touchstart", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("touchstart", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open, close]);
  return ref;
}

/** Button with a dropdown menu (on mobile, a bottom sheet). Up/down arrows to move. */
export function MenuButton({
  label,
  icon,
  children,
  align = "right",
}: {
  label: string;
  icon: ReactNode;
  children: (close: () => void) => ReactNode;
  align?: "left" | "right";
}) {
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  const ref = useDismiss(open, close);
  const menuId = useId();
  useEffect(() => {
    if (open) ref.current?.querySelector<HTMLElement>(".mset-menu [role^=menuitem], .mset-menu input")?.focus();
  }, [open, ref]);
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const items = [...(ref.current?.querySelectorAll<HTMLElement>(".mset-menu [role^=menuitem]") ?? [])];
    if (!items.length) return;
    e.preventDefault();
    const i = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
    items[next].focus();
  };
  return (
    <div className="popover-anchor" ref={ref} onKeyDown={onKeyDown}>
      <button
        type="button"
        className={`icon-btn${open ? " active" : ""}`}
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((o) => !o)}
      >
        {icon}
      </button>
      {open && (
        <>
          <div className="mset-sheet-backdrop" aria-hidden="true" onClick={close} />
          <div id={menuId} className={`mset-menu ${align}`} role="menu" aria-label={label}>
            {children(close)}
          </div>
        </>
      )}
    </div>
  );
}

export function MenuItem({ icon, children, onClick, checked }: { icon?: ReactNode; children: ReactNode; onClick: () => void; checked?: boolean }) {
  return (
    <button
      type="button"
      role={checked === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={checked}
      className="mset-menu-item"
      onClick={onClick}
    >
      <span className="mset-menu-icon" aria-hidden="true">
        {checked !== undefined ? checked ? <Check size={16} /> : null : icon}
      </span>
      <span className="mset-menu-text">{children}</span>
    </button>
  );
}

// ---------- Snooze ----------

function at(d: Date, h: number) {
  const x = new Date(d);
  x.setHours(h, 0, 0, 0);
  return x;
}

/** Suggestions as in typical webmail: later today, tomorrow, this weekend, next week. */
/** `labelKey` is translated when rendering. */
export function snoozePresets(now = new Date()): { labelKey: MailKey; when: Date }[] {
  const out: { labelKey: MailKey; when: Date }[] = [];
  const later = at(now, 18);
  if (later.getTime() - now.getTime() > 60 * 60 * 1000) out.push({ labelKey: "snooze.laterToday", when: later });
  const tomorrow = at(new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1), 8);
  out.push({ labelKey: "snooze.tomorrow", when: tomorrow });
  const day = now.getDay(); // 0 = Sunday
  if (day !== 6 && day !== 0) {
    const sat = new Date(now.getFullYear(), now.getMonth(), now.getDate() + (6 - day));
    out.push({ labelKey: "snooze.weekend", when: at(sat, 8) });
  }
  const mon = new Date(now.getFullYear(), now.getMonth(), now.getDate() + (((8 - day) % 7) || 7));
  out.push({ labelKey: "snooze.nextWeek", when: at(mon, 8) });
  return out;
}

const whenFmt = (d: Date) =>
  d.toLocaleString(intlLocale(), { weekday: "short", day: "numeric", month: "short", hour: "numeric", minute: "2-digit" });

function localInput(d: Date) {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function SnoozeDialog({ onPick, onClose }: { onPick: (unix: number) => void; onClose: () => void }) {
  const t = useT();
  const presets = useMemo(() => snoozePresets(), []);
  const [custom, setCustom] = useState(false);
  const [value, setValue] = useState(() => localInput(presets[0].when));
  const [err, setErr] = useState<string | null>(null);
  const pickCustom = () => {
    const d = new Date(value);
    if (Number.isNaN(d.getTime())) return setErr(t("snooze.errDate"));
    if (d.getTime() < Date.now() + 60 * 1000) return setErr(t("snooze.errPast"));
    onPick(Math.floor(d.getTime() / 1000));
  };
  return (
    <Dialog
      title={custom ? t("snooze.pickTitle") : t("snooze.title")}
      onClose={onClose}
      width={400}
      footer={
        custom ? (
          <>
            <button type="button" className="btn text" onClick={() => setCustom(false)}>
              {t("action.back")}
            </button>
            <button type="button" className="btn primary" onClick={pickCustom}>
              {t("snooze.button")}
            </button>
          </>
        ) : undefined
      }
    >
      {custom ? (
        <>
          <label className="field">
            <span>{t("snooze.dateTime")}</span>
            <input type="datetime-local" value={value} min={localInput(new Date())} onChange={(e) => setValue(e.target.value)} />
          </label>
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
        </>
      ) : (
        <div className="mset-snooze-list" role="list">
          {presets.map((p) => (
            <button key={p.labelKey} type="button" role="listitem" className="mset-snooze-opt" onClick={() => onPick(Math.floor(p.when.getTime() / 1000))}>
              <span>{t(p.labelKey)}</span>
              <span className="muted small">{whenFmt(p.when)}</span>
            </button>
          ))}
          <button type="button" role="listitem" className="mset-snooze-opt" onClick={() => setCustom(true)}>
            <span>{t("snooze.pickTitle")}</span>
            <AlarmClock size={16} aria-hidden="true" />
          </button>
        </div>
      )}
    </Dialog>
  );
}

/** "Snooze" button that opens the dialog and applies the action. */
export function SnoozeButton({ threadIds, onDone }: { threadIds: string[]; onDone: () => void }) {
  const [open, setOpen] = useState(false);
  const toast = useToast();
  const t = useT();
  return (
    <>
      <IconButton label={t("snooze.button")} onClick={() => setOpen(true)}>
        <AlarmClock size={18} />
      </IconButton>
      {open && (
        <SnoozeDialog
          onClose={() => setOpen(false)}
          onPick={async (until) => {
            setOpen(false);
            try {
              await mbox.threadState(threadIds, "snooze", { until });
              toast(tGlobal("snooze.done", { when: whenFmt(new Date(until * 1000)) }), {
                label: tGlobal("toast.undo"),
                run: () => void mbox.threadState(threadIds, "unsnooze").then(onDone),
              });
            } catch (e) {
              toast(e instanceof Error ? e.message : tGlobal("snooze.failed"));
            }
            onDone();
          }}
        />
      )}
    </>
  );
}

// ---------- Labels: label and move to ----------

function LabelPicker({
  labels,
  checked,
  onPick,
  close,
}: {
  labels: Label[];
  checked?: (id: string) => boolean;
  onPick: (l: Label) => void;
  close: () => void;
}) {
  const t = useT();
  const [q, setQ] = useState("");
  const nodes = flattenTree(labelTree(labels)).filter((n) => n.label.name.toLowerCase().includes(q.trim().toLowerCase()));
  const navigate = useNavigate();
  return (
    <>
      {labels.length > 6 && (
        <div className="mset-menu-search">
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("labels.search")} aria-label={t("labels.search")} />
        </div>
      )}
      <div className="mset-menu-scroll">
        {nodes.map((n) => (
          <button
            key={n.label.id}
            type="button"
            role={checked ? "menuitemcheckbox" : "menuitem"}
            aria-checked={checked ? checked(n.label.id) : undefined}
            className="mset-menu-item"
            style={{ paddingLeft: 12 + (q ? 0 : n.depth * 16) }}
            onClick={() => {
              onPick(n.label);
              close();
            }}
          >
            <span className="mset-menu-icon" aria-hidden="true">
              {checked ? checked(n.label.id) ? <Check size={16} /> : null : <Tag size={16} color={n.label.color ?? undefined} />}
            </span>
            <span className="mset-menu-text">{q ? n.label.name : n.leaf}</span>
          </button>
        ))}
        {nodes.length === 0 && <div className="mset-menu-empty muted small">{q ? t("labels.noMatch") : t("labels.none")}</div>}
      </div>
      <div className="mset-menu-sep" />
      <MenuItem
        icon={<Tag size={16} />}
        onClick={() => {
          close();
          navigate("/mail/settings/etiquetas?nueva=1");
        }}
      >
        {t("labels.manage")}
      </MenuItem>
    </>
  );
}

/** Label: ticks/unticks labels on the conversations (reuses add_label / remove_label). */
export function LabelButton({
  labels,
  applied,
  onToggle,
}: {
  labels: Label[];
  /** Do all the conversations have this label? */
  applied: (id: string) => boolean;
  onToggle: (labelId: string, add: boolean) => void;
}) {
  const t = useT();
  return (
    <MenuButton label={t("labels.apply")} icon={<Tag size={18} />}>
      {(close) => (
        <>
          <div className="mset-menu-title">{t("labels.applyAs")}</div>
          <LabelPicker labels={labels} checked={applied} onPick={(l) => onToggle(l.id, !applied(l.id))} close={close} />
        </>
      )}
    </MenuButton>
  );
}

/** Move to: adds the label and removes from Inbox. */
export function MoveToButton({ labels, threadIds, onDone }: { labels: Label[]; threadIds: string[]; onDone: () => void }) {
  const toast = useToast();
  const t = useT();
  return (
    <MenuButton label={t("move.button")} icon={<FolderInput size={18} />}>
      {(close) => (
        <>
          <div className="mset-menu-title">{t("move.title")}</div>
          <LabelPicker
            labels={labels}
            close={close}
            onPick={async (l) => {
              try {
                await mbox.threadState(threadIds, "move_to", { label_id: l.id });
                toast(tGlobal("move.done", { name: l.name }));
              } catch (e) {
                toast(e instanceof Error ? e.message : tGlobal("move.failed"));
              }
              onDone();
            }}
          />
        </>
      )}
    </MenuButton>
  );
}

// ---------- More: important, mute, filter, block ----------

export function MoreButton({
  threadIds,
  important,
  muted,
  snoozed,
  sender,
  onDone,
}: {
  threadIds: string[];
  important: boolean;
  muted: boolean;
  snoozed?: boolean;
  /** Sender (not me) for "Filter messages like this" and "Block". */
  sender?: { email: string; name?: string | null } | null;
  onDone: () => void;
}) {
  const toast = useToast();
  const navigate = useNavigate();
  const t = useT();
  const ft = useFeaturesT();
  const [blocking, setBlocking] = useState(false);
  const [categorizing, setCategorizing] = useState(false);
  const [saving, setSaving] = useState(false);
  const run = async (action: Parameters<typeof mbox.threadState>[1], msg: string) => {
    try {
      await mbox.threadState(threadIds, action);
      toast(msg);
    } catch (e) {
      toast(e instanceof Error ? e.message : tGlobal("toast.actionFailed"));
    }
    onDone();
  };
  return (
    <>
      <MenuButton label={t("more.label")} icon={<MoreVertical size={18} />}>
        {(close) => (
          <>
            <MenuItem
              icon={important ? <BookmarkX size={16} /> : <Bookmark size={16} />}
              onClick={() => {
                close();
                void run(important ? "unimportant" : "important", important ? t("more.markedNotImportant") : t("more.markedImportant"));
              }}
            >
              {important ? t("more.markNotImportant") : t("more.markImportant")}
            </MenuItem>
            <MenuItem
              icon={muted ? <Bell size={16} /> : <BellOff size={16} />}
              onClick={() => {
                close();
                void run(muted ? "unmute" : "mute", muted ? t("more.unmuted") : t("more.muted"));
              }}
            >
              {muted ? t("more.unmute") : t("more.mute")}
            </MenuItem>
            <MenuItem
              icon={<Layers size={16} />}
              onClick={() => {
                close();
                setCategorizing(true);
              }}
            >
              {ft("category.menu")}
            </MenuItem>
            {snoozed && (
              <MenuItem
                icon={<AlarmClockOff size={16} />}
                onClick={() => {
                  close();
                  void run("unsnooze", t("more.unsnoozed"));
                }}
              >
                {t("more.unsnooze")}
              </MenuItem>
            )}
            {sender && (
              <>
                <div className="mset-menu-sep" />
                <MenuItem
                  icon={<Filter size={16} />}
                  onClick={() => {
                    close();
                    navigate(`/mail/settings/filtros?from=${encodeURIComponent(sender.email)}`);
                  }}
                >
                  {t("more.filterLike")}
                </MenuItem>
                <MenuItem
                  icon={<UserPlus size={16} />}
                  onClick={() => {
                    close();
                    setSaving(true);
                  }}
                >
                  {ft("contacts.saveSender")}
                </MenuItem>
                <MenuItem
                  icon={<Ban size={16} />}
                  onClick={() => {
                    close();
                    setBlocking(true);
                  }}
                >
                  {t("more.block", { name: sender.name || sender.email })}
                </MenuItem>
              </>
            )}
          </>
        )}
      </MenuButton>
      {categorizing && (
        <CategoryDialog
          threadIds={threadIds}
          onClose={() => setCategorizing(false)}
          onDone={() => {
            setCategorizing(false);
            onDone();
          }}
        />
      )}
      {saving && sender && (
        <ContactDialog
          initial={{ name: sender.name ?? "", emails: [sender.email] }}
          onClose={() => setSaving(false)}
          onSaved={() => {
            setSaving(false);
            toast(ft("contacts.created"));
          }}
        />
      )}
      {blocking && sender && (
        <BlockDialog
          address={sender.email}
          name={sender.name}
          onClose={() => setBlocking(false)}
          onBlocked={(moved) => {
            setBlocking(false);
            toast(moved ? t("block.doneMoved", { count: moved }) : t("block.doneNone"));
            onDone();
          }}
        />
      )}
    </>
  );
}

export function BlockDialog({
  address,
  name,
  onClose,
  onBlocked,
}: {
  address: string;
  name?: string | null;
  onClose: () => void;
  onBlocked: (moved: number) => void;
}) {
  const t = useT();
  const [move, setMove] = useState(true);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const go = async () => {
    setBusy(true);
    setErr(null);
    try {
      const r = await mbox.block(address, move);
      onBlocked(r.moved);
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("block.failed"));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("block.title")}
      onClose={onClose}
      width={440}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary adm-danger" disabled={busy} onClick={() => void go()}>
            {busy ? t("block.blocking") : t("block.button")}
          </button>
        </>
      }
    >
      <p className="mset-dialog-text">
        {t.rich("block.text", { who: name ? `${name} <${address}>` : address, b: (chunk) => <strong>{chunk}</strong> })}
      </p>
      <label className="mset-check">
        <input type="checkbox" checked={move} onChange={(e) => setMove(e.target.checked)} />
        <span>{t("block.moveExisting")}</span>
      </label>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </Dialog>
  );
}
