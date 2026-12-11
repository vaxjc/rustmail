import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ArrowRightLeft, Check, DoorOpen, Megaphone, Mic, MicOff, Plus, Send, UserX, Video, VideoOff, X } from "lucide-react";
import { api, type Room } from "../api";
import { waited } from "../lib/format";
import { Avatar, IconButton } from "../lib/ui";
import type { Meeting, Participant } from "./useMeeting";

function useNow(ms: number) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), ms);
    return () => window.clearInterval(t);
  }, [ms]);
  return now;
}

/**
 * Menú flotante anclado al botón que lo abre. Se pinta en <body> con posición fija porque el panel
 * lateral tiene scroll propio y lo recortaría. Se cierra al hacer clic fuera o con Escape.
 */
function Floating({ onClose, children, label }: { onClose: () => void; children: ReactNode; label: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const marker = useRef<HTMLSpanElement>(null);
  const [pos, setPos] = useState<{ top: number; right: number; maxHeight: number } | null>(null);
  useLayoutEffect(() => {
    const r = marker.current?.parentElement?.getBoundingClientRect();
    if (!r) return;
    const below = window.innerHeight - r.bottom - 12;
    // Si no cabe debajo, se abre hacia arriba.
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

/** Menú "Derivar a otra reunión": salas de toda la organización con su ocupación. */
function MoveMenu({ current, onPick, onClose }: { current: string; onPick: (code: string) => void; onClose: () => void }) {
  const [rooms, setRooms] = useState<Room[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    api
      .rooms()
      .then((r) => setRooms(r.rooms.filter((x) => x.code !== current)))
      .catch((e) => setErr(e instanceof Error ? e.message : "No se pudieron cargar las salas"));
  }, [current]);
  return (
    <Floating onClose={onClose} label="Derivar a otra reunión">
      <div className="menu-title">Derivar a otra reunión</div>
      {err && <div className="form-error small">{err}</div>}
      {!rooms && !err && <div className="muted small menu-item">Cargando…</div>}
      {rooms?.length === 0 && <div className="muted small menu-item">No hay otras salas. Crea una en Reuniones.</div>}
      {rooms?.map((r) => (
        <button key={r.code} type="button" role="menuitem" className="menu-item room-item" onClick={() => onPick(r.code)}>
          <span>
            <strong>{r.name}</strong>
            <span className="muted small"> · {r.owner.name || r.owner.email}</span>
          </span>
          <span className="muted small">
            {r.live_count} en llamada · {r.waiting_count} esperando
          </span>
        </button>
      ))}
    </Floating>
  );
}

/** Menú de subsalas para una persona: llevársela (el anfitrión va también) o enviarla sola. */
function BreakoutMenu({ m, person, onClose }: { m: Meeting; person: Participant; onClose: () => void }) {
  const here = person.breakout ?? null;
  const targets: { id: string | null; name: string }[] = [{ id: null, name: "Sala principal" }, ...m.breakouts.map((b) => ({ id: b.id, name: b.name }))].filter(
    (t) => t.id !== here,
  );
  const done = (f: () => void) => () => {
    f();
    onClose();
  };
  return (
    <Floating onClose={onClose} label={`Subsalas para ${person.name}`}>
      <button type="button" role="menuitem" className="menu-item strong-item" onClick={done(() => m.createBreakout(`${person.name} – privada`, person.id))}>
        <DoorOpen size={16} /> Llevármelo a una subsala privada
      </button>
      {targets.length > 0 && <div className="menu-title">Ir juntos a</div>}
      {targets.map((t) => (
        <button key={`w-${t.id}`} type="button" role="menuitem" className="menu-item" onClick={done(() => m.assign(person.id, t.id, true))}>
          {t.name}
        </button>
      ))}
      {targets.length > 0 && <div className="menu-title">Enviar sin mí a</div>}
      {targets.map((t) => (
        <button key={`s-${t.id}`} type="button" role="menuitem" className="menu-item" onClick={done(() => m.assign(person.id, t.id, false))}>
          {t.name}
        </button>
      ))}
    </Floating>
  );
}

function PersonRow({ m, p, menu, setMenu }: { m: Meeting; p: Participant; menu: string | null; setMenu: (v: string | null) => void }) {
  const isHost = m.role === "host";
  const self = p.id === m.selfId;
  return (
    <li className="person">
      <Avatar name={p.name} src={p.avatar_url ?? null} size={32} />
      <div className="person-info">
        <span className="person-name">
          {p.name}
          {self && " (tú)"}
        </span>
        <span className="muted small">{p.role === "host" ? "Anfitrión" : "Invitado"}</span>
      </div>
      <div className="person-actions">
        <span className="media-icons">
          {p.mic ? <Mic size={16} aria-label="Micrófono activado" /> : <MicOff size={16} aria-label="Micrófono desactivado" className="muted" />}
          {p.cam ? <Video size={16} aria-label="Cámara activada" /> : <VideoOff size={16} aria-label="Cámara desactivada" className="muted" />}
        </span>
        {isHost && !self && (
          <>
            <div className="popover-anchor">
              <IconButton label={`Subsalas para ${p.name}`} onClick={() => setMenu(menu === `b:${p.id}` ? null : `b:${p.id}`)} active={menu === `b:${p.id}`}>
                <DoorOpen size={16} />
              </IconButton>
              {menu === `b:${p.id}` && <BreakoutMenu m={m} person={p} onClose={() => setMenu(null)} />}
            </div>
            <div className="popover-anchor">
              <IconButton label={`Derivar a ${p.name} a otra reunión`} onClick={() => setMenu(menu === `m:${p.id}` ? null : `m:${p.id}`)} active={menu === `m:${p.id}`}>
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
            <IconButton label={`Expulsar a ${p.name}`} className="danger" onClick={() => confirm(`¿Expulsar a ${p.name} de la llamada?`) && m.kick(p.id)}>
              <UserX size={16} />
            </IconButton>
          </>
        )}
      </div>
    </li>
  );
}

function NewBreakout({ m }: { m: Meeting }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  if (!open)
    return (
      <button type="button" className="btn outline small" onClick={() => setOpen(true)}>
        <Plus size={16} /> Crear subsala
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
      <input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder={`Subsala ${m.breakouts.length + 1}`} aria-label="Nombre de la subsala" maxLength={60} />
      <button type="submit" className="btn primary small">
        Crear
      </button>
      <IconButton label="Cancelar" onClick={() => setOpen(false)}>
        <X size={16} />
      </IconButton>
    </form>
  );
}

export function ParticipantsPanel({ m, onClose }: { m: Meeting; onClose: () => void }) {
  const now = useNow(1000);
  const [menu, setMenu] = useState<string | null>(null);
  const isHost = m.role === "host";
  // Los anfitriones ven a todos en todas las subsalas; los invitados, solo su espacio.
  const everyone = isHost && m.roster.length ? m.roster : m.participants;
  const spaces: { id: string | null; name: string; people: Participant[] }[] = isHost
    ? [{ id: null, name: "Sala principal", people: [] as Participant[] }, ...m.breakouts.map((b) => ({ id: b.id as string | null, name: b.name, people: [] as Participant[] }))]
    : [{ id: m.space.breakout, name: m.space.name ?? "En la llamada", people: [] }];
  for (const p of everyone) {
    const s = isHost ? spaces.find((x) => x.id === (p.breakout ?? null)) : spaces[0];
    (s ?? spaces[0]).people.push(p);
  }
  return (
    <aside className="side-panel" aria-label="Personas">
      <div className="side-head">
        <h2>Personas</h2>
        <IconButton label="Cerrar" onClick={onClose}>
          <X size={18} />
        </IconButton>
      </div>
      <div className="side-scroll">
        {isHost && m.lobby.length > 0 && (
          <section className="lobby-section">
            <div className="section-head">
              <span>En sala de espera ({m.lobby.length})</span>
              {m.lobby.length > 1 && (
                <button type="button" className="btn text small" onClick={m.admitAll}>
                  Admitir a todos
                </button>
              )}
            </div>
            <ul className="people">
              {[...m.lobby].sort((a, b) => a.since - b.since).map((w) => (
                <li key={w.id} className="person waiting">
                  <Avatar name={w.name} size={32} />
                  <div className="person-info">
                    <span className="person-name">{w.name}</span>
                    <span className="muted small">esperando {waited(w.since, now)}</span>
                  </div>
                  <div className="person-actions">
                    <IconButton label={`Admitir a ${w.name}`} onClick={() => m.admit(w.id)} className="ok">
                      <Check size={18} />
                    </IconButton>
                    <IconButton label={`Rechazar a ${w.name}`} onClick={() => m.deny(w.id)} className="danger">
                      <X size={18} />
                    </IconButton>
                    <div className="popover-anchor">
                      <IconButton label={`Derivar a ${w.name} a otra reunión`} onClick={() => setMenu(menu === `m:${w.id}` ? null : `m:${w.id}`)} active={menu === `m:${w.id}`}>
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
              <button type="button" className="btn text small danger-text" onClick={() => confirm("¿Cerrar todas las subsalas y volver todos a la sala principal?") && m.closeAllBreakouts()}>
                Cerrar todas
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
                  {s.name} ({s.people.length}){mine && isHost && <span className="here-chip">estás aquí</span>}
                </span>
                {isHost && (
                  <span className="space-actions">
                    {!mine && (
                      <button type="button" className="btn text small" onClick={() => m.go(s.id)}>
                        Unirme
                      </button>
                    )}
                    {s.id && (
                      <IconButton
                        label={`Cerrar ${s.name}`}
                        onClick={() => (s.people.length === 0 || confirm(`¿Cerrar «${s.name}»? Quienes estén dentro volverán a la sala principal.`)) && m.closeBreakout(s.id!)}
                      >
                        <X size={16} />
                      </IconButton>
                    )}
                  </span>
                )}
              </div>
              {s.people.length === 0 ? (
                <p className="muted small empty-space">Nadie todavía.</p>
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
  const [text, setText] = useState("");
  const [asAnnounce, setAsAnnounce] = useState(false);
  const canAnnounce = m.role === "host" && m.breakouts.length > 0;
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    listRef.current?.scrollTo({ top: listRef.current.scrollHeight });
  }, [m.chat.length]);
  return (
    <aside className="side-panel" aria-label="Mensajes de la llamada">
      <div className="side-head">
        <h2>Mensajes de la llamada</h2>
        <IconButton label="Cerrar" onClick={onClose}>
          <X size={18} />
        </IconButton>
      </div>
      <p className="muted small chat-note">
        {m.space.breakout ? `Solo los ve quien está en «${m.space.name}».` : "Los mensajes solo los ve quien está en la llamada y se borran al terminar."}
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
                <Megaphone size={14} /> Aviso para todas las subsalas
              </div>
            )}
            <div>
              <strong>{c.from === m.selfId ? "Tú" : c.name}</strong>{" "}
              <span className="muted small">{new Date(c.at * 1000).toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" })}</span>
            </div>
            <div className="chat-text">{c.text}</div>
          </div>
          ),
        )}
      </div>
      {canAnnounce && (
        <label className="announce-toggle">
          <input type="checkbox" checked={asAnnounce} onChange={(e) => setAsAnnounce(e.target.checked)} /> Enviar como aviso a todas las subsalas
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
        <input value={text} onChange={(e) => setText(e.target.value)} placeholder={canAnnounce && asAnnounce ? "Aviso para todos" : "Envía un mensaje"} aria-label="Mensaje" maxLength={2000} />
        <button type="submit" className="icon-btn" aria-label="Enviar mensaje" title="Enviar mensaje" disabled={!text.trim()}>
          <Send size={18} />
        </button>
      </form>
    </aside>
  );
}
