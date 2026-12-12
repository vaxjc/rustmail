// Room settings (owner): who hosts, waiting room, how long the chat is kept, co-hosts and blocked people.
import "./live.css";
import { useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import { api, type Room } from "../api";
import { useToast } from "../lib/toast";
import { Dialog, Spinner } from "../lib/ui";
import { meetLive, type Ban, type Cohost } from "./liveApi";
import { useT } from "./live.i18n";

const RETENTION = [0, 1, 7, 30, 90, 365];

export function RoomSettings({ code, onClose, onSaved }: { code: string; onClose: () => void; onSaved?: (r: Room) => void }) {
  const lt = useT();
  const toast = useToast();
  const [room, setRoom] = useState<Room | null>(null);
  const [cohosts, setCohosts] = useState<Cohost[]>([]);
  const [bans, setBans] = useState<Ban[]>([]);
  const [email, setEmail] = useState("");
  const [err, setErr] = useState<string | null>(null);

  const loadPeople = () =>
    meetLive
      .people(code)
      .then((r) => {
        setCohosts(r.cohosts);
        setBans(r.bans);
      })
      .catch((e) => setErr(e instanceof Error ? e.message : String(e)));

  useEffect(() => {
    api
      .room(code)
      .then((r) => setRoom(r.room))
      .catch((e) => setErr(e instanceof Error ? e.message : String(e)));
    void loadPeople();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [code]);

  const run = async (f: () => Promise<unknown>, msg = lt("settings.saved")) => {
    setErr(null);
    try {
      await f();
      toast(msg);
      return true;
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
      return false;
    }
  };
  const patch = (b: Parameters<typeof meetLive.update>[1]) =>
    run(async () => {
      const r = await meetLive.update(code, b);
      setRoom(r.room);
      onSaved?.(r.room);
    });

  const retention = room?.chat_retention_days ?? 30;
  const options = RETENTION.includes(retention) ? RETENTION : [...RETENTION, retention].sort((a, b) => a - b);

  return (
    <Dialog title={lt("settings.title")} onClose={onClose} width={520}>
      {!room ? (
        err ? <p className="form-error">{err}</p> : <Spinner />
      ) : (
        <div className="room-settings">
          <fieldset className="field">
            <legend>{lt("settings.hosts")}</legend>
            <label className="check-row">
              <input type="radio" name="hosts" checked={!!room.members_are_hosts} onChange={() => void patch({ members_are_hosts: true })} />
              <span>{lt("settings.hostsAll")}</span>
            </label>
            <label className="check-row">
              <input type="radio" name="hosts" checked={!room.members_are_hosts} onChange={() => void patch({ members_are_hosts: false })} />
              <span>{lt("settings.hostsListed")}</span>
            </label>
            <span className="muted small">{lt("settings.hostsHint")}</span>
          </fieldset>
          <label className="check-row">
            <input type="checkbox" checked={room.lobby_enabled} onChange={(e) => void patch({ lobby_enabled: e.target.checked })} />
            <span>{lt("settings.lobby")}</span>
          </label>
          <label className="field">
            <span>{lt("settings.chat")}</span>
            <select value={retention} onChange={(e) => void patch({ chat_retention_days: Number(e.target.value) })}>
              {options.map((d) => (
                <option key={d} value={d}>
                  {d === 0 ? lt("settings.chatOff") : lt("settings.days", { count: d })}
                </option>
              ))}
            </select>
          </label>
          <button
            type="button"
            className="btn text small danger-text"
            onClick={() => confirm(lt("settings.clearChatConfirm")) && void run(() => meetLive.clearChat(code), lt("settings.chatCleared"))}
          >
            {lt("settings.clearChat")}
          </button>

          <h3 className="room-settings-h">{lt("settings.cohosts")}</h3>
          {cohosts.length === 0 ? (
            <p className="muted small">{lt("settings.noCohosts")}</p>
          ) : (
            <ul className="room-settings-list">
              {cohosts.map((c) => (
                <li key={c.user_id}>
                  <span className="room-settings-name">
                    {c.name || c.email} <span className="muted small">{c.email}</span>
                  </span>
                  <button
                    type="button"
                    className="icon-btn"
                    aria-label={lt("settings.remove", { name: c.name || c.email })}
                    title={lt("settings.remove", { name: c.name || c.email })}
                    onClick={() => void run(() => meetLive.removeCohost(code, c.user_id)).then((ok) => {
                      if (ok) void loadPeople();
                    })}
                  >
                    <Trash2 size={16} />
                  </button>
                </li>
              ))}
            </ul>
          )}
          <form
            className="inline-form"
            onSubmit={(e) => {
              e.preventDefault();
              const v = email.trim();
              if (!v) return;
              void run(() => meetLive.addCohost(code, v)).then((ok) => {
                if (ok) {
                  setEmail("");
                  void loadPeople();
                }
              });
            }}
          >
            <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} placeholder={lt("settings.cohostEmail")} aria-label={lt("settings.cohostEmail")} />
            <button type="submit" className="btn outline small" disabled={!email.trim()}>
              {lt("action.add")}
            </button>
          </form>

          <h3 className="room-settings-h">{lt("settings.bans")}</h3>
          {bans.length === 0 ? (
            <p className="muted small">{lt("settings.noBans")}</p>
          ) : (
            <ul className="room-settings-list">
              {bans.map((b) => (
                <li key={b.id}>
                  <span className="room-settings-name">
                    {b.name} <span className="muted small">{b.email ?? lt("settings.guest")}</span>
                  </span>
                  <button type="button" className="btn text small" onClick={() => void run(() => meetLive.removeBan(code, b.id)).then((ok) => {
                      if (ok) void loadPeople();
                    })}>
                    {lt("settings.unblock", { name: b.name })}
                  </button>
                </li>
              ))}
            </ul>
          )}
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
        </div>
      )}
    </Dialog>
  );
}
