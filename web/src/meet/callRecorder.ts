// Records the call in the host's browser: a grid of everyone's video drawn on a canvas plus the mixed
// audio, cut into pieces every few seconds and uploaded as they come. When it stops, the server joins
// the pieces into one file in the host's Drive.
//
// - Whoever declined to be recorded is left out: their tile shows only their name and their audio
//   isn't mixed in. Same for anyone who hasn't answered yet.
// - The pieces are uploaded in order, retrying while the server is unreachable (it may be restarting).

import { ApiError } from "../api";
import { meetLive } from "./liveApi";

/** `audio`: where the sound comes from when it isn't `stream` (one's own microphone while presenting). */
export type RecSource = { id: string; name: string; stream: MediaStream | null; audio?: MediaStream | null; cam: boolean; include: boolean };

const WIDTH = 1280;
const HEIGHT = 720;
const FPS = 15;
const SLICE_MS = 5000;
const RETRIES = 8;

function pickMime(): string {
  const options = ["video/webm;codecs=vp8,opus", "video/webm;codecs=vp9,opus", "video/webm"];
  for (const m of options) if (typeof MediaRecorder !== "undefined" && MediaRecorder.isTypeSupported?.(m)) return m;
  return "";
}

/** Whether this browser can record the call (WebM with a canvas and mixed audio). */
export function canRecordCall(): boolean {
  return typeof MediaRecorder !== "undefined" && typeof AudioContext !== "undefined" && typeof HTMLCanvasElement.prototype.captureStream === "function" && pickMime() !== "";
}

const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms));

function initials(name: string): string {
  return (
    name
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0]!.toUpperCase())
      .join("") || "?"
  );
}

export class CallRecorder {
  readonly id: string;
  private sources: () => RecSource[];
  private onFatal: (msg: string) => void;
  private canvas = document.createElement("canvas");
  private videos = new Map<string, HTMLVideoElement>();
  private ctx: AudioContext | null = null;
  private dest: MediaStreamAudioDestinationNode | null = null;
  private mixed = new Map<string, { track: string; node: MediaStreamAudioSourceNode }>();
  private rec: MediaRecorder | null = null;
  private timer: number | null = null;
  private seq = 0;
  private chain: Promise<void> = Promise.resolve();
  private failed = false;
  private stopping: Promise<void> | null = null;

  constructor(id: string, sources: () => RecSource[], onFatal: (msg: string) => void) {
    this.id = id;
    this.sources = sources;
    this.onFatal = onFatal;
  }

  start(): boolean {
    const mime = pickMime();
    if (!mime) return false;
    this.canvas.width = WIDTH;
    this.canvas.height = HEIGHT;
    this.ctx = new AudioContext();
    this.dest = this.ctx.createMediaStreamDestination();
    this.draw();
    const video = this.canvas.captureStream(FPS).getVideoTracks();
    const stream = new MediaStream([...video, ...this.dest.stream.getAudioTracks()]);
    const rec = new MediaRecorder(stream, { mimeType: mime, videoBitsPerSecond: 1_500_000, audioBitsPerSecond: 96_000 });
    rec.ondataavailable = (e) => {
      if (e.data.size > 0) this.upload(e.data);
    };
    this.rec = rec;
    rec.start(SLICE_MS);
    this.timer = window.setInterval(() => this.draw(), 1000 / FPS);
    return true;
  }

  private upload(blob: Blob) {
    const seq = this.seq++;
    this.chain = this.chain.then(async () => {
      if (this.failed) return;
      for (let attempt = 0; ; attempt++) {
        try {
          await meetLive.chunk(this.id, seq, blob);
          return;
        } catch (e) {
          // The recording is closed or too large: nothing more can be uploaded.
          if (e instanceof ApiError && [404, 409, 413].includes(e.status)) {
            this.failed = true;
            this.onFatal(e.message);
            void this.stop(false);
            return;
          }
          if (attempt >= RETRIES) {
            this.failed = true;
            this.onFatal(e instanceof Error ? e.message : String(e));
            return;
          }
          await sleep(Math.min(30_000, 1000 * 2 ** attempt));
        }
      }
    });
  }

  private videoFor(id: string, stream: MediaStream): HTMLVideoElement {
    let v = this.videos.get(id);
    if (!v) {
      v = document.createElement("video");
      v.muted = true;
      v.playsInline = true;
      this.videos.set(id, v);
    }
    if (v.srcObject !== stream) {
      v.srcObject = stream;
      void v.play().catch(() => {});
    }
    return v;
  }

