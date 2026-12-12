// Several calendars: the list in the sidebar (with show/hide), and the dialogs to create, share,
// subscribe, import, and the settings (private feed, default reminders, notifications, rooms).
import { useCallback, useEffect, useMemo, useState } from "react";
import { Copy, MoreVertical, Plus, RefreshCw, Settings, Trash2, X } from "lucide-react";
import { useAuth } from "../lib/auth";
import { isEmail } from "../lib/format";
import { formatRelative } from "../lib/i18n";
import { useRealtime } from "../lib/realtime";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { calApi, type Calendar, type CalendarSettings, type Permission, type Reminder } from "./calApi";
import { DEFAULT_EVENT_COLOR, EVENT_COLORS } from "./dates";
import { RemindersField } from "./RemindersField";
import { t, useT } from "./more.i18n";
import { useT as useCalT } from "./i18n";

export type CalendarLists = { calendars: Calendar[]; shared: Calendar[]; resources: Calendar[] };
const EMPTY: CalendarLists = { calendars: [], shared: [], resources: [] };
const errText = (e: unknown) => (e instanceof Error ? e.message : t("error.generic"));

/** The calendars I can see, reloaded when they change. */
export function useCalendarLists() {
  const toast = useToast();
  const [lists, setLists] = useState<CalendarLists>(EMPTY);
  const load = useCallback(() => {
    calApi
      .calendars()
      .then(setLists)
      .catch((e) => toast(e instanceof Error ? e.message : t("cals.loadFailed")));
  }, [toast]);
  useEffect(load, [load]);
  useRealtime("calendar_changed", load);
  return { lists, reload: load };
}

const HIDDEN_KEY = "rm.calendar.hidden";
/** Calendars hidden in the view (kept on this device). */
export function useHiddenCalendars(): [Set<string>, (id: string, hidden: boolean) => void] {
  const [hidden, setHidden] = useState<Set<string>>(() => {
    try {
      const v = JSON.parse(localStorage.getItem(HIDDEN_KEY) ?? "[]");
      return new Set(Array.isArray(v) ? v.filter((x) => typeof x === "string") : []);
    } catch {
      return new Set();
    }
  });
  const toggle = (id: string, hide: boolean) =>
    setHidden((h) => {
      const n = new Set(h);
      if (hide) n.add(id);
      else n.delete(id);
      try {
        localStorage.setItem(HIDDEN_KEY, JSON.stringify([...n]));
      } catch {
        /* storage full or off */
      }
      return n;
    });
  return [hidden, toggle];
}

/** Calendars I can add events to: mine (not subscriptions) and those shared with me to edit. */
export const writableCalendars = (l: CalendarLists) => [
  ...l.calendars.filter((c) => c.kind === "personal"),
  ...l.shared.filter((c) => c.permission === "edit"),
];

type Open =
  | { kind: "new" }
  | { kind: "edit"; cal: Calendar }
  | { kind: "subscribe" }
  | { kind: "import" }
  | { kind: "settings" }
  | null;

