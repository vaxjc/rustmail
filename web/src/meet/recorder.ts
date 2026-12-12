// Records this participant's own microphone for the meeting transcript and uploads it in chunks.
//
// - Only one's own voice: each browser uploads its own mic, so every chunk already knows who spoke.
// - A simple voice detector (energy over an adaptive noise floor) marks when the person speaks: those
//   intervals feed the talk-time charts, and a chunk without speech isn't uploaded at all.
// - Chunks last 15–60 s and are cut in a pause, so words aren't split. Each one is a complete file
//   (the recorder restarts), so the server can transcribe it on its own.
// - A muted microphone records silence: nothing is uploaded while muted.

const MIN_CHUNK_MS = 15_000;
const MAX_CHUNK_MS = 60_000;
/** A pause this long allows cutting the chunk. */
const CUT_PAUSE_MS = 700;
/** Speech keeps "on" this long after the voice drops (avoids chopping words). */
const HANGOVER_MS = 350;
/** Shorter blips aren't speech (a cough, a click). */
const MIN_SPEECH_MS = 250;
const TICK_MS = 50;

export type RecorderGrant = { token: string; startedAt: number; serverNow: number };

function pickMime(): string {
  const options = ["audio/webm;codecs=opus", "audio/webm", "audio/mp4", "audio/ogg;codecs=opus"];
  for (const m of options) if (typeof MediaRecorder !== "undefined" && MediaRecorder.isTypeSupported?.(m)) return m;
  return "";
}

export function canRecord(): boolean {
  return typeof MediaRecorder !== "undefined" && typeof AudioContext !== "undefined" && pickMime() !== "";
}

export class TranscriptRecorder {
  private track: MediaStreamTrack;
  private grant: RecorderGrant;
  /** Server clock minus ours, so chunk times match the transcript's. */
  private skew: number;
  private onFatal: (msg: string) => void;
  private ctx: AudioContext | null = null;
  private analyser: AnalyserNode | null = null;
  private timer: number | null = null;
  private rec: MediaRecorder | null = null;
  private parts: Blob[] = [];
  private chunkStart = 0;
  private talk: [number, number][] = [];
  private speakingSince: number | null = null;
  private lastVoice = 0;
  private floor = 0.004;
  private paused = false;
  private stopped = false;
  private mime = pickMime();
  private uploads: Promise<void>[] = [];

  constructor(track: MediaStreamTrack, grant: RecorderGrant, onFatal: (msg: string) => void) {
    this.track = track;
    this.grant = grant;
    this.skew = grant.serverNow - Date.now();
    this.onFatal = onFatal;
  }

  /** Milliseconds since the transcription started, by the server's clock. */
  private now(): number {
    return Date.now() + this.skew - this.grant.startedAt;
  }

  start() {
    if (this.stopped || this.ctx) return;
    this.ctx = new AudioContext();
    const src = this.ctx.createMediaStreamSource(new MediaStream([this.track]));
    this.analyser = this.ctx.createAnalyser();
    this.analyser.fftSize = 1024;
    src.connect(this.analyser);
    void this.ctx.resume().catch(() => {});
    this.timer = window.setInterval(() => this.tick(), TICK_MS);
    this.begin();
  }

  /** In a breakout room: the current chunk is closed and nothing is recorded until `resume`. */
  pause() {
    if (this.paused || this.stopped) return;
    this.paused = true;
    this.cut();
  }

  resume() {
    if (!this.paused || this.stopped) return;
    this.paused = false;
    this.begin();
  }

  /** Stops and uploads what's left. Resolves when the uploads finish. */
  async stop(): Promise<void> {
    if (this.stopped) return;
    this.stopped = true;
    if (this.timer != null) window.clearInterval(this.timer);
    this.timer = null;
    await this.cut();
    void this.ctx?.close().catch(() => {});
    this.ctx = null;
    await Promise.allSettled(this.uploads);
  }

