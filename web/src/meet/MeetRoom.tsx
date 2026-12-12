import { useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import {
  Copy, Hand, MessageSquare, Mic, MicOff, MonitorUp, PhoneOff, Settings, Users, Video, VideoOff, DoorOpen } from "lucide-react";
import { api, ApiError, type Room } from "../api";
import { useAuth } from "../lib/auth";
import { useMedia } from "../lib/useMedia";
import { useToast } from "../lib/toast";
import { IconButton, Logo, Spinner } from "../lib/ui";
import { ChatPanel, ParticipantsPanel } from "./Panels";
import { useMeeting, type Meeting } from "./useMeeting";
import { VideoTile } from "./VideoTile";
import { formatTime } from "../lib/i18n";
import { t, useT } from "./i18n";
import { usePageTitle } from "../admin/common";
import { ConsentDialog, TranscriptBanner, TranscriptButton } from "./TranscriptCall";
import { RecordButton, RecordingBanner, RecordingConsent } from "./RecordingCall";
import { RoomSettings } from "./RoomSettings";
import { useT as useLive } from "./live.i18n";

export function MeetRoom() {
  const { code: urlCode = "" } = useParams<{ code: string }>();
  const { user, loading } = useAuth();
  const navigate = useNavigate();
  const toast = useToast();
  const tr = useT();
  const lt = useLive();
  // The room can change without unmounting (transfer): the hook is in charge; the URL only reflects it.
  const [initialCode] = useState(urlCode);
  const m = useMeeting(initialCode, {
    onMoved: (code) => navigate(`/meet/${code}`, { replace: true }),
    onToast: (msg) => toast(msg),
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
        else toast(e instanceof Error ? e.message : t("room.loadFailed"));
      });
  }, [initialCode, toast]);

  useEffect(() => {
    if (user && !name) setName(user.name || user.email.split("@")[0]);
  }, [user, name]);

  // Camera preview on the pre-join screen.
  useEffect(() => {
    if (!notFound) void m.startMedia();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notFound]);

  // Outside the call the camera isn't left on.
  useEffect(() => {
    if (["denied", "kicked", "left", "lost"].includes(m.phase)) m.stopMedia();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [m.phase]);

  const titleRoom = m.room ?? room;
  usePageTitle(titleRoom ? titleRoom.name : tr("app.meet"), titleRoom ? tr("app.meet") : null);

  if (notFound)
    return (
      <EndScreen title={tr("end.notFound")} text={tr("end.notFoundText")} user={!!user} />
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
      return <Call m={m} signedIn={!!user} />;
    case "reconnecting":
      return <Reconnecting m={m} />;
    case "denied":
      if (m.banned) return <EndScreen title={lt("end.banned")} text={lt("end.bannedText")} user={!!user} />;
      return <EndScreen title={tr("end.denied")} text={m.deniedReason ?? tr("end.deniedText")} user={!!user} />;
    case "kicked":
      if (m.banned) return <EndScreen title={lt("end.banned")} text={lt("end.bannedText")} user={!!user} />;
      return <EndScreen title={tr("end.kicked")} text={tr("end.kickedText")} user={!!user} />;
    case "lost":
      return <EndScreen title={tr("end.lost")} text={tr("end.lostText")} user={!!user} onRetry={() => void m.rejoin()} />;
    case "left":
      return <EndScreen title={tr("end.left")} user={!!user} onRetry={() => void m.rejoin()} retryLabel={tr("end.rejoin")} />;
  }
}

function MediaToggles({ m }: { m: Meeting }) {
  const tr = useT();
  return (
    <>
      <button type="button" className={`round-btn${m.mic ? "" : " off"}`} aria-label={m.mic ? tr("media.micOff") : tr("media.micOn")} aria-pressed={!m.mic} onClick={m.toggleMic}>
        {m.mic ? <Mic size={22} /> : <MicOff size={22} />}
      </button>
      <button type="button" className={`round-btn${m.cam ? "" : " off"}`} aria-label={m.cam ? tr("media.camOff") : tr("media.camOn")} aria-pressed={!m.cam} onClick={m.toggleCam}>
        {m.cam ? <Video size={22} /> : <VideoOff size={22} />}
      </button>
    </>
  );
}