  /** Mixes in the audio of those included and takes out the rest. */
  private syncAudio(list: RecSource[]) {
    if (!this.ctx || !this.dest) return;
    const want = new Map<string, MediaStreamTrack>();
    for (const s of list) {
      const t = s.include ? (s.audio ?? s.stream)?.getAudioTracks()[0] : undefined;
      if (t) want.set(s.id, t);
    }
    for (const [id, m] of this.mixed) {
      if (want.get(id)?.id !== m.track) {
        m.node.disconnect();
        this.mixed.delete(id);
      }
    }
    for (const [id, t] of want) {
      if (this.mixed.has(id)) continue;
      const node = this.ctx.createMediaStreamSource(new MediaStream([t]));
      node.connect(this.dest);
      this.mixed.set(id, { track: t.id, node });
    }
  }

  private draw() {
    const g = this.canvas.getContext("2d");
    if (!g) return;
    const list = this.sources();
    this.syncAudio(list);
    for (const id of [...this.videos.keys()]) {
      if (!list.some((s) => s.id === id && s.include && s.stream)) {
        this.videos.get(id)!.srcObject = null;
        this.videos.delete(id);
      }
    }
    g.fillStyle = "#111318";
    g.fillRect(0, 0, WIDTH, HEIGHT);
    const n = Math.max(1, list.length);
    const cols = Math.ceil(Math.sqrt(n));
    const rows = Math.ceil(n / cols);
    const gap = 8;
    const w = (WIDTH - gap * (cols + 1)) / cols;
    const h = (HEIGHT - gap * (rows + 1)) / rows;
    list.forEach((s, i) => {
      const x = gap + (i % cols) * (w + gap);
      const y = gap + Math.floor(i / cols) * (h + gap);
      g.fillStyle = "#202228";
      g.fillRect(x, y, w, h);
      const v = s.include && s.cam && s.stream?.getVideoTracks().length ? this.videoFor(s.id, s.stream) : null;
      if (v && v.videoWidth > 0) {
        // Fills the tile keeping the proportions (crops the edges).
        const scale = Math.max(w / v.videoWidth, h / v.videoHeight);
        const sw = w / scale;
        const sh = h / scale;
        g.drawImage(v, (v.videoWidth - sw) / 2, (v.videoHeight - sh) / 2, sw, sh, x, y, w, h);
      } else {
        const r = Math.min(w, h) / 5;
        g.fillStyle = s.include ? "#3b5bdb" : "#495057";
        g.beginPath();
        g.arc(x + w / 2, y + h / 2, r, 0, Math.PI * 2);
        g.fill();
        g.fillStyle = "#fff";
        g.font = `600 ${Math.round(r * 0.8)}px system-ui, sans-serif`;
        g.textAlign = "center";
        g.textBaseline = "middle";
        g.fillText(initials(s.name), x + w / 2, y + h / 2);
      }
      g.font = "500 18px system-ui, sans-serif";
      g.textAlign = "left";
      g.textBaseline = "bottom";
      g.fillStyle = "rgba(0,0,0,0.55)";
      const label = s.name;
      const tw = Math.min(w - 16, g.measureText(label).width + 16);
      g.fillRect(x + 8, y + h - 36, tw, 28);
      g.fillStyle = "#fff";
      g.fillText(label, x + 16, y + h - 13, w - 32);
    });
  }

  /** Stops recording, uploads what's left and (with `save`) asks the server to save it to Drive. */
  stop(save = true): Promise<void> {
    if (this.stopping) return this.stopping;
    this.stopping = (async () => {
      if (this.timer !== null) window.clearInterval(this.timer);
      this.timer = null;
      const rec = this.rec;
      if (rec && rec.state !== "inactive") {
        await new Promise<void>((resolve) => {
          rec.addEventListener("stop", () => resolve(), { once: true });
          rec.stop();
        });
      }
      rec?.stream.getTracks().forEach((t) => t.stop());
      await this.chain;
      for (const m of this.mixed.values()) m.node.disconnect();
      this.mixed.clear();
      for (const v of this.videos.values()) v.srcObject = null;
      this.videos.clear();
      void this.ctx?.close().catch(() => {});
      if (save && !this.failed) await meetLive.finish(this.id).catch(() => undefined);
    })();
    return this.stopping;
  }
}
