import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ArrowRightLeft, Ban, Check, DoorOpen, EyeOff, Megaphone, Mic, MicOff, MoreVertical, Pencil, Plus, Send, ShieldCheck, ShieldOff, UserX, Video, VideoOff, X, Captions } from "lucide-react";
import { api, type Room } from "../api";
import { waited } from "../lib/format";
import { Avatar, IconButton } from "../lib/ui";
import type { Meeting, Participant } from "./useMeeting";
import { formatTime } from "../lib/i18n";
import { t as translate, useT } from "./i18n";
import { useT as useTx } from "./transcripts.i18n";
import { useT as useLive } from "./live.i18n";

function useNow(ms: number) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), ms);
    return () => window.clearInterval(t);
  }, [ms]);
  return now;
}

/**
 * Floating menu anchored to the button that opens it. Rendered in <body> with fixed position because the side
 * panel has its own scroll and would clip it. Closes on a click outside or with Escape.
 */
function Floating({ onClose, children, label }: { onClose: () => void; children: ReactNode; label: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const marker = useRef<HTMLSpanElement>(null);
  const [pos, setPos] = useState<{ top: number; right: number; maxHeight: number } | null>(null);
  useLayoutEffect(() => {
    const r = marker.current?.parentElement?.getBoundingClientRect();
    if (!r) return;
    const below = window.innerHeight - r.bottom - 12;
    // If it doesn't fit below, it opens upwards.
    const top = below >= 220 ? r.bottom + 4 : Math.max(8, r.top - Math.min(360, r.top - 16));
    setPos({ top, right: Math.max(8, window.innerWidth - r.right), maxHeight: below >= 220 ? Math.min(360, below) : Math.min(360, r.top - 16) });
  }, []);
  useEffect(() => {
    const onDown = (e: Event) => !ref.current?.contains(e.target as Node) && onClose();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    const t = window.setTimeout(() => {
      document.addEventListener("pointerdown", onDown);
      document.addEventListener("keydown", onKey);
    }, 0);
    return () => {
      window.clearTimeout(t);
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose]);
  const menu = pos && (
    <div
      className="popover menu floating-menu"
      ref={ref}
      role="menu"
      aria-label={label}
      style={{ position: "fixed", top: pos.top, right: pos.right, left: "auto", zIndex: 1000, maxHeight: pos.maxHeight }}
    >
      {children}
    </div>
  );
  return (
    <>
      <span ref={marker} hidden />
      {menu && createPortal(menu, document.body)}
    </>
  );
}

/** "Transfer to another meeting" menu: rooms across the organization with their occupancy. */
function MoveMenu({ current, onPick, onClose }: { current: string; onPick: (code: string) => void; onClose: () => void }) {
  const tr = useT();
  const [rooms, setRooms] = useState<Room[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    api
      .rooms()
      .then((r) => setRooms(r.rooms.filter((x) => x.code !== current)))
      .catch((e) => setErr(e instanceof Error ? e.message : translate("move.loadFailed")));
  }, [current]);
  return (
    <Floating onClose={onClose} label={tr("move.title")}>
      <div className="menu-title">{tr("move.title")}</div>
      {err && <div className="form-error small">{err}</div>}
      {!rooms && !err && <div className="muted small menu-item">{tr("state.loading")}</div>}
      {rooms?.length === 0 && <div className="muted small menu-item">{tr("move.none")}</div>}
      {rooms?.map((r) => (
        <button key={r.code} type="button" role="menuitem" className="menu-item room-item" onClick={() => onPick(r.code)}>
          <span>
            <strong>{r.name}</strong>
            <span className="muted small"> · {r.owner.name || r.owner.email}</span>
          </span>
          <span className="muted small">
            {tr("move.stats", { live: r.live_count, waiting: r.waiting_count })}
          </span>
        </button>
      ))}
    </Floating>
  );
}

/** Breakout room menu for a person: take them along (the host goes too) or send them alone. */
function BreakoutMenu({ m, person, onClose }: { m: Meeting; person: Participant; onClose: () => void }) {
  const tr = useT();
  const here = person.breakout ?? null;
  const targets: { id: string | null; name: string }[] = [{ id: null, name: tr("breakout.mainRoom") }, ...m.breakouts.map((b) => ({ id: b.id, name: b.name }))].filter(
    (t) => t.id !== here,
  );
  const done = (f: () => void) => () => {
    f();
    onClose();
  };
  return (
    <Floating onClose={onClose} label={tr("breakout.menuFor", { name: person.name })}>
      <button type="button" role="menuitem" className="menu-item strong-item" onClick={done(() => m.createBreakout(tr("breakout.privateName", { name: person.name }), person.id))}>
        <DoorOpen size={16} /> {tr("breakout.takePrivate")}
      </button>
      {targets.length > 0 && <div className="menu-title">{tr("breakout.goTogether")}</div>}
      {targets.map((t) => (
        <button key={`w-${t.id}`} type="button" role="menuitem" className="menu-item" onClick={done(() => m.assign(person.id, t.id, true))}>
          {t.name}
        </button>
      ))}
      {targets.length > 0 && <div className="menu-title">{tr("breakout.sendAlone")}</div>}
      {targets.map((t) => (
        <button key={`s-${t.id}`} type="button" role="menuitem" className="menu-item" onClick={done(() => m.assign(person.id, t.id, false))}>
          {t.name}
        </button>
      ))}
    </Floating>
  );
}

/** A host's actions on a person: mute, co-host (owner only), remove, remove and block. */
function PersonMenu({ m, person, onClose }: { m: Meeting; person: Participant; onClose: () => void }) {
  const tr = useT();
  const lt = useLive();
  const done = (f: () => void) => () => {
    f();
    onClose();
  };
  const cohost = person.role === "host";
  return (
    <Floating onClose={onClose} label={person.name}>
      {person.mic && (
        <button type="button" role="menuitem" className="menu-item" onClick={done(() => m.mute(person.id))}>
          <MicOff size={16} /> {lt("person.mute", { name: person.name })}
        </button>
      )}
      {m.isOwner && person.signed_in && !person.owner && (
        <button type="button" role="menuitem" className="menu-item" onClick={done(() => m.setCohost(person.id, !cohost))}>
          {cohost ? <ShieldOff size={16} /> : <ShieldCheck size={16} />} {cohost ? lt("person.removeCohost", { name: person.name }) : lt("person.makeCohost", { name: person.name })}
        </button>
      )}
      {!person.owner && (
        <>
          <button type="button" role="menuitem" className="menu-item danger-text" onClick={done(() => confirm(tr("person.kickConfirm", { name: person.name })) && m.kick(person.id))}>
            <UserX size={16} /> {tr("person.kick", { name: person.name })}
          </button>
          <button type="button" role="menuitem" className="menu-item danger-text" onClick={done(() => confirm(lt("person.kickBlockConfirm", { name: person.name })) && m.kick(person.id, true))}>
            <Ban size={16} /> {lt("person.kickBlock", { name: person.name })}
          </button>
        </>
      )}
    </Floating>
  );
}

function roleLabel(p: Participant, tr: ReturnType<typeof useT>, lt: ReturnType<typeof useLive>): string {
  if (p.owner) return lt("person.owner");
  if (p.role === "host") return tr("person.host");
  if (p.role === "member") return lt("person.member");
  return tr("person.guest");
}

function PersonRow({ m, p, menu, setMenu }: { m: Meeting; p: Participant; menu: string | null; setMenu: (v: string | null) => void }) {
  const tr = useT();
  const trx = useTx();
  const lt = useLive();
  const isHost = m.role === "host";
  const self = p.id === m.selfId;
  const notRecorded = !!m.recording && p.in_recording !== true;
  return (
    <li className="person">
      <Avatar name={p.name} src={p.avatar_url ?? null} size={32} />
      <div className="person-info">
        <span className="person-name">
          {p.name}
          {self && tr("person.you")}
        </span>
        <span className="muted small">{roleLabel(p, tr, lt)}</span>
      </div>
      <div className="person-actions">
        <span className="media-icons">
          {p.rec && <Captions size={16} aria-label={trx("person.rec")} className="rec-icon" />}
          {notRecorded && <EyeOff size={16} aria-label={lt("person.notRecorded")} className="muted" />}
          {p.mic ? <Mic size={16} aria-label={tr("person.micOn")} /> : <MicOff size={16} aria-label={tr("person.micOff")} className="muted" />}
          {p.cam ? <Video size={16} aria-label={tr("person.camOn")} /> : <VideoOff size={16} aria-label={tr("person.camOff")} className="muted" />}
        </span>
        {isHost && !self && (
          <>
            <div className="popover-anchor">
              <IconButton label={tr("breakout.menuFor", { name: p.name })} onClick={() => setMenu(menu === `b:${p.id}` ? null : `b:${p.id}`)} active={menu === `b:${p.id}`}>
                <DoorOpen size={16} />
              </IconButton>
              {menu === `b:${p.id}` && <BreakoutMenu m={m} person={p} onClose={() => setMenu(null)} />}
            </div>
            <div className="popover-anchor">
              <IconButton label={tr("person.moveTo", { name: p.name })} onClick={() => setMenu(menu === `m:${p.id}` ? null : `m:${p.id}`)} active={menu === `m:${p.id}`}>
                <ArrowRightLeft size={16} />
              </IconButton>
              {menu === `m:${p.id}` && (
                <MoveMenu
                  current={m.code}
                  onClose={() => setMenu(null)}
                  onPick={(code) => {
                    m.move(p.id, code);
                    setMenu(null);
                  }}
                />
              )}
            </div>
            <div className="popover-anchor">
              <IconButton label={p.name} onClick={() => setMenu(menu === `p:${p.id}` ? null : `p:${p.id}`)} active={menu === `p:${p.id}`}>
                <MoreVertical size={16} />
              </IconButton>
              {menu === `p:${p.id}` && <PersonMenu m={m} person={p} onClose={() => setMenu(null)} />}
            </div>
          </>
        )}
      </div>
    </li>
  );
}

function NewBreakout({ m }: { m: Meeting }) {
  const tr = useT();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  if (!open)
    return (
      <button type="button" className="btn outline small" onClick={() => setOpen(true)}>
        <Plus size={16} /> {tr("breakout.create")}
      </button>
    );
  return (
    <form
      className="inline-form"
      onSubmit={(e) => {
        e.preventDefault();
        m.createBreakout(name.trim());
        setName("");
        setOpen(false);
      }}
    >
      <input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder={tr("breakout.defaultName", { n: m.breakouts.length + 1 })} aria-label={tr("breakout.nameLabel")} maxLength={60} />
      <button type="submit" className="btn primary small">
        {tr("action.create")}
      </button>
      <IconButton label={tr("action.cancel")} onClick={() => setOpen(false)}>
        <X size={16} />
      </IconButton>
    </form>
  );
}

export function ParticipantsPanel({ m, onClose }: { m: Meeting; onClose: () => void }) {
  const tr = useT();
  const lt = useLive();
  const now = useNow(1000);
  const [menu, setMenu] = useState<string | null>(null);
  const isHost = m.role === "host";
  // Hosts see everyone in every breakout room; guests, only their own space.
  const everyone = isHost && m.roster.length ? m.roster : m.participants;
  const spaces: { id: string | null; name: string; people: Participant[] }[] = isHost
    ? [{ id: null, name: tr("breakout.mainRoom"), people: [] as Participant[] }, ...m.breakouts.map((b) => ({ id: b.id as string | null, name: b.name, people: [] as Participant[] }))]
    : [{ id: m.space.breakout, name: m.space.name ?? tr("people.inCall"), people: [] }];
  for (const p of everyone) {
    const s = isHost ? spaces.find((x) => x.id === (p.breakout ?? null)) : spaces[0];
    (s ?? spaces[0]).people.push(p);
  }
  return (
    <aside className="side-panel" aria-label={tr("people.title")}>
      <div className="side-head">
        <h2>{tr("people.title")}</h2>
        <IconButton label={tr("action.close")} onClick={onClose}>
          <X size={18} />
        </IconButton>
      </div>
      <div className="side-scroll">
        {isHost && m.lobby.length > 0 && (
          <section className="lobby-section">
            <div className="section-head">
              <span>{tr("people.lobby", { count: m.lobby.length })}</span>
              {m.lobby.length > 1 && (
                <button type="button" className="btn text small" onClick={m.admitAll}>
                  {tr("people.admitAll")}
                </button>
              )}
            </div>
            <ul className="people">
              {[...m.lobby].sort((a, b) => a.since - b.since).map((w) => (
                <li key={w.id} className="person waiting">
                  <Avatar name={w.name} size={32} />
                  <div className="person-info">
                    <span className="person-name">{w.name}</span>
                    <span className="muted small">{tr("people.waitingFor", { time: waited(w.since, now) })}</span>
                  </div>
                  <div className="person-actions">
                    <IconButton label={tr("people.admit", { name: w.name })} onClick={() => m.admit(w.id)} className="ok">
                      <Check size={18} />
                    </IconButton>
                    <IconButton label={tr("people.deny", { name: w.name })} onClick={() => m.deny(w.id)} className="danger">
                      <X size={18} />
                    </IconButton>
                    <IconButton label={lt("people.block", { name: w.name })} onClick={() => confirm(lt("people.blockConfirm", { name: w.name })) && m.deny(w.id, true)} className="danger">
                      <Ban size={18} />
                    </IconButton>
                    <div className="popover-anchor">
                      <IconButton label={tr("person.moveTo", { name: w.name })} onClick={() => setMenu(menu === `m:${w.id}` ? null : `m:${w.id}`)} active={menu === `m:${w.id}`}>
                        <ArrowRightLeft size={18} />
                      </IconButton>
                      {menu === `m:${w.id}` && (
                        <MoveMenu
                          current={m.code}
                          onClose={() => setMenu(null)}
                          onPick={(code) => {
                            m.move(w.id, code);
                            setMenu(null);
                          }}
                        />
                      )}
                    </div>
                  </div>
                </li>
              ))}
            </ul>
          </section>
        )}
        {isHost && (
          <div className="breakout-tools">
            <NewBreakout m={m} />
            {m.breakouts.length > 0 && (
              <button type="button" className="btn text small danger-text" onClick={() => confirm(tr("people.closeAllConfirm")) && m.closeAllBreakouts()}>
                {tr("people.closeAll")}
              </button>
            )}
          </div>
        )}
        {spaces.map((s) => {
          const mine = s.id === m.space.breakout;
          return (
            <section key={s.id ?? "main"} className={`space-section${mine ? " mine" : ""}`}>
              <div className="section-head">
                <span>
                  {s.name} ({s.people.length}){mine && isHost && <span className="here-chip">{tr("people.youAreHere")}</span>}
                </span>
                {isHost && (
                  <span className="space-actions">
                    {!mine && (
                      <button type="button" className="btn text small" onClick={() => m.go(s.id)}>
                        {tr("people.joinSpace")}
                      </button>
                    )}
                    {s.id && (
                      <IconButton
                        label={lt("breakout.rename", { name: s.name })}
                        onClick={() => {
                          const name = window.prompt(lt("breakout.renameLabel"), s.name)?.trim();
                          if (name && name !== s.name) m.renameBreakout(s.id!, name);
                        }}
                      >
                        <Pencil size={16} />
                      </IconButton>
                    )}
                    {s.id && (
                      <IconButton
                        label={tr("people.closeSpace", { name: s.name })}
                        onClick={() => (s.people.length === 0 || confirm(tr("people.closeSpaceConfirm", { name: s.name }))) && m.closeBreakout(s.id!)}
                      >
                        <X size={16} />
                      </IconButton>
                    )}
                  </span>
                )}
              </div>
              {s.people.length === 0 ? (
                <p className="muted small empty-space">{tr("people.nobody")}</p>
              ) : (
                <ul className="people">
                  {s.people.map((p) => (
                    <PersonRow key={p.id} m={m} p={p} menu={menu} setMenu={setMenu} />
                  ))}
                </ul>
              )}
            </section>
          );
        })}
      </div>
    </aside>
  );
}

export function ChatPanel({ m, onClose }: { m: Meeting; onClose: () => void }) {
  const tr = useT();
  const lt = useLive();
  const [text, setText] = useState("");
  const [asAnnounce, setAsAnnounce] = useState(false);
  const canAnnounce = m.role === "host" && m.breakouts.length > 0;
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    listRef.current?.scrollTo({ top: listRef.current.scrollHeight });
  }, [m.chat.length]);
  return (
    <aside className="side-panel" aria-label={tr("call.messages")}>
      <div className="side-head">
        <h2>{tr("call.messages")}</h2>
        <IconButton label={tr("action.close")} onClick={onClose}>
          <X size={18} />
        </IconButton>
      </div>
      <p className="muted small chat-note">
        {m.space.breakout ? tr("chat.breakoutNote", { name: m.space.name ?? "" }) : lt("chat.savedNote")}
      </p>
      <div className="chat-list" ref={listRef}>
        {m.chat.map((c, i) =>
          c.kind === "system" ? (
            <div key={i} className="chat-system">
              {c.text}
            </div>
          ) : (
          <div key={i} className={`chat-msg${c.kind === "announce" ? " announce" : ""}`}>
            {c.kind === "announce" && (
              <div className="announce-label">
                <Megaphone size={14} /> {tr("chat.announceLabel")}
              </div>
            )}
            <div>
              <strong>{c.from === m.selfId ? tr("chat.you") : c.name}</strong>{" "}
              <span className="muted small">{formatTime(c.at * 1000)}</span>
            </div>
            <div className="chat-text">{c.text}</div>
          </div>
          ),
        )}
      </div>
      {canAnnounce && (
        <label className="announce-toggle">
          <input type="checkbox" checked={asAnnounce} onChange={(e) => setAsAnnounce(e.target.checked)} /> {tr("chat.sendAsAnnouncement")}
        </label>
      )}
      <form
        className="chat-input"
        onSubmit={(e) => {
          e.preventDefault();
          const t = text.trim();
          if (!t) return;
          if (canAnnounce && asAnnounce) m.announce(t);
          else m.sendChat(t);
          setText("");
        }}
      >
        <input value={text} onChange={(e) => setText(e.target.value)} placeholder={canAnnounce && asAnnounce ? tr("chat.announcePlaceholder") : tr("chat.placeholder")} aria-label={tr("chat.message")} maxLength={2000} />
        <button type="submit" className="icon-btn" aria-label={tr("chat.send")} title={tr("chat.send")} disabled={!text.trim()}>
          <Send size={18} />
        </button>
      </form>
    </aside>
  );
}
