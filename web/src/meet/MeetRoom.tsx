import { useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import {
  Copy, Hand, MessageSquare, Mic, MicOff, MonitorUp, PhoneOff, Users, Video, VideoOff, DoorOpen } from "lucide-react";
import { api, ApiError, type Room } from "../api";
import { useAuth } from "../lib/auth";
import { useMedia } from "../lib/useMedia";
import { useToast } from "../lib/toast";
import { IconButton, Logo, Spinner } from "../lib/ui";
import { ChatPanel, ParticipantsPanel } from "./Panels";
import { useMeeting, type Meeting } from "./useMeeting";
import { VideoTile } from "./VideoTile";

export function MeetRoom() {
  const { code: urlCode = "" } = useParams<{ code: string }>();
  const { user, loading } = useAuth();
  const navigate = useNavigate();
  const toast = useToast();
  // La sala puede cambiar sin desmontar (derivación): el hook manda; la URL solo lo refleja.
  const [initialCode] = useState(urlCode);
  const m = useMeeting(initialCode, {
    onMoved: (code) => navigate(`/meet/${code}`, { replace: true }),
    onToast: (t) => toast(t),
  });
  const [room, setRoom] = useState<Room | null>(null);
  const [notFound, setNotFound] = useState(false);
  const [name, setName] = useState("");

  useEffect(() => {
    api
      .room(initialCode)
      .then((r) => setRoom(r.room))
      .catch((e) => {
        if (e instanceof ApiError && e.status === 404) setNotFound(true);
        else toast(e instanceof Error ? e.message : "No se pudo cargar la reunión");
      });
  }, [initialCode, toast]);

  useEffect(() => {
    if (user && !name) setName(user.name || user.email.split("@")[0]);
  }, [user, name]);

  // Vista previa de cámara en la pantalla de entrada.
  useEffect(() => {
    if (!notFound) void m.startMedia();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notFound]);

  // Fuera de la llamada no se deja la cámara encendida.
  useEffect(() => {
    if (["denied", "kicked", "left", "lost"].includes(m.phase)) m.stopMedia();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [m.phase]);

  useEffect(() => {
    const r = m.room ?? room;
    document.title = r ? `${r.name} · Reuniones · RustMail` : "Reuniones · RustMail";
  }, [m.room, room]);

  if (notFound)
    return (
      <EndScreen title="No se encontró esta reunión" text="Comprueba el código o el enlace que te han enviado." user={!!user} />
    );
  if (loading || (!room && m.phase === "prejoin"))
    return (
      <div className="center-screen dark">
        <Spinner />
      </div>
    );

  switch (m.phase) {
    case "prejoin":
    case "connecting":
      return <PreJoin m={m} room={room!} name={name} setName={setName} isMember={!!user} />;
    case "waiting":
      return <Waiting m={m} />;
    case "joined":
      return <Call m={m} />;
    case "denied":
      return <EndScreen title="No puedes unirte a esta llamada" text={m.deniedReason ?? "Un anfitrión ha rechazado tu solicitud."} user={!!user} />;
    case "kicked":
      return <EndScreen title="Te han quitado de la reunión" text="Un anfitrión te ha sacado de la llamada." user={!!user} />;
    case "lost":
      return <EndScreen title="Se perdió la conexión" text="Comprueba tu conexión a Internet." user={!!user} onRetry={() => void m.rejoin()} />;
    case "left":
      return <EndScreen title="Has salido de la reunión" user={!!user} onRetry={() => void m.rejoin()} retryLabel="Volver a unirse" />;
  }
}

function MediaToggles({ m }: { m: Meeting }) {
  return (
    <>
      <button type="button" className={`round-btn${m.mic ? "" : " off"}`} aria-label={m.mic ? "Desactivar micrófono" : "Activar micrófono"} aria-pressed={!m.mic} onClick={m.toggleMic}>
        {m.mic ? <Mic size={22} /> : <MicOff size={22} />}
      </button>
      <button type="button" className={`round-btn${m.cam ? "" : " off"}`} aria-label={m.cam ? "Desactivar cámara" : "Activar cámara"} aria-pressed={!m.cam} onClick={m.toggleCam}>
        {m.cam ? <Video size={22} /> : <VideoOff size={22} />}
      </button>
    </>
  );
}

function PreJoin({ m, room, name, setName, isMember }: { m: Meeting; room: Room; name: string; setName: (s: string) => void; isMember: boolean }) {
  const askToJoin = !isMember && room.lobby_enabled;
  return (
    <div className="meet-page prejoin">
      <header className="meet-top">
        <Logo size={28} /> <span className="brand-name">Reuniones</span>
      </header>
      <div className="prejoin-body">
        <div className="prejoin-preview">
          <div className="preview-frame">
            <VideoTile stream={m.localStream} name={name || "Tú"} muted mirror camOff={!m.cam} big />
            <div className="preview-controls">
              <MediaToggles m={m} />
            </div>
          </div>
          {m.mediaError && <p className="media-error">{m.mediaError}</p>}
        </div>
        <div className="prejoin-side">
          <h1>{room.name}</h1>
          <p className="muted">
            Anfitrión: {room.owner.name || room.owner.email}
            {room.live_count > 0 ? ` · ${room.live_count} en la llamada` : " · Aún no hay nadie"}
          </p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (name.trim()) void m.join(name);
            }}
          >
            {!isMember && (
              <label className="field">
                <span>¿Cuál es tu nombre?</span>
                <input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} required autoFocus />
              </label>
            )}
            <button className="btn primary big" disabled={m.phase === "connecting" || !name.trim()}>
              {m.phase === "connecting" ? "Conectando…" : askToJoin ? "Pedir unirse" : "Unirse ahora"}
            </button>
          </form>
          {askToJoin && <p className="muted small">Un anfitrión te dará acceso a la llamada.</p>}
        </div>
      </div>
    </div>
  );
}