/** The "My calendars" / "Other calendars" lists of the sidebar, with their dialogs. */
export function CalendarSidebar({ lists, reload, hidden, onToggle }: { lists: CalendarLists; reload: () => void; hidden: Set<string>; onToggle: (id: string, hidden: boolean) => void }) {
  const tr = useT();
  const [open, setOpen] = useState<Open>(null);
  const [menu, setMenu] = useState(false);
  const mine = lists.calendars.filter((c) => c.kind === "personal");
  const others = [...lists.calendars.filter((c) => c.kind === "subscription"), ...lists.shared];
  const row = (c: Calendar) => (
    <div key={c.id} className="cal-source cal-row">
      <label>
        <input type="checkbox" checked={!hidden.has(c.id)} onChange={(e) => onToggle(c.id, !e.target.checked)} style={{ accentColor: c.color }} />
        <span className="cal-row-name" title={c.owner ? tr("cal.sharedBy", { name: c.owner.name || c.owner.email }) : c.name}>
          {c.name}
        </span>
      </label>
      {!c.owner && (
        <IconButton label={tr("cals.options", { name: c.name })} className="small cal-row-more" onClick={() => setOpen({ kind: "edit", cal: c })}>
          <MoreVertical size={16} />
        </IconButton>
      )}
    </div>
  );
  return (
    <>
      {mine.map(row)}
      <div className="cal-sources-title cal-sources-sub">
        <span>{tr("cals.other")}</span>
        <span className="cal-add">
          <IconButton label={tr("cals.add")} className="small" onClick={() => setMenu((m) => !m)}>
            <Plus size={16} />
          </IconButton>
          <IconButton label={tr("cals.settings")} className="small" onClick={() => setOpen({ kind: "settings" })}>
            <Settings size={16} />
          </IconButton>
          {menu && (
            <div className="cal-add-menu" role="menu">
              {(
                [
                  ["new", "cals.new"],
                  ["subscribe", "cals.subscribe"],
                  ["import", "cals.import"],
                ] as const
              ).map(([kind, key]) => (
                <button
                  key={kind}
                  type="button"
                  role="menuitem"
                  className="menu-item"
                  onClick={() => {
                    setMenu(false);
                    setOpen({ kind });
                  }}
                >
                  {tr(key)}
                </button>
              ))}
            </div>
          )}
        </span>
      </div>
      {others.map(row)}
      {open?.kind === "new" && <CalendarDialog onClose={() => setOpen(null)} onDone={reload} />}
      {open?.kind === "edit" && <CalendarDialog cal={open.cal} onClose={() => setOpen(null)} onDone={reload} />}
      {open?.kind === "subscribe" && <SubscribeDialog onClose={() => setOpen(null)} onDone={reload} />}
      {open?.kind === "import" && <ImportDialog calendars={writableCalendars(lists)} onClose={() => setOpen(null)} />}
      {open?.kind === "settings" && <SettingsDialog resources={lists.resources} onClose={() => setOpen(null)} onRoomsChanged={reload} />}
    </>
  );
}

function ColorPicker({ value, onChange }: { value: string; onChange: (c: string) => void }) {
  const tr = useT();
  const trc = useCalT();
  return (
    <div className="swatches" role="radiogroup" aria-label={tr("cal.color")}>
      {EVENT_COLORS.map((c) => (
        <button key={c} type="button" role="radio" aria-checked={c === value} aria-label={trc("dialog.colorSwatch", { color: c })} className={`swatch${c === value ? " on" : ""}`} style={{ background: c }} onClick={() => onChange(c)} />
      ))}
    </div>
  );
}

const PERMS: Permission[] = ["freebusy", "read", "edit"];