function PreJoin({ m, room, name, setName, isMember }: { m: Meeting; room: Room; name: string; setName: (s: string) => void; isMember: boolean }) {
  const tr = useT();
  const askToJoin = !isMember && room.lobby_enabled;
  return (
    <div className="meet-page prejoin">
      <header className="meet-top">
        <Logo size={28} /> <span className="brand-name">{tr("app.meet")}</span>
      </header>
      <div className="prejoin-body">
        <div className="prejoin-preview">
          <div className="preview-frame">
            <VideoTile stream={m.localStream} name={name || tr("prejoin.you")} muted mirror camOff={!m.cam} big />
            <div className="preview-controls">
              <MediaToggles m={m} />
            </div>
          </div>
          {m.mediaError && <p className="media-error">{tr(m.mediaError)}</p>}
        </div>
        <div className="prejoin-side">
          <h1>{room.name}</h1>
          <p className="muted">
            {tr("prejoin.host", { name: room.owner.name || room.owner.email })}
            {" · "}
            {room.live_count > 0 ? tr("prejoin.inCall", { count: room.live_count }) : tr("prejoin.nobody")}
          </p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (name.trim()) void m.join(name);
            }}
          >
            {!isMember && (
              <label className="field">
                <span>{tr("prejoin.yourName")}</span>
                <input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} required autoFocus />
              </label>
            )}
            <button className="btn primary big" disabled={m.phase === "connecting" || !name.trim()}>
              {m.phase === "connecting" ? tr("prejoin.connecting") : askToJoin ? tr("prejoin.askToJoin") : tr("prejoin.joinNow")}
            </button>
          </form>
          {askToJoin && <p className="muted small">{tr("prejoin.hostWillAdmit")}</p>}
        </div>
      </div>
    </div>
  );
}

function Waiting({ m }: { m: Meeting }) {
  const tr = useT();
  return (
    <div className="meet-page prejoin">
      <header className="meet-top">
        <Logo size={28} /> <span className="brand-name">{tr("app.meet")}</span>
      </header>
      <div className="prejoin-body">
        <div className="prejoin-preview">
          <div className="preview-frame">
            <VideoTile stream={m.localStream} name={tr("prejoin.you")} muted mirror camOff={!m.cam} big />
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
              <strong>{tr("waiting.title")}</strong>
              <p className="muted small">{tr("waiting.text")}</p>
            </div>
            <Spinner />
          </div>
          <button type="button" className="btn text" onClick={m.leave}>
            {tr("action.cancel")}
          </button>
        </div>
      </div>
    </div>
  );
}

/** The connection dropped: the hook tries again on its own (camera and microphone stay on). */
function Reconnecting({ m }: { m: Meeting }) {
  const tr = useT();
  const lt = useLive();
  return (
    <div className="meet-page prejoin">
      <header className="meet-top">
        <Logo size={28} /> <span className="brand-name">{tr("app.meet")}</span>
      </header>
      <div className="prejoin-body">
        <div className="prejoin-side">
          <h1>{m.room?.name}</h1>
          <div className="waiting-box" role="status">
            <Spinner />
            <div>
              <strong>{lt("reconnecting.title")}</strong>
              <p className="muted small">{lt("reconnecting.text")}</p>
            </div>
          </div>
          <button type="button" className="btn text" onClick={m.leave}>
            {tr("call.leave")}
          </button>
        </div>
      </div>
    </div>
  );
}

