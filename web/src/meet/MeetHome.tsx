import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { Captions, Copy, Keyboard, Link2, Settings, Trash2, Video } from "lucide-react";
import { api, type Room } from "../api";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { AppShell } from "../shell/AppShell";
import { usePageTitle } from "../admin/common";
import { t, useT } from "./i18n";
import { useT as useTx } from "./transcripts.i18n";
import { useT as useLive } from "./live.i18n";
import { Recordings } from "./Recordings";
import { RoomSettings } from "./RoomSettings";

/** Accepts a code (abc-defg-hij) or a full link. */
function parseCode(input: string): string | null {
  const s = input.trim();
  const m = s.match(/([a-z]{3}-[a-z]{4}-[a-z]{3})/i) ?? s.match(/\/meet\/([\w-]+)/);
  if (m) return m[1].toLowerCase();
  return /^[\w-]{3,}$/.test(s) ? s.toLowerCase() : null;
}

export function MeetHome() {
  const navigate = useNavigate();
  const toast = useToast();
  const { user } = useAuth();
  const tr = useT();
  const trx = useTx();
  usePageTitle(tr("app.meet"), null);
  const [rooms, setRooms] = useState<Room[]>([]);
  const [joinCode, setJoinCode] = useState("");
  const [creating, setCreating] = useState(false);

  const load = useCallback(() => {
    api.rooms().then((r) => setRooms(r.rooms)).catch(() => {});
  }, []);
  useEffect(() => {
    load();
    const t = window.setInterval(load, 10000);
    return () => window.clearInterval(t);
  }, [load]);

  const join = (e: FormEvent) => {
    e.preventDefault();
    const c = parseCode(joinCode);
    if (!c) return toast(t("home.badCode"));
    navigate(`/meet/${c}`);
  };
  const copy = (code: string) => void navigator.clipboard.writeText(`${location.origin}/meet/${code}`).then(() => toast(t("home.linkCopied")));
  const mine = rooms.filter((r) => r.owner.email === user?.email);
  const others = rooms.filter((r) => r.owner.email !== user?.email);

  return (
    <AppShell app="meet">
      <div className="meet-home">
        <section className="meet-hero">
          <h1>{tr("home.heroTitle")}</h1>
          <p className="muted">{tr("home.heroText")}</p>
          <div className="meet-actions">
            <button type="button" className="btn primary big" onClick={() => setCreating(true)}>
              <Video size={20} /> {tr("home.newMeeting")}
            </button>
            <form className="join-form" onSubmit={join}>
              <Keyboard size={20} className="muted" />
              <input placeholder={tr("home.codePlaceholder")} value={joinCode} onChange={(e) => setJoinCode(e.target.value)} aria-label={tr("home.codeLabel")} />
              <button className="btn text" disabled={!joinCode.trim()}>
                {tr("home.join")}
              </button>
            </form>
            <Link to="/meet/transcripts" className="btn text">
              <Captions size={20} /> {trx("list.title")}
            </Link>
          </div>
        </section>

        <RoomList title={tr("home.myRooms")} rooms={mine} onCopy={copy} canDelete onDeleted={load} empty={tr("home.myRoomsEmpty")} />
        {others.length > 0 && <RoomList title={tr("home.teamRooms")} rooms={others} onCopy={copy} onDeleted={load} />}
        <Recordings />
      </div>
      {creating && (
        <NewRoomDialog
          onClose={() => setCreating(false)}
          onCreated={(r) => {
            setCreating(false);
            navigate(`/meet/${r.code}`);
          }}
        />
      )}
    </AppShell>
  );
}

function RoomList({ title, rooms, onCopy, canDelete, onDeleted, empty }: { title: string; rooms: Room[]; onCopy: (c: string) => void; canDelete?: boolean; onDeleted: () => void; empty?: string }) {
  const toast = useToast();
  const tr = useT();
  const lt = useLive();
  const [settings, setSettings] = useState<string | null>(null);
  return (
    <section className="room-list">
      {settings && <RoomSettings code={settings} onClose={() => setSettings(null)} onSaved={onDeleted} />}
      <h2>{title}</h2>
      {rooms.length === 0 && empty && <p className="muted">{empty}</p>}
      <ul>
        {rooms.map((r) => (
          <li key={r.code} className="room-card">
            <div className="room-main">
              <Link to={`/meet/${r.code}`} className="room-name">
                {r.name}
              </Link>
              <span className="muted small">
                <Link2 size={12} /> {r.code} · {r.lobby_enabled ? tr("room.withLobby") : tr("room.direct")}
                {!canDelete && ` · ${r.owner.name || r.owner.email}`}
              </span>
            </div>
            <span className={`room-stat${r.live_count ? " live" : ""}`}>{tr("room.inCall", { count: r.live_count })}</span>
            <span className={`room-stat${r.waiting_count ? " waiting" : ""}`}>{tr("room.waiting", { count: r.waiting_count })}</span>
            <IconButton label={tr("room.copyLink")} onClick={() => onCopy(r.code)}>
              <Copy size={18} />
            </IconButton>
            {canDelete && (
              <IconButton label={lt("settings.open")} onClick={() => setSettings(r.code)}>
                <Settings size={18} />
              </IconButton>
            )}
            {canDelete && (
              <IconButton
                label={tr("room.delete")}
                onClick={async () => {
                  if (!confirm(t("room.deleteConfirm", { name: r.name }))) return;
                  await api.deleteRoom(r.code).catch((e) => toast(e instanceof Error ? e.message : t("room.deleteFailed")));
                  onDeleted();
                }}
              >
                <Trash2 size={18} />
              </IconButton>
            )}
            <Link to={`/meet/${r.code}`} className="btn primary small">
              {tr("room.enter")}
            </Link>
          </li>
        ))}
      </ul>
    </section>
  );
}

function NewRoomDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (r: Room) => void }) {
  const toast = useToast();
  const tr = useT();
  const [name, setName] = useState("");
  const [lobby, setLobby] = useState(true);
  const [busy, setBusy] = useState(false);
  const create = async () => {
    setBusy(true);
    try {
      const r = await api.createRoom(name.trim() || t("new.defaultName"), lobby);
      onCreated(r.room);
    } catch (e) {
      toast(e instanceof Error ? e.message : t("new.createFailed"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={tr("home.newMeeting")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {tr("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void create()}>
            {tr("new.createAndEnter")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{tr("new.name")}</span>
        <input value={name} placeholder={tr("new.namePlaceholder")} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void create()} />
      </label>
      <label className="ef-check">
        <input type="checkbox" checked={lobby} onChange={(e) => setLobby(e.target.checked)} /> {tr("new.lobby")}
      </label>
    </Dialog>
  );
}
