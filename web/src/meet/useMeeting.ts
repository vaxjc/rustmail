import { useCallback, useEffect, useRef, useState } from "react";
import { api, wsUrl, type Room } from "../api";
import { chime } from "../lib/toast";
import { t as tr } from "./i18n";
import { canRecord, TranscriptRecorder, type RecorderGrant } from "./recorder";
import { t as trx } from "./transcripts.i18n";
import { t as trl } from "./live.i18n";
import { CallRecorder, type RecSource } from "./callRecorder";
import type { StoredChat } from "./liveApi";

/** `member`: an account of the organization that isn't a host of this room. */
export type Role = "host" | "member" | "guest";
/** `avatar_url`: profile photo of someone with an account; the server only sends it to signed-in users. */
export type Participant = { id: string; name: string; role: Role; mic: boolean; cam: boolean; screen: boolean; breakout?: string | null; avatar_url?: string | null; rec?: boolean; owner?: boolean; signed_in?: boolean; in_recording?: boolean | null };
export type Breakout = { id: string; name: string };
/** Current space: null = main room. */
export type Space = { breakout: string | null; name: string | null };
export type Waiting = { id: string; name: string; since: number };
export type ChatMsg = { from: string; name: string; text: string; at: number; kind?: "announce" | "system" };
/** Camera or microphone problem (catalogue key: translated when rendering). */
export type MediaError = "media.noCamera" | "media.noDevices";
export type Phase = "prejoin" | "connecting" | "waiting" | "joined" | "reconnecting" | "denied" | "kicked" | "left" | "lost";
/** The call's recording. `mine`: this browser records it; `consent`: what this person answered (null = not yet). */
export type RecordingState = { id: string; by: string; mine: boolean; consent: boolean | null } | null;

type Signal = { sdp?: RTCSessionDescriptionInit; candidate?: RTCIceCandidateInit };
type ServerMsg =
  | { type: "welcome"; self_id: string; role: Role; owner?: boolean; state: "waiting" | "joined"; room: Room; resumed?: boolean; resume_token?: string }
  | { type: "role"; role: Role; owner: boolean }
  | { type: "muted"; by: string }
  | { type: "recording"; active: boolean; id?: string; by?: string; by_id?: string | null }
  | { type: "chat_history"; call_id?: string; messages: StoredChat[] }
  | { type: "participants"; participants: Participant[] }
  | { type: "lobby"; waiting: Waiting[] }
  | { type: "admitted" }
  | { type: "denied"; reason?: string; banned?: boolean }
  | { type: "moved"; code: string; token: string }
  | { type: "peer_left"; id: string }
  | { type: "signal"; from: string; data: Signal }
  | { type: "chat"; from: string; name: string; text: string; at: number }
  | { type: "kicked"; banned?: boolean }
  | { type: "space"; breakout: string | null; name: string | null }
  | { type: "breakouts"; breakouts: Breakout[]; roster: Participant[] }
  | { type: "announce"; from: string; name: string; text: string; at: number }
  | { type: "transcript"; active: boolean; id?: string; started_at?: number; by?: string; server_now?: number }
  | { type: "transcript_grant"; id: string; token: string; started_at: number; server_now: number }
  | { type: "error"; message: string };

/** The call's transcription, as this participant sees it. `consent`: what they answered (null = not yet). */
export type TranscriptState = { id: string; by: string; consent: boolean | null; recording: boolean } | null;

type Peer = { pc: RTCPeerConnection; stream: MediaStream; pending: RTCIceCandidateInit[] };

/** Delays between reconnection attempts; after the last one the call is given up as lost. */
const RECONNECT_DELAYS = [500, 1000, 2000, 3000, 5000, 5000, 10_000, 10_000, 15_000, 15_000, 15_000, 15_000];

const resumeKey = (code: string) => `rustmail.meet.resume.${code}`;
const readResume = (code: string) => {
  try {
    return sessionStorage.getItem(resumeKey(code));
  } catch {
    return null;
  }
};
const writeResume = (code: string, token: string | null) => {
  try {
    if (token) sessionStorage.setItem(resumeKey(code), token);
    else sessionStorage.removeItem(resumeKey(code));
  } catch {
    /* private mode */
  }
};
/** Random token this browser keeps, so a guest who was removed and blocked is recognised. */
function guestToken(): string {
  const key = "rustmail.meet.guest";
  try {
    let t = localStorage.getItem(key);
    if (!t) {
      const b = new Uint8Array(18);
      crypto.getRandomValues(b);
      t = Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
      localStorage.setItem(key, t);
    }
    return t;
  } catch {
    return "";
  }
}