function Call({ m, signedIn }: { m: Meeting; signedIn: boolean }) {
  const toast = useToast();
  const tr = useT();
  const lt = useLive();
  const [settings, setSettings] = useState(false);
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
  // When someone arrives in the waiting room, open the people panel for hosts.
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
    { key: "self", node: <VideoTile key="self" stream={m.screenStream ?? m.localStream} name={tr("call.selfName", { name: me?.name ?? tr("prejoin.you") })} avatarUrl={me?.avatar_url} muted mirror={!m.screenStream} camOff={!m.cam && !m.screenStream} micOff={!m.mic} screen={!!m.screenStream} /> },
    ...others
      .filter((p) => p.id !== presenter?.id)
      .map((p) => ({
        key: p.id,
        node: <VideoTile key={p.id} stream={m.remoteStreams[p.id] ?? null} name={p.name} avatarUrl={p.avatar_url} camOff={!p.cam && !p.screen} micOff={!p.mic} />,
      })),
  ];
  const count = tiles.length;
  // In portrait (mobile) they stack: 2 people = 1 column; in landscape, normal grid.
  const cols = presenter ? 1 : portrait ? (count <= 2 ? 1 : count <= 6 ? 2 : 3) : count <= 1 ? 1 : count <= 4 ? 2 : count <= 9 ? 3 : 4;

  return (
    <div className="meet-page call">
      <div className={`call-main${panel ? " with-panel" : ""}`}>
        <div className={`stage${presenter ? " has-presenter" : ""}`}>
          {m.space.breakout && (
            <div className="space-banner" role="status">
              <DoorOpen size={16} />
              <span>{tr.rich("call.breakout", { name: m.space.name ?? "", b: (chunk) => <strong>{chunk}</strong> })}</span>
              {m.role === "host" && (
                <button type="button" className="btn text small" onClick={() => m.go(null)}>
                  {tr("call.backToMain")}
                </button>
              )}
            </div>
          )}
          <TranscriptBanner m={m} />
          <RecordingBanner m={m} />
          {presenter && (
            <div className="spotlight">
              <VideoTile stream={m.remoteStreams[presenter.id] ?? null} name={tr("call.presenting", { name: presenter.name })} screen micOff={!presenter.mic} big />
            </div>
          )}
          <div className={`grid${presenter ? " filmstrip" : ""}`} style={presenter ? undefined : { gridTemplateColumns: `repeat(${cols}, 1fr)` }}>
            {tiles.map((t) => t.node)}
          </div>
        </div>
        {panel === "people" && <ParticipantsPanel m={m} onClose={() => setPanel(null)} />}
        {panel === "chat" && <ChatPanel m={m} onClose={() => setPanel(null)} />}
      </div>
      <ConsentDialog m={m} />
      <RecordingConsent m={m} />
      {settings && <RoomSettings code={m.code} onClose={() => setSettings(false)} />}
      <footer className="call-bar">
        <div className="call-info">
          <span>{formatTime(clock)}</span>
          <span className="sep">|</span>
          <span className="call-room">
            {m.room?.name ?? m.code}
            {m.space.name && <span className="call-space"> · {m.space.name}</span>}
          </span>
          <IconButton label={tr("call.copyLink")} className="dark" onClick={() => void navigator.clipboard.writeText(link).then(() => toast(t("home.linkCopied")))}>
            <Copy size={16} />
          </IconButton>
          {m.isOwner && (
            <IconButton label={lt("settings.open")} className="dark" onClick={() => setSettings(true)}>
              <Settings size={16} />
            </IconButton>
          )}
        </div>
        <div className="call-controls">
          <MediaToggles m={m} />
          {canShare && <button type="button" className={`round-btn${m.screenStream ? " on" : ""}`} aria-label={m.screenStream ? tr("call.stopPresenting") : tr("call.present")} aria-pressed={!!m.screenStream} onClick={() => void m.toggleScreen()}>
            <MonitorUp size={22} />
          </button>}
          <TranscriptButton m={m} />
          <RecordButton m={m} signedIn={signedIn} />
          <button type="button" className="round-btn hangup" aria-label={tr("call.leave")} onClick={m.leave}>
            <PhoneOff size={22} />
          </button>
        </div>
        <div className="call-side-btns">
          <button type="button" className={`round-btn flat${panel === "people" ? " on" : ""}`} aria-label={tr("call.showPeople")} onClick={() => setPanel(panel === "people" ? null : "people")}>
            <Users size={22} />
            {m.participants.length > 0 && <span className="badge-count">{m.participants.length}</span>}
            {m.role === "host" && m.lobby.length > 0 && <span className="badge-dot" aria-label={tr("call.lobbyWaiting", { count: m.lobby.length })} />}
          </button>
          <button type="button" className={`round-btn flat${panel === "chat" ? " on" : ""}`} aria-label={tr("call.messages")} onClick={() => setPanel(panel === "chat" ? null : "chat")}>
            <MessageSquare size={22} />
            {unread > 0 && panel !== "chat" && <span className="badge-dot" />}
          </button>
        </div>
      </footer>
    </div>
  );
}

function EndScreen({ title, text, user, onRetry, retryLabel }: { title: string; text?: string; user: boolean; onRetry?: () => void; retryLabel?: string }) {
  const tr = useT();
  return (
    <div className="meet-page end">
      <div className="end-box">
        <Logo size={48} />
        <h1>{title}</h1>
        {text && <p className="muted">{text}</p>}
        <div className="end-actions">
          {onRetry && (
            <button type="button" className="btn outline" onClick={onRetry}>
              {retryLabel ?? tr("action.retry")}
            </button>
          )}
          {user && (
            <Link to="/meet" className="btn primary">
              {tr("end.home")}
            </Link>
          )}
        </div>
      </div>
    </div>
  );
}