function Waiting({ m }: { m: Meeting }) {
  return (
    <div className="meet-page prejoin">
      <header className="meet-top">
        <Logo size={28} /> <span className="brand-name">Reuniones</span>
      </header>
      <div className="prejoin-body">
        <div className="prejoin-preview">
          <div className="preview-frame">
            <VideoTile stream={m.localStream} name="Tú" muted mirror camOff={!m.cam} big />
            <div className="preview-controls">
              <MediaToggles m={m} />
            </div>
          </div>
        </div>
        <div className="prejoin-side">
          <h1>{m.room?.name}</h1>
          <div className="waiting-box" role="status">
            <Hand size={28} />
            <div>
              <strong>Espera a que alguien te dé acceso</strong>
              <p className="muted small">Te avisaremos en cuanto entres. No cierres esta página.</p>
            </div>
            <Spinner />
          </div>
          <button type="button" className="btn text" onClick={m.leave}>
            Cancelar
          </button>
        </div>
      </div>
    </div>
  );
}

function Call({ m }: { m: Meeting }) {
  const toast = useToast();
  const [panel, setPanel] = useState<"people" | "chat" | null>(null);
  const [seenChat, setSeenChat] = useState(0);
  const [clock, setClock] = useState(new Date());
  useEffect(() => {
    const t = window.setInterval(() => setClock(new Date()), 30000);
    return () => window.clearInterval(t);
  }, []);
  useEffect(() => {
    if (panel === "chat") setSeenChat(m.chat.length);
  }, [panel, m.chat.length]);
  // Al llegar alguien a la sala de espera, abrir el panel de personas a los anfitriones.
  useEffect(() => {
    if (m.role === "host" && m.lobby.length > 0 && panel === null) setPanel("people");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [m.lobby.length]);

  const portrait = useMedia("(max-aspect-ratio: 4/5)");
  const canShare = typeof navigator.mediaDevices?.getDisplayMedia === "function";
  const others = m.participants.filter((p) => p.id !== m.selfId);
  const me = m.participants.find((p) => p.id === m.selfId);
  const presenter = others.find((p) => p.screen);
  const unread = m.chat.length - seenChat;
  const link = `${location.origin}/meet/${m.code}`;

  const tiles = [
    { key: "self", node: <VideoTile key="self" stream={m.screenStream ?? m.localStream} name={`${me?.name ?? "Tú"} (tú)`} avatarUrl={me?.avatar_url} muted mirror={!m.screenStream} camOff={!m.cam && !m.screenStream} micOff={!m.mic} screen={!!m.screenStream} /> },
    ...others
      .filter((p) => p.id !== presenter?.id)
      .map((p) => ({
        key: p.id,
        node: <VideoTile key={p.id} stream={m.remoteStreams[p.id] ?? null} name={p.name} avatarUrl={p.avatar_url} camOff={!p.cam && !p.screen} micOff={!p.mic} />,
      })),
  ];
  const count = tiles.length;
  // En vertical (móvil) se apilan: 2 personas = 1 columna; en horizontal, cuadrícula normal.
  const cols = presenter ? 1 : portrait ? (count <= 2 ? 1 : count <= 6 ? 2 : 3) : count <= 1 ? 1 : count <= 4 ? 2 : count <= 9 ? 3 : 4;

  return (
    <div className="meet-page call">
      <div className={`call-main${panel ? " with-panel" : ""}`}>
        <div className={`stage${presenter ? " has-presenter" : ""}`}>
          {m.space.breakout && (
            <div className="space-banner" role="status">
              <DoorOpen size={16} />
              <span>
                Subsala: <strong>{m.space.name}</strong>
              </span>
              {m.role === "host" && (
                <button type="button" className="btn text small" onClick={() => m.go(null)}>
                  Volver a la sala principal
                </button>
              )}
            </div>
          )}
          {presenter && (
            <div className="spotlight">
              <VideoTile stream={m.remoteStreams[presenter.id] ?? null} name={`${presenter.name} (presentando)`} screen micOff={!presenter.mic} big />
            </div>
          )}
          <div className={`grid${presenter ? " filmstrip" : ""}`} style={presenter ? undefined : { gridTemplateColumns: `repeat(${cols}, 1fr)` }}>
            {tiles.map((t) => t.node)}
          </div>
        </div>
        {panel === "people" && <ParticipantsPanel m={m} onClose={() => setPanel(null)} />}
        {panel === "chat" && <ChatPanel m={m} onClose={() => setPanel(null)} />}
      </div>
      <footer className="call-bar">
        <div className="call-info">
          <span>{clock.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" })}</span>
          <span className="sep">|</span>
          <span className="call-room">
            {m.room?.name ?? m.code}
            {m.space.name && <span className="call-space"> · {m.space.name}</span>}
          </span>
          <IconButton label="Copiar enlace de la reunión" className="dark" onClick={() => void navigator.clipboard.writeText(link).then(() => toast("Enlace copiado."))}>
            <Copy size={16} />
          </IconButton>
        </div>
        <div className="call-controls">
          <MediaToggles m={m} />
          {canShare && <button type="button" className={`round-btn${m.screenStream ? " on" : ""}`} aria-label={m.screenStream ? "Dejar de presentar" : "Presentar pantalla"} aria-pressed={!!m.screenStream} onClick={() => void m.toggleScreen()}>
            <MonitorUp size={22} />
          </button>}
          <button type="button" className="round-btn hangup" aria-label="Salir de la llamada" onClick={m.leave}>
            <PhoneOff size={22} />
          </button>
        </div>
        <div className="call-side-btns">
          <button type="button" className={`round-btn flat${panel === "people" ? " on" : ""}`} aria-label="Mostrar personas" onClick={() => setPanel(panel === "people" ? null : "people")}>
            <Users size={22} />
            {m.participants.length > 0 && <span className="badge-count">{m.participants.length}</span>}
            {m.role === "host" && m.lobby.length > 0 && <span className="badge-dot" aria-label={`${m.lobby.length} en espera`} />}
          </button>
          <button type="button" className={`round-btn flat${panel === "chat" ? " on" : ""}`} aria-label="Mensajes de la llamada" onClick={() => setPanel(panel === "chat" ? null : "chat")}>
            <MessageSquare size={22} />
            {unread > 0 && panel !== "chat" && <span className="badge-dot" />}
          </button>
        </div>
      </footer>
    </div>
  );
}

function EndScreen({ title, text, user, onRetry, retryLabel }: { title: string; text?: string; user: boolean; onRetry?: () => void; retryLabel?: string }) {
  return (
    <div className="meet-page end">
      <div className="end-box">
        <Logo size={48} />
        <h1>{title}</h1>
        {text && <p className="muted">{text}</p>}
        <div className="end-actions">
          {onRetry && (
            <button type="button" className="btn outline" onClick={onRetry}>
              {retryLabel ?? "Reintentar"}
            </button>
          )}
          {user && (
            <Link to="/meet" className="btn primary">
              Volver a la pantalla principal
            </Link>
          )}
        </div>
      </div>
    </div>
  );
}