/** Create a calendar, or change one of mine (name, color, shares; refresh/unsubscribe a subscription). */
function CalendarDialog({ cal, onClose, onDone }: { cal?: Calendar; onClose: () => void; onDone: () => void }) {
  const tr = useT();
  const trc = useCalT();
  const toast = useToast();
  const [name, setName] = useState(cal?.name ?? "");
  const [color, setColor] = useState(cal?.color ?? DEFAULT_EVENT_COLOR);
  const [shares, setShares] = useState<{ email: string; permission: Permission }[]>(cal?.shares.map((s) => ({ email: s.email, permission: s.permission })) ?? []);
  const [adding, setAdding] = useState("");
  const [busy, setBusy] = useState(false);
  const [info, setInfo] = useState(cal);
  const sub = cal?.kind === "subscription";

  const save = async () => {
    setBusy(true);
    try {
      if (cal) {
        await calApi.updateCalendar(cal.id, { name, color });
        if (!sub) await calApi.setShares(cal.id, shares);
      } else {
        const r = await calApi.createCalendar({ name, color });
        if (shares.length) await calApi.setShares(r.calendar.id, shares);
      }
      toast(t("cal.saved"));
      onDone();
      onClose();
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    if (!cal || !confirm(sub ? t("cal.unsubscribeConfirm", { name: cal.name }) : t("cal.deleteConfirm", { name: cal.name }))) return;
    try {
      await calApi.deleteCalendar(cal.id);
      toast(t("cal.deleted"));
      onDone();
      onClose();
    } catch (e) {
      toast(errText(e));
    }
  };
  const refresh = async () => {
    if (!cal) return;
    setBusy(true);
    try {
      const r = await calApi.refresh(cal.id);
      setInfo(r.calendar);
      toast(t("cal.refreshed"));
      onDone();
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const add = () => {
    const email = adding.trim().toLowerCase();
    if (!isEmail(email)) return toast(trc("dialog.badAddress", { address: email }));
    if (!shares.some((s) => s.email === email)) setShares([...shares, { email, permission: "read" }]);
    setAdding("");
  };

  return (
    <Dialog
      title={cal ? tr("cal.editTitle", { name: cal.name }) : tr("cal.newTitle")}
      onClose={onClose}
      width={500}
      footer={
        <>
          {cal && !cal.is_default && (
            <button type="button" className="btn text danger cal-dialog-delete" onClick={() => void remove()}>
              <Trash2 size={16} /> {sub ? tr("cal.unsubscribe") : tr("cal.delete")}
            </button>
          )}
          <button type="button" className="btn text" onClick={onClose}>
            {trc("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !name.trim()} onClick={() => void save()}>
            {trc("action.save")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{tr("cal.name")}</span>
        <input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} autoFocus />
      </label>
      <div className="field">
        <span>{tr("cal.color")}</span>
        <ColorPicker value={color} onChange={setColor} />
      </div>
      {cal?.is_default && <p className="muted small">{tr("cal.default")}</p>}
      {sub && info && (
        <div className="field">
          <span>{tr("cal.source")}</span>
          <div className="cal-url">{info.source_url}</div>
          <p className="muted small">
            {info.fetched_at ? tr("cal.lastSync", { when: formatRelative(info.fetched_at) }) : null} {tr("cal.readOnly")}
          </p>
          {info.fetch_error && <p className="form-error">{tr("cal.syncError", { error: info.fetch_error })}</p>}
          <div>
            <button type="button" className="btn outline small" disabled={busy} onClick={() => void refresh()}>
              <RefreshCw size={14} /> {tr("cal.refresh")}
            </button>
          </div>
        </div>
      )}
      {!sub && (
        <div className="field">
          <span>{tr("cal.share")}</span>
          <ul className="cal-shares">
            {shares.map((s) => (
              <li key={s.email}>
                <span className="cal-share-email">{s.email}</span>
                <select
                  aria-label={tr("cal.perm", { email: s.email })}
                  value={s.permission}
                  onChange={(e) => setShares(shares.map((x) => (x.email === s.email ? { ...x, permission: e.target.value as Permission } : x)))}
                >
                  {PERMS.map((p) => (
                    <option key={p} value={p}>
                      {tr(`cal.perm.${p}`)}
                    </option>
                  ))}
                </select>
                <IconButton label={tr("cal.removePerson", { email: s.email })} className="small" onClick={() => setShares(shares.filter((x) => x.email !== s.email))}>
                  <X size={16} />
                </IconButton>
              </li>
            ))}
          </ul>
          <div className="cal-share-add">
            <input
              type="email"
              placeholder={tr("cal.shareEmail")}
              aria-label={tr("cal.shareEmail")}
              value={adding}
              onChange={(e) => setAdding(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  add();
                }
              }}
            />
            <button type="button" className="btn outline small" disabled={!adding.trim()} onClick={add}>
              {tr("cal.addPerson")}
            </button>
          </div>
        </div>
      )}
    </Dialog>
  );
}

function SubscribeDialog({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const tr = useT();
  const trc = useCalT();
  const toast = useToast();
  const [url, setUrl] = useState("");
  const [name, setName] = useState("");
  const [color, setColor] = useState(EVENT_COLORS[1]);
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true);
    try {
      await calApi.subscribe(url.trim(), name.trim() || undefined, color);
      toast(t("sub.done"));
      onDone();
      onClose();
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={tr("sub.title")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {trc("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !url.trim()} onClick={() => void go()}>
            {tr("sub.ok")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{tr("sub.url")}</span>
        <input type="url" inputMode="url" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://" autoFocus />
      </label>
      <label className="field">
        <span>{tr("sub.name")}</span>
        <input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
      </label>
      <div className="field">
        <span>{tr("cal.color")}</span>
        <ColorPicker value={color} onChange={setColor} />
      </div>
      <p className="muted small">{tr("cal.readOnly")}</p>
    </Dialog>
  );
}

const MAX_IMPORT = 5 * 1024 * 1024;

function ImportDialog({ calendars, onClose }: { calendars: Calendar[]; onClose: () => void }) {
  const tr = useT();
  const trc = useCalT();
  const toast = useToast();
  const [file, setFile] = useState<File | null>(null);
  const [into, setInto] = useState(calendars.find((c) => c.is_default)?.id ?? calendars[0]?.id ?? "");
  const [busy, setBusy] = useState(false);
  const go = async () => {
    if (!file) return toast(t("imp.pick"));
    if (file.size > MAX_IMPORT) return toast(t("imp.tooBig"));
    setBusy(true);
    try {
      const r = await calApi.importIcs(await file.text(), into || undefined);
      toast(t("imp.summary", r.summary));
      onClose();
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={tr("imp.title")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {trc("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !file} onClick={() => void go()}>
            {tr("imp.ok")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{tr("imp.file")}</span>
        <input type="file" accept=".ics,text/calendar" onChange={(e) => setFile(e.target.files?.[0] ?? null)} />
      </label>
      {calendars.length > 1 && (
        <label className="field">
          <span>{tr("imp.into")}</span>
          <select className="cal-select" value={into} onChange={(e) => setInto(e.target.value)}>
            {calendars.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name}
              </option>
            ))}
          </select>
        </label>
      )}
      <p className="muted small">{tr("imp.hint")}</p>
    </Dialog>
  );
}

function SettingsDialog({ resources, onClose, onRoomsChanged }: { resources: Calendar[]; onClose: () => void; onRoomsChanged: () => void }) {
  const tr = useT();
  const trc = useCalT();
  const toast = useToast();
  const admin = !!useAuth().user?.is_admin;
  const [settings, setSettings] = useState<CalendarSettings | null>(null);
  const [defaults, setDefaults] = useState<Reminder[]>([]);
  const [perm, setPerm] = useState(() => (typeof Notification === "undefined" ? "unsupported" : Notification.permission));
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    calApi
      .settings()
      .then((s) => {
        setSettings(s);
        setDefaults(s.default_reminders);
      })
      .catch((e) => toast(errText(e)));
  }, [toast]);

  const feed = async (action: "on" | "reset" | "off") => {
    if (action === "reset" && !confirm(t("set.feedResetConfirm"))) return;
    try {
      const r = action === "off" ? await calApi.deleteFeed() : await calApi.newFeed();
      setSettings((s) => (s ? { ...s, feed_url: r.feed_url } : s));
    } catch (e) {
      toast(errText(e));
    }
  };
  const save = async () => {
    setBusy(true);
    try {
      await calApi.saveSettings(defaults);
      toast(t("set.saved"));
      onClose();
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={tr("set.title")}
      onClose={onClose}
      width={540}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {trc("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !settings} onClick={() => void save()}>
            {trc("action.save")}
          </button>
        </>
      }
    >
      <div className="field">
        <span>{tr("set.defaults")}</span>
        <div className="event-form">
          <RemindersField value={defaults} onChange={setDefaults} icon={false} />
        </div>
      </div>
      <div className="field">
        <span>{tr("set.notifications")}</span>
        {perm === "granted" ? (
          <p className="muted small">{tr("set.notificationsOn")}</p>
        ) : perm === "denied" ? (
          <p className="muted small">{tr("set.notificationsBlocked")}</p>
        ) : perm === "default" ? (
          <div>
            <button type="button" className="btn outline small" onClick={() => void Notification.requestPermission().then(setPerm)}>
              {tr("set.enableNotifications")}
            </button>
          </div>
        ) : null}
      </div>
      <div className="field">
        <span>{tr("set.feed")}</span>
        <p className="muted small cal-hint">{tr("set.feedHint")}</p>
        {settings?.feed_url ? (
          <>
            <div className="cal-feed">
              <input readOnly value={settings.feed_url} aria-label={tr("set.feed")} onFocus={(e) => e.target.select()} />
              <IconButton label={tr("set.copy")} onClick={() => void navigator.clipboard.writeText(settings.feed_url!).then(() => toast(t("set.copied")))}>
                <Copy size={16} />
              </IconButton>
            </div>
            <div className="cal-feed-actions">
              <button type="button" className="btn outline small" onClick={() => void feed("reset")}>
                {tr("set.feedReset")}
              </button>
              <button type="button" className="btn text small" onClick={() => void feed("off")}>
                {tr("set.feedOff")}
              </button>
            </div>
          </>
        ) : (
          <div>
            <button type="button" className="btn outline small" disabled={!settings} onClick={() => void feed("on")}>
              {tr("set.feedOn")}
            </button>
          </div>
        )}
      </div>
      {admin && <RoomsAdmin resources={resources} onChanged={onRoomsChanged} />}
    </Dialog>
  );
}

/** Rooms and equipment of the organization (administrators). */
function RoomsAdmin({ resources, onChanged }: { resources: Calendar[]; onChanged: () => void }) {
  const tr = useT();
  const toast = useToast();
  const [name, setName] = useState("");
  const [type, setType] = useState<"room" | "equipment">("room");
  const [capacity, setCapacity] = useState("");
  const add = async () => {
    try {
      await calApi.createResource({ name: name.trim(), resource_type: type, capacity: capacity ? Number(capacity) : undefined });
      setName("");
      setCapacity("");
      onChanged();
    } catch (e) {
      toast(errText(e));
    }
  };
  const remove = async (c: Calendar) => {
    if (!confirm(t("set.removeRoomConfirm", { name: c.name }))) return;
    try {
      await calApi.deleteResource(c.id);
      onChanged();
    } catch (e) {
      toast(errText(e));
    }
  };
  return (
    <div className="field">
      <span>{tr("cals.rooms")}</span>
      <p className="muted small cal-hint">{tr("set.roomsHint")}</p>
      {resources.length === 0 ? (
        <p className="muted small">{tr("set.noRooms")}</p>
      ) : (
        <ul className="cal-rooms">
          {resources.map((c) => (
            <li key={c.id}>
              <span>
                {c.name} <span className="muted small">· {c.resource_type === "equipment" ? tr("set.equipment") : tr("set.room")}
                  {c.capacity ? ` · ${c.capacity}` : ""} · {c.resource_email}</span>
              </span>
              <IconButton label={tr("set.removeRoom", { name: c.name })} className="small" onClick={() => void remove(c)}>
                <Trash2 size={16} />
              </IconButton>
            </li>
          ))}
        </ul>
      )}
      <div className="cal-room-add">
        <input placeholder={tr("set.roomName")} aria-label={tr("set.roomName")} value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
        <select aria-label={tr("set.roomType")} value={type} onChange={(e) => setType(e.target.value as "room" | "equipment")}>
          <option value="room">{tr("set.room")}</option>
          <option value="equipment">{tr("set.equipment")}</option>
        </select>
        <input type="number" min={1} className="num" placeholder={tr("set.capacity")} aria-label={tr("set.capacity")} value={capacity} onChange={(e) => setCapacity(e.target.value)} />
        <button type="button" className="btn outline small" disabled={!name.trim()} onClick={() => void add()}>
          {tr("set.addRoom")}
        </button>
      </div>
    </div>
  );
}

/** Calendar color by id, to paint events that have none of their own. */
export function useCalendarColors(lists: CalendarLists) {
  return useMemo(() => {
    const m = new Map<string, string>();
    for (const c of [...lists.calendars, ...lists.shared, ...lists.resources]) m.set(c.id, c.color);
    return m;
  }, [lists]);
}