/**
 * Meeting state: signalling WebSocket + mesh WebRTC.
 * Contract rule: whoever just joined makes an offer to each existing participant; the others only answer.
 * Every connection always carries one audio transceiver and one video transceiver, so camera and screen
 * are swapped with replaceTrack without renegotiating.
 */
export function useMeeting(initialCode: string, opts: { onMoved: (code: string) => void; onToast: (t: string) => void }) {
  const [code, setCode] = useState(initialCode);
  const [phase, setPhase] = useState<Phase>("prejoin");
  const [selfId, setSelfId] = useState<string | null>(null);
  const [role, setRole] = useState<Role>("guest");
  const [room, setRoom] = useState<Room | null>(null);
  const [participants, setParticipants] = useState<Participant[]>([]);
  const [lobby, setLobby] = useState<Waiting[]>([]);
  const [chat, setChat] = useState<ChatMsg[]>([]);
  const [remoteStreams, setRemoteStreams] = useState<Record<string, MediaStream>>({});
  const [deniedReason, setDeniedReason] = useState<string | null>(null);
  const [banned, setBanned] = useState(false);
  const [isOwner, setIsOwner] = useState(false);
  const [recording, setRecording] = useState<RecordingState>(null);
  const callRec = useRef<CallRecorder | null>(null);
  const participantsRef = useRef<Participant[]>([]);
  const remoteRef = useRef<Record<string, MediaStream>>({});
  const reconnect = useRef<{ attempt: number; timer: number | null }>({ attempt: 0, timer: null });
  const codeRef = useRef(initialCode);
  const [space, setSpace] = useState<Space>({ breakout: null, name: null });
  const [breakouts, setBreakouts] = useState<Breakout[]>([]);
  const [roster, setRoster] = useState<Participant[]>([]);
  const spaceRef = useRef<string | null>(null);
  const [transcript, setTranscript] = useState<TranscriptState>(null);
  const recorder = useRef<TranscriptRecorder | null>(null);

  const [localStream, setLocalStream] = useState<MediaStream | null>(null);
  const [screenStream, setScreenStream] = useState<MediaStream | null>(null);
  const [mic, setMic] = useState(true);
  const [cam, setCam] = useState(true);
  const [mediaError, setMediaError] = useState<MediaError | null>(null);

  const ws = useRef<WebSocket | null>(null);
  const peers = useRef(new Map<string, Peer>());
  const ice = useRef<RTCIceServer[]>([]);
  const selfRef = useRef<string | null>(null);
  const offeredInitial = useRef(false);
  const joinedRef = useRef(false);
  const nameRef = useRef("");
  const lobbyIds = useRef<Set<string>>(new Set());
  const intentionalClose = useRef(false);
  const localRef = useRef<MediaStream | null>(null);
  const screenRef = useRef<MediaStream | null>(null);
  const stateRef = useRef({ mic: true, cam: true });
  const optsRef = useRef(opts);
  optsRef.current = opts;
  participantsRef.current = participants;
  remoteRef.current = remoteStreams;
  codeRef.current = code;

  // --- Local media ------------------------------------------------------------------------------
  const startMedia = useCallback(async () => {
    if (localRef.current) return localRef.current;
    let stream: MediaStream | null = null;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true },
        video: { width: { ideal: 1280 }, height: { ideal: 720 } },
      });
    } catch {
      try {
        stream = await navigator.mediaDevices.getUserMedia({ audio: true });
        setMediaError("media.noCamera");
        setCam(false);
        stateRef.current.cam = false;
      } catch {
        stream = new MediaStream();
        setMediaError("media.noDevices");
        setCam(false);
        setMic(false);
        stateRef.current = { mic: false, cam: false };
      }
    }
    localRef.current = stream;
    setLocalStream(stream);
    return stream;
  }, []);

  const send = useCallback((msg: object) => {
    if (ws.current?.readyState === WebSocket.OPEN) ws.current.send(JSON.stringify(msg));
  }, []);

  const announceMedia = useCallback(() => {
    send({ type: "media", mic: stateRef.current.mic, cam: stateRef.current.cam, screen: !!screenRef.current });
  }, [send]);

  const toggleMic = useCallback(() => {
    const next = !stateRef.current.mic;
    localRef.current?.getAudioTracks().forEach((t) => (t.enabled = next));
    stateRef.current.mic = next;
    setMic(next);
    announceMedia();
  }, [announceMedia]);

  const toggleCam = useCallback(() => {
    const next = !stateRef.current.cam;
    if (next && !localRef.current?.getVideoTracks().length) {
      optsRef.current.onToast(tr("media.cameraUnavailable"));
      return;
    }
    localRef.current?.getVideoTracks().forEach((t) => (t.enabled = next));
    stateRef.current.cam = next;
    setCam(next);
    announceMedia();
  }, [announceMedia]);

  const outgoingVideo = () => screenRef.current?.getVideoTracks()[0] ?? localRef.current?.getVideoTracks()[0] ?? null;
  const outgoingAudio = () => localRef.current?.getAudioTracks()[0] ?? null;

  const replaceVideoEverywhere = useCallback(() => {
    const track = outgoingVideo();
    for (const { pc } of peers.current.values())
      for (const t of pc.getTransceivers())
        if (t.receiver.track.kind === "video" && t.sender) void t.sender.replaceTrack(track).catch(() => {});
  }, []);

  const stopScreen = useCallback(() => {
    screenRef.current?.getTracks().forEach((t) => t.stop());
    screenRef.current = null;
    setScreenStream(null);
    replaceVideoEverywhere();
    announceMedia();
  }, [announceMedia, replaceVideoEverywhere]);

  const toggleScreen = useCallback(async () => {
    if (screenRef.current) return stopScreen();
    try {
      const s = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: false });
      screenRef.current = s;
      setScreenStream(s);
      s.getVideoTracks()[0]?.addEventListener("ended", stopScreen);
      replaceVideoEverywhere();
      announceMedia();
    } catch {
      /* cancelled by the user */
    }
  }, [announceMedia, replaceVideoEverywhere, stopScreen]);

  // --- WebRTC -----------------------------------------------------------------------------------
  const closePeer = useCallback((id: string) => {
    const p = peers.current.get(id);
    if (!p) return;
    p.pc.close();
    peers.current.delete(id);
    setRemoteStreams((s) => {
      const n = { ...s };
      delete n[id];
      return n;
    });
  }, []);

  const closeAllPeers = useCallback(() => {
    for (const id of [...peers.current.keys()]) closePeer(id);
  }, [closePeer]);

  const getPeer = useCallback(
    (id: string, initiator: boolean): Peer => {
      const existing = peers.current.get(id);
      if (existing) return existing;
      const pc = new RTCPeerConnection({ iceServers: ice.current });
      const stream = new MediaStream();
      const peer: Peer = { pc, stream, pending: [] };
      peers.current.set(id, peer);
      if (initiator) {
        pc.addTransceiver("audio", { direction: "sendrecv" }).sender.replaceTrack(outgoingAudio()).catch(() => {});
        pc.addTransceiver("video", { direction: "sendrecv" }).sender.replaceTrack(outgoingVideo()).catch(() => {});
      }
      pc.ontrack = (e) => {
        if (!stream.getTracks().includes(e.track)) stream.addTrack(e.track);
        setRemoteStreams((s) => ({ ...s, [id]: stream }));
      };
      pc.onicecandidate = (e) => {
        if (e.candidate) send({ type: "signal", to: id, data: { candidate: e.candidate.toJSON() } });
      };
      pc.onconnectionstatechange = () => {
        if (pc.connectionState === "failed") pc.restartIce();
      };
      return peer;
    },
    [send],
  );

  const offerTo = useCallback(
    async (id: string) => {
      const { pc } = getPeer(id, true);
      const offer = await pc.createOffer();
      await pc.setLocalDescription(offer);
      send({ type: "signal", to: id, data: { sdp: pc.localDescription!.toJSON() } });
    },
    [getPeer, send],
  );

  const onSignal = useCallback(
    async (from: string, data: Signal) => {
      if (data.sdp) {
        // Offers come once per pair: a new one means that participant reconnected (a fresh connection).
        if (data.sdp.type === "offer" && peers.current.has(from)) closePeer(from);
        const peer = getPeer(from, false);
        const { pc } = peer;
        if (data.sdp.type === "offer") {
          await pc.setRemoteDescription(data.sdp);
          // Answer by also sending our media over the transceivers the offer brings.
          for (const t of pc.getTransceivers()) {
            const kind = t.receiver.track.kind;
            t.direction = "sendrecv";
            void t.sender.replaceTrack(kind === "audio" ? outgoingAudio() : outgoingVideo()).catch(() => {});
          }
          const answer = await pc.createAnswer();
          await pc.setLocalDescription(answer);
          send({ type: "signal", to: from, data: { sdp: pc.localDescription!.toJSON() } });
        } else if (data.sdp.type === "answer" && pc.signalingState === "have-local-offer") {
          await pc.setRemoteDescription(data.sdp);
        }
        for (const c of peer.pending.splice(0)) await pc.addIceCandidate(c).catch(() => {});
      } else if (data.candidate) {
        const peer = peers.current.get(from);
        if (!peer) return;
        if (peer.pc.remoteDescription) await peer.pc.addIceCandidate(data.candidate).catch(() => {});
        else peer.pending.push(data.candidate);
      }
    },
    [closePeer, getPeer, send],
  );

  // --- Signalling -------------------------------------------------------------------------------
  // --- Transcription ----------------------------------------------------------------------------
  const stopRecorder = useCallback(async () => {
    const r = recorder.current;
    recorder.current = null;
    await r?.stop();
  }, []);

  const startRecorder = useCallback((grant: RecorderGrant) => {
    void recorder.current?.stop();
    recorder.current = null;
    const track = localRef.current?.getAudioTracks()[0];
    if (!track || !canRecord()) {
      optsRef.current.onToast(trx(track ? "rec.unsupported" : "rec.noMic"));
      return;
    }
    const r = new TranscriptRecorder(track, grant, (key) => {
      if (recorder.current === r) recorder.current = null;
      setTranscript((t) => (t ? { ...t, recording: false } : t));
      optsRef.current.onToast(trx(key === "rec.unsupported" ? "rec.unsupported" : "rec.expired"));
    });
    recorder.current = r;
    r.start();
    if (spaceRef.current) r.pause();
  }, []);

  /** Agree (or not) to have one's own voice transcribed; can be changed during the call. */
  const consentTranscript = useCallback(
    (allow: boolean) => {
      send({ type: "transcript_consent", allow });
      if (!allow) {
        void stopRecorder();
        setTranscript((t) => (t ? { ...t, consent: false, recording: false } : t));
      }
    },
    [send, stopRecorder],
  );

  // Breakout rooms aren't transcribed: recording pauses inside one.
  useEffect(() => {
    if (space.breakout) recorder.current?.pause();
    else recorder.current?.resume();
  }, [space.breakout]);

  // --- Recording (in the browser of the host who started it) -------------------------------------
  const recordingSources = useCallback((): RecSource[] => {
    const self = selfRef.current;
    return participantsRef.current.map((p) =>
      p.id === self
        ? { id: p.id, name: p.name, stream: screenRef.current ?? localRef.current, audio: localRef.current, cam: !!screenRef.current || stateRef.current.cam, include: true }
        : { id: p.id, name: p.name, stream: remoteRef.current[p.id] ?? null, cam: p.cam || p.screen, include: p.in_recording === true },
    );
  }, []);

  const stopCallRecorder = useCallback(async () => {
    const r = callRec.current;
    callRec.current = null;
    if (!r) return;
    await r.stop();
    optsRef.current.onToast(trl("rec.savedToDrive"));
  }, []);

  /** Agree (or not) to appear in the recording; can be changed during the call. */
  const recordingConsent = useCallback(
    (allow: boolean) => {
      send({ type: "recording_consent", allow });
      setRecording((r) => (r ? { ...r, consent: allow } : r));
    },
    [send],
  );

  const welcomed = useRef(false);
  const connectRef = useRef<(roomCode: string, transfer?: string) => void>(() => {});

  /** The connection dropped without anyone wanting it: try again with the resume token. */
  const scheduleReconnect = useCallback(() => {
    const r = reconnect.current;
    if (r.timer !== null) return;
    const delay = RECONNECT_DELAYS[r.attempt];
    if (delay === undefined) {
      r.attempt = 0;
      void stopCallRecorder();
      setRecording(null);
      setPhase("lost");
      return;
    }
    r.attempt += 1;
    setPhase("reconnecting");
    r.timer = window.setTimeout(() => {
      r.timer = null;
      connectRef.current(codeRef.current);
    }, delay);
  }, [stopCallRecorder]);

  const connect = useCallback(
    (roomCode: string, transfer?: string) => {
      const reconnecting = reconnect.current.attempt > 0;
      intentionalClose.current = false;
      offeredInitial.current = false;
      joinedRef.current = false;
      welcomed.current = false;
      if (!reconnecting) {
        spaceRef.current = null;
        setSpace({ breakout: null, name: null });
        setBreakouts([]);
        setRoster([]);
        setPhase("connecting");
      }
      const q = new URLSearchParams({ name: nameRef.current });
      if (transfer) q.set("transfer", transfer);
      const resume = readResume(roomCode);
      if (resume && !transfer) q.set("resume", resume);
      const guest = guestToken();
      if (guest) q.set("guest", guest);
      const sock = new WebSocket(wsUrl(`/api/meet/ws/${encodeURIComponent(roomCode)}?${q.toString()}`));
      ws.current = sock;

      sock.onmessage = (ev) => {
        let msg: ServerMsg;
        try {
          msg = JSON.parse(String(ev.data)) as ServerMsg;
        } catch {
          return;
        }
        switch (msg.type) {
          case "welcome":
            welcomed.current = true;
            if (reconnect.current.attempt > 0 && msg.state === "joined") optsRef.current.onToast(trl("live.reconnected"));
            reconnect.current.attempt = 0;
            selfRef.current = msg.self_id;
            setSelfId(msg.self_id);
            setRole(msg.role);
            setIsOwner(!!msg.owner);
            setRoom(msg.room);
            if (msg.resume_token) writeResume(roomCode, msg.resume_token);
            if (msg.state === "joined") {
              joinedRef.current = true;
              setPhase("joined");
              announceMedia();
              send({ type: "chat_history" });
            } else setPhase("waiting");
            break;
          case "admitted":
            joinedRef.current = true;
            setPhase("joined");
            announceMedia();
            send({ type: "chat_history" });
            break;
          case "role":
            setRole(msg.role);
            setIsOwner(msg.owner);
            break;
          case "muted":
            if (stateRef.current.mic) toggleMic();
            optsRef.current.onToast(trl("live.mutedBy", { name: msg.by }));
            break;
          case "chat_history": {
            const old: ChatMsg[] = msg.messages.map((c) => ({ from: "", name: c.name, text: c.text, at: c.at, kind: c.kind === "announce" ? "announce" : undefined }));
            const seen = new Set(old.map((c) => `${c.at}|${c.name}|${c.text}`));
            // Live messages that arrived meanwhile stay; repeated ones (already stored) don't.
            setChat((cur) => [...old, ...cur.filter((c) => c.kind === "system" || !seen.has(`${c.at}|${c.name}|${c.text}`))]);
            break;
          }
          case "recording":
            if (msg.active && msg.id) {
              const id = msg.id;
              const mine = !!msg.by_id && msg.by_id === selfRef.current;
              if (mine && callRec.current?.id !== id) {
                void callRec.current?.stop();
                const r = new CallRecorder(id, recordingSources, (err) => optsRef.current.onToast(trl("rec.uploadFailed", { error: err })));
                if (r.start()) callRec.current = r;
                else {
                  optsRef.current.onToast(trl("rec.unsupported"));
                  send({ type: "stop_recording" });
                }
              }
              setRecording((r) => ({ id, by: msg.by ?? "", mine, consent: mine ? true : r?.id === id ? r.consent : null }));
            } else {
              void stopCallRecorder();
              setRecording(null);
            }
            break;
          case "participants": {
            setParticipants(msg.participants);
            if (joinedRef.current && !offeredInitial.current) {
              offeredInitial.current = true;
              for (const p of msg.participants) if (p.id !== selfRef.current) void offerTo(p.id).catch(() => {});
            }
            // Whoever is no longer in the list: close their connection.
            const ids = new Set(msg.participants.map((p) => p.id));
            for (const id of [...peers.current.keys()]) if (!ids.has(id)) closePeer(id);
            break;
          }
          case "lobby": {
            const fresh = msg.waiting.filter((w) => !lobbyIds.current.has(w.id));
            lobbyIds.current = new Set(msg.waiting.map((w) => w.id));
            setLobby(msg.waiting);
            if (fresh.length) {
              chime();
              optsRef.current.onToast(
                fresh.length === 1 ? tr("live.wantsToJoin", { name: fresh[0].name }) : tr("live.manyWantToJoin", { count: fresh.length }),
              );
            }
            break;
          }
          case "denied":
            intentionalClose.current = true;
            writeResume(roomCode, null);
            setBanned(!!msg.banned);
            setDeniedReason(msg.reason ?? null);
            setPhase("denied");
            sock.close();
            break;
          case "kicked":
            intentionalClose.current = true;
            writeResume(roomCode, null);
            setBanned(!!msg.banned);
            void stopCallRecorder();
            setRecording(null);
            void stopRecorder();
            setTranscript(null);
            setPhase("kicked");
            closeAllPeers();
            sock.close();
            break;
          case "moved":
            // Transferred to another room: camera and microphone are kept; joins directly with the token.
            intentionalClose.current = true;
            writeResume(roomCode, null);
            void stopCallRecorder();
            setRecording(null);
            void stopRecorder();
            setTranscript(null);
            closeAllPeers();
            sock.close();
            setParticipants([]);
            setLobby([]);
            lobbyIds.current = new Set();
            setChat([]);
            setCode(msg.code);
            optsRef.current.onMoved(msg.code);
            optsRef.current.onToast(tr("live.moved"));
            connect(msg.code, msg.token);
            break;
          case "peer_left":
            closePeer(msg.id);
            break;
          case "space": {
            // Breakout room change within the same call: connections of the previous space are closed
            // and, with the next participant list, offers are made to those in the new one (same as when joining).
            const changed = spaceRef.current !== msg.breakout;
            spaceRef.current = msg.breakout;
            setSpace({ breakout: msg.breakout, name: msg.name });
            if (!changed) break;
            closeAllPeers();
            offeredInitial.current = false;
            const label = msg.breakout ? tr("live.inBreakout", { name: msg.name ?? "" }) : tr("live.backToMain");
            setChat([{ from: "", name: "", text: label, at: Date.now() / 1000, kind: "system" }]);
            // Back in the main room: its stored chat comes back.
            if (!msg.breakout) send({ type: "chat_history" });
            optsRef.current.onToast(label);
            break;
          }
          case "breakouts":
            setBreakouts(msg.breakouts);
            setRoster(msg.roster);
            break;
          case "announce":
            setChat((c) => [...c, { from: msg.from, name: msg.name, text: msg.text, at: msg.at, kind: "announce" }]);
            if (msg.from !== selfRef.current) {
              chime();
              optsRef.current.onToast(tr("live.announcement", { name: msg.name, text: msg.text }));
            }
            break;
          case "signal":
            void onSignal(msg.from, msg.data).catch(() => {});
            break;
          case "chat":
            setChat((c) => [...c, { from: msg.from, name: msg.name, text: msg.text, at: msg.at }]);
            break;
          case "transcript":
            if (msg.active && msg.id) {
              const id = msg.id;
              setTranscript((t) => (t?.id === id ? t : { id, by: msg.by ?? "", consent: null, recording: false }));
            } else {
              void stopRecorder();
              setTranscript(null);
            }
            break;
          case "transcript_grant":
            startRecorder({ token: msg.token, startedAt: msg.started_at, serverNow: msg.server_now });
            setTranscript((t) => (t ? { ...t, consent: true, recording: !!recorder.current } : t));
            break;
          case "error":
            optsRef.current.onToast(msg.message);
            break;
        }
      };
      sock.onclose = () => {
        if (ws.current !== sock) return;
        if (!intentionalClose.current) {
          closeAllPeers();
          void stopRecorder();
          setTranscript(null);
          // Someone who was in the call (or reconnecting) tries again; a first connection that never
          // got in doesn't (wrong link, blocked).
          if (welcomed.current || reconnect.current.attempt > 0) scheduleReconnect();
          else setPhase("lost");
        }
      };
    },
    [announceMedia, closeAllPeers, closePeer, offerTo, onSignal, recordingSources, scheduleReconnect, send, startRecorder, stopCallRecorder, stopRecorder, toggleMic],
  );
  connectRef.current = connect;

  const join = useCallback(
    async (name: string) => {
      nameRef.current = name.trim() || tr("live.guest");
      await startMedia();
      try {
        ice.current = (await api.ice()).ice_servers;
      } catch {
        ice.current = [];
      }
      connect(code);
    },
    [code, connect, startMedia],
  );

  const rejoin = useCallback(async () => {
    await startMedia();
    connect(code);
  }, [code, connect, startMedia]);

  const leave = useCallback(() => {
    void stopRecorder();
    void stopCallRecorder();
    setRecording(null);
    setTranscript(null);
    intentionalClose.current = true;
    const r = reconnect.current;
    if (r.timer !== null) window.clearTimeout(r.timer);
    r.timer = null;
    r.attempt = 0;
    writeResume(codeRef.current, null);
    send({ type: "leave" });
    ws.current?.close();
    closeAllPeers();
    setParticipants([]);
    setLobby([]);
    setPhase("left");
  }, [closeAllPeers, send, stopCallRecorder, stopRecorder]);

  const stopMedia = useCallback(() => {
    localRef.current?.getTracks().forEach((t) => t.stop());
    screenRef.current?.getTracks().forEach((t) => t.stop());
    localRef.current = null;
    screenRef.current = null;
    setLocalStream(null);
    setScreenStream(null);
  }, []);

  // Closing the tab while this browser records would cut the recording: the browser asks first.
  useEffect(() => {
    if (!recording?.mine) return;
    const onUnload = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", onUnload);
    return () => window.removeEventListener("beforeunload", onUnload);
  }, [recording?.mine]);

  useEffect(
    () => () => {
      intentionalClose.current = true;
      if (reconnect.current.timer !== null) window.clearTimeout(reconnect.current.timer);
      void callRec.current?.stop();
      void recorder.current?.stop();
      ws.current?.close();
      for (const p of peers.current.values()) p.pc.close();
      localRef.current?.getTracks().forEach((t) => t.stop());
      screenRef.current?.getTracks().forEach((t) => t.stop());
    },
    [],
  );

  return {
    code,
    phase,
    selfId,
    role,
    room,
    participants,
    lobby,
    chat,
    remoteStreams,
    deniedReason,
    banned,
    isOwner,
    space,
    breakouts,
    roster,
    localStream,
    screenStream,
    mic,
    cam,
    mediaError,
    startMedia,
    stopMedia,
    toggleMic,
    toggleCam,
    toggleScreen,
    join,
    rejoin,
    leave,
    sendChat: (text: string) => send({ type: "chat", text }),
    admit: (id: string) => send({ type: "admit", id }),
    admitAll: () => send({ type: "admit_all" }),
    deny: (id: string, ban = false) => send({ type: "deny", id, ban }),
    move: (id: string, to: string) => send({ type: "move", id, code: to }),
    kick: (id: string, ban = false) => send({ type: "kick", id, ban }),
    mute: (id: string) => send({ type: "mute", id }),
    setCohost: (id: string, on: boolean) => send({ type: "set_cohost", id, on }),
    createBreakout: (name: string, take?: string) => send({ type: "create_breakout", name, take: take ?? null }),
    renameBreakout: (id: string, name: string) => send({ type: "rename_breakout", id, name }),
    closeBreakout: (id: string) => send({ type: "close_breakout", id }),
    closeAllBreakouts: () => send({ type: "close_all_breakouts" }),
    assign: (id: string, breakout: string | null, withMe = false) => send({ type: "assign", id, breakout, with_me: withMe }),
    go: (breakout: string | null) => send({ type: "go", breakout }),
    announce: (text: string) => send({ type: "announce", text }),
    transcript,
    startTranscript: (template: string, language: string) => send({ type: "start_transcript", template, language }),
    stopTranscript: () => send({ type: "stop_transcript" }),
    consentTranscript,
    recording,
    startRecording: () => send({ type: "start_recording" }),
    stopRecording: () => send({ type: "stop_recording" }),
    recordingConsent,
  };
}

export type Meeting = ReturnType<typeof useMeeting>;