  private begin() {
    if (this.paused || this.stopped || this.track.readyState === "ended") return;
    this.parts = [];
    this.talk = [];
    this.speakingSince = null;
    this.chunkStart = this.now();
    try {
      this.rec = new MediaRecorder(new MediaStream([this.track]), this.mime ? { mimeType: this.mime, audioBitsPerSecond: 32_000 } : undefined);
    } catch {
      this.rec = null;
      this.onFatal("rec.unsupported");
      return;
    }
    this.rec.ondataavailable = (e) => {
      if (e.data.size) this.parts.push(e.data);
    };
    this.rec.start();
  }

  private level(): number {
    if (!this.analyser) return 0;
    const buf = new Float32Array(this.analyser.fftSize);
    this.analyser.getFloatTimeDomainData(buf);
    let sum = 0;
    for (const x of buf) sum += x * x;
    return Math.sqrt(sum / buf.length);
  }

  private tick() {
    if (this.paused || !this.rec) return;
    const t = this.now();
    const rms = this.track.enabled ? this.level() : 0;
    // The noise floor follows quiet moments quickly and loud ones slowly.
    this.floor = rms < this.floor ? this.floor * 0.9 + rms * 0.1 : this.floor * 0.999 + rms * 0.001;
    const voice = rms > Math.max(0.012, this.floor * 3);
    if (voice) {
      this.lastVoice = t;
      if (this.speakingSince == null) this.speakingSince = t;
    } else if (this.speakingSince != null && t - this.lastVoice > HANGOVER_MS) {
      this.endSpeech(this.lastVoice + HANGOVER_MS / 2);
    }
    const len = t - this.chunkStart;
    const quiet = this.speakingSince == null && t - this.lastVoice > CUT_PAUSE_MS;
    if ((len >= MIN_CHUNK_MS && quiet) || len >= MAX_CHUNK_MS) {
      void this.cut().then(() => this.begin());
    }
  }

  private endSpeech(end: number) {
    if (this.speakingSince == null) return;
    if (end - this.speakingSince >= MIN_SPEECH_MS) this.talk.push([this.speakingSince - this.chunkStart, end - this.chunkStart]);
    this.speakingSince = null;
  }

  /** Closes the current chunk and uploads it if there was speech. */
  private cut(): Promise<void> {
    const rec = this.rec;
    if (!rec) return Promise.resolve();
    this.rec = null;
    const end = this.now();
    if (this.speakingSince != null) this.endSpeech(end);
    const start = this.chunkStart;
    const talk = this.talk;
    const parts = this.parts;
    return new Promise<void>((resolve) => {
      rec.onstop = () => {
        const duration = Math.round(end - start);
        if (talk.length && duration > 0) {
          const blob = new Blob(parts, { type: rec.mimeType || this.mime || "audio/webm" });
          const up = this.upload(blob, Math.round(start), duration, talk);
          this.uploads.push(up);
          void up.finally(() => (this.uploads = this.uploads.filter((u) => u !== up)));
        }
        resolve();
      };
      try {
        rec.stop();
      } catch {
        resolve();
      }
    });
  }

  private async upload(blob: Blob, start: number, duration: number, talk: [number, number][]) {
    const clamp = (x: number) => Math.min(duration, Math.max(0, Math.round(x)));
    const ranges = talk.map(([a, b]) => `${clamp(a)}-${clamp(b)}`).join(",");
    const q = new URLSearchParams({ token: this.grant.token, start: String(start), duration: String(duration), talk: ranges });
    for (let attempt = 0; attempt < 3; attempt++) {
      try {
        const res = await fetch(`/api/meet/transcription/chunk?${q.toString()}`, {
          method: "POST",
          headers: { "Content-Type": (blob.type || "audio/webm").split(";")[0] },
          body: blob,
          credentials: "same-origin",
        });
        if (res.ok) return;
        if (res.status === 403) {
          this.stopped = true;
          this.onFatal("rec.expired");
          return;
        }
        if (res.status < 500) return; // Rejected (e.g. a chunk too long): the next one goes on.
      } catch {
        /* network: retry */
      }
      await new Promise((r) => window.setTimeout(r, 1500 * (attempt + 1)));
    }
  }
}
