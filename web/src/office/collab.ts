// Colaboración en tiempo real: proveedor Yjs propio sobre /api/office/{id}/ws (protocolo y-sync + awareness).
// Reconecta solo (con espera creciente), deja los cambios hechos sin conexión en el Y.Doc y los envía al volver
// (paso 1/2 de la sincronización), y gestiona las «épocas» (al restaurar una versión, todos recargan).
import { useEffect, useState, useSyncExternalStore } from "react";
import * as Y from "yjs";
import * as syncProtocol from "y-protocols/sync";
import * as awarenessProtocol from "y-protocols/awareness";
import * as encoding from "lib0/encoding";
import * as decoding from "lib0/decoding";
import { colorFor } from "../lib/format";

export type CollabRole = "viewer" | "commenter" | "editor" | "owner";
export type CollabStatus = "connecting" | "online" | "offline";

export type CollabState = {
  status: CollabStatus;
  /** Ya se recibió el contenido del servidor al menos una vez. */
  synced: boolean;
  role: CollabRole | null;
  epoch: string;
  /** Versión de Drive de la última compactación. */
  version: number;
  /** Momento (ms) del último cambio confirmado por el servidor. */
  savedAt: number | null;
  /** Hay cambios locales sin confirmar. */
  saving: boolean;
  /** Motivo si el servidor cerró por falta de permiso. */
  denied: string | null;
  /** Cambia cada vez que se sustituye el Y.Doc (restaurar una versión). */
  generation: number;
};

export type CollabUser = { name: string; email: string; color?: string };
export type ControlMessage = { t: string; [k: string]: unknown };

const MSG_SYNC = 0;
const MSG_AWARENESS = 1;
const MSG_AUTH = 2;
const MSG_CONTROL = 100;

/** Color estable de una persona (para cursores y avatares). */
export function userColor(email: string): string {
  return colorFor(email);
}

export class OfficeProvider {
  doc: Y.Doc;
  awareness: awarenessProtocol.Awareness;
  readonly itemId: string;
  private ws: WebSocket | null = null;
  private user: CollabUser;
  private destroyed = false;
  private retries = 0;
  private retryTimer: number | null = null;
  private pingTimer: number | null = null;
  private pending = 0;
  private listeners = new Set<() => void>();
  private controlListeners = new Set<(m: ControlMessage) => void>();
  private _state: CollabState = { status: "connecting", synced: false, role: null, epoch: "", version: 0, savedAt: null, saving: false, denied: null, generation: 0 };

  constructor(itemId: string, user: CollabUser) {
    this.itemId = itemId;
    this.user = user;
    this.doc = new Y.Doc();
    this.awareness = new awarenessProtocol.Awareness(this.doc);
    this.bindDoc();
    window.addEventListener("online", this.onOnline);
    window.addEventListener("beforeunload", this.onUnload);
    this.connect();
  }

  get state(): CollabState {
    return this._state;
  }

  private set(p: Partial<CollabState>) {
    this._state = { ...this._state, ...p };
    this.listeners.forEach((l) => l());
  }

  subscribe = (l: () => void) => {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  };

  /** Mensajes de control del servidor: `comments`, `meta`, `version`, `reset`, `role`… */
  onControl(l: (m: ControlMessage) => void): () => void {
    this.controlListeners.add(l);
    return () => this.controlListeners.delete(l);
  }

  /** Envía un mensaje de control (p. ej. `{t: "preview", text}` o `{t: "meta"}`). */
  sendControl(m: ControlMessage) {
    const enc = encoding.createEncoder();
    encoding.writeVarUint(enc, MSG_CONTROL);
    encoding.writeVarString(enc, JSON.stringify(m));
    this.send(encoding.toUint8Array(enc));
  }

  get canEdit() {
    return this._state.role === "editor" || this._state.role === "owner";
  }
  get canComment() {
    return this.canEdit || this._state.role === "commenter";
  }

  private bindDoc() {
    this.doc.on("update", this.onDocUpdate);
    this.awareness.on("update", this.onAwarenessUpdate);
    this.awareness.setLocalStateField("user", { name: this.user.name || this.user.email, email: this.user.email, color: this.user.color ?? userColor(this.user.email) });
  }

  private onDocUpdate = (update: Uint8Array, origin: unknown) => {
    if (origin === this) return;
    if (!this.canEdit && this._state.role !== null) return;
    const enc = encoding.createEncoder();
    encoding.writeVarUint(enc, MSG_SYNC);
    syncProtocol.writeUpdate(enc, update);
    if (this.send(encoding.toUint8Array(enc))) this.pending++;
    this.set({ saving: true });
  };

  private onAwarenessUpdate = ({ added, updated, removed }: { added: number[]; updated: number[]; removed: number[] }, origin: unknown) => {
    if (origin === this) return;
    const changed = added.concat(updated, removed);
    const enc = encoding.createEncoder();
    encoding.writeVarUint(enc, MSG_AWARENESS);
    encoding.writeVarUint8Array(enc, awarenessProtocol.encodeAwarenessUpdate(this.awareness, changed));
    this.send(encoding.toUint8Array(enc));
  };

  private send(data: Uint8Array): boolean {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(data);
      return true;
    }
    return false;
  }

  private url() {
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    const epoch = this._state.epoch ? `?epoch=${encodeURIComponent(this._state.epoch)}` : "";
    return `${proto}//${location.host}/api/office/${encodeURIComponent(this.itemId)}/ws${epoch}`;
  }

  private connect() {
    if (this.destroyed) return;
    this.set({ status: "connecting" });
    const ws = new WebSocket(this.url());
    ws.binaryType = "arraybuffer";
    this.ws = ws;
    ws.onopen = () => {
      this.retries = 0;
      this.set({ status: "online", denied: null });
      // Paso 1: lo que tengo; el servidor responde con lo que me falta (y me pide lo suyo).
      const enc = encoding.createEncoder();
      encoding.writeVarUint(enc, MSG_SYNC);
      syncProtocol.writeSyncStep1(enc, this.doc);
      ws.send(encoding.toUint8Array(enc));
      if (this.awareness.getLocalState() !== null) {
        const a = encoding.createEncoder();
        encoding.writeVarUint(a, MSG_AWARENESS);
        encoding.writeVarUint8Array(a, awarenessProtocol.encodeAwarenessUpdate(this.awareness, [this.doc.clientID]));
        ws.send(encoding.toUint8Array(a));
      }
      this.pingTimer = window.setInterval(() => this.sendControl({ t: "ping" }), 25000);
    };
    ws.onmessage = (ev) => this.onMessage(new Uint8Array(ev.data as ArrayBuffer));
    ws.onclose = () => {
      if (this.pingTimer) window.clearInterval(this.pingTimer);
      this.pingTimer = null;
      if (this.ws !== ws) return;
      this.ws = null;
      // Los demás dejan de verme; los cambios pendientes se envían al reconectar.
      awarenessProtocol.removeAwarenessStates(
        this.awareness,
        Array.from(this.awareness.getStates().keys()).filter((c) => c !== this.doc.clientID),
        this,
      );
      this.pending = 0;
      if (this.destroyed) return;
      this.set({ status: "offline", saving: this._state.saving });
      if (this._state.denied) return;
      const wait = Math.min(10000, 400 * 2 ** this.retries++) * (0.75 + Math.random() / 2);
      this.retryTimer = window.setTimeout(() => this.connect(), wait);
    };
  }

  private onMessage(data: Uint8Array) {
    const dec = decoding.createDecoder(data);
    const type = decoding.readVarUint(dec);
    switch (type) {
      case MSG_SYNC: {
        const enc = encoding.createEncoder();
        encoding.writeVarUint(enc, MSG_SYNC);
        const kind = syncProtocol.readSyncMessage(dec, enc, this.doc, this);
        if (encoding.length(enc) > 1) {
          // Respuesta al paso 1 del servidor: lo que hice sin conexión.
          const out = encoding.toUint8Array(enc);
          if (this.canEdit) {
            const hasChanges = out.length > 6;
            this.send(out);
            if (hasChanges) this.pending++;
          }
        }
        if (kind === syncProtocol.messageYjsSyncStep2 && !this._state.synced) this.set({ synced: true });
        if (kind === syncProtocol.messageYjsSyncStep2 && this.pending === 0) this.set({ saving: false });
        break;
      }
      case MSG_AWARENESS:
        awarenessProtocol.applyAwarenessUpdate(this.awareness, decoding.readVarUint8Array(dec), this);
        break;
      case MSG_AUTH: {
        decoding.readVarUint(dec);
        const reason = decoding.readVarString(dec);
        if (reason.startsWith("Ya no")) this.set({ denied: reason });
        break;
      }
      case MSG_CONTROL: {
        const m = JSON.parse(decoding.readVarString(dec)) as ControlMessage;
        this.onControlMessage(m);
        break;
      }
    }
  }

  private onControlMessage(m: ControlMessage) {
    switch (m.t) {
      case "hello":
        this.set({ role: m.role as CollabRole, epoch: String(m.epoch), version: Number(m.version) });
        break;
      case "saved":
        this.pending = Math.max(0, this.pending - 1);
        this.set({ savedAt: Date.now(), saving: this.pending > 0 });
        break;
      case "version":
        this.set({ version: Number(m.version) });
        break;
      case "role":
        this.set({ role: m.role as CollabRole });
        break;
      case "reset":
        this.reset(String(m.epoch), Number(m.version));
        break;
    }
    this.controlListeners.forEach((l) => l(m));
  }

  /** Nueva época: se descarta la copia local y se vuelve a sincronizar desde cero. */
  private reset(epoch: string, version: number) {
    this.doc.off("update", this.onDocUpdate);
    this.awareness.off("update", this.onAwarenessUpdate);
    this.awareness.destroy();
    this.doc.destroy();
    this.doc = new Y.Doc();
    this.awareness = new awarenessProtocol.Awareness(this.doc);
    this.bindDoc();
    this.pending = 0;
    this.set({ epoch, version, synced: false, saving: false, generation: this._state.generation + 1 });
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    if (this.retryTimer) window.clearTimeout(this.retryTimer);
    this.connect();
  }

  private onOnline = () => {
    if (!this.ws && !this.destroyed) {
      if (this.retryTimer) window.clearTimeout(this.retryTimer);
      this.retries = 0;
      this.connect();
    }
  };

  private onUnload = () => {
    awarenessProtocol.removeAwarenessStates(this.awareness, [this.doc.clientID], "unload");
  };

  destroy() {
    this.destroyed = true;
    window.removeEventListener("online", this.onOnline);
    window.removeEventListener("beforeunload", this.onUnload);
    if (this.retryTimer) window.clearTimeout(this.retryTimer);
    if (this.pingTimer) window.clearInterval(this.pingTimer);
    awarenessProtocol.removeAwarenessStates(this.awareness, [this.doc.clientID], "destroy");
    this.doc.off("update", this.onDocUpdate);
    this.ws?.close();
    this.ws = null;
    this.awareness.destroy();
    this.doc.destroy();
    this.listeners.clear();
    this.controlListeners.clear();
  }
}

/** Abre la colaboración de un documento mientras el componente está montado. */
export function useCollab(itemId: string, user: CollabUser | null): { provider: OfficeProvider | null; state: CollabState | null } {
  const [provider, setProvider] = useState<OfficeProvider | null>(null);
  useEffect(() => {
    if (!user) return;
    const p = new OfficeProvider(itemId, user);
    setProvider(p);
    return () => {
      p.destroy();
      setProvider(null);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [itemId, user?.email]);
  const state = useSyncExternalStore(
    (l) => (provider ? provider.subscribe(l) : () => {}),
    () => provider?.state ?? null,
  );
  return { provider, state };
}

export type Peer = { clientId: number; name: string; email: string; color: string; self: boolean };

/** Personas con el documento abierto (una por persona, aunque tenga varias pestañas). */
export function usePeers(provider: OfficeProvider | null, generation = 0): Peer[] {
  const [peers, setPeers] = useState<Peer[]>([]);
  useEffect(() => {
    if (!provider) return;
    const aw = provider.awareness;
    const update = () => {
      const seen = new Set<string>();
      const out: Peer[] = [];
      aw.getStates().forEach((st, clientId) => {
        const u = (st as { user?: { name?: string; email?: string; color?: string } }).user;
        if (!u?.email) return;
        const self = clientId === provider.doc.clientID;
        const key = u.email + (self ? ":self" : "");
        if (seen.has(u.email) && !self) return;
        seen.add(key);
        out.push({ clientId, name: u.name || u.email, email: u.email, color: u.color || userColor(u.email), self });
      });
      setPeers(out);
    };
    update();
    aw.on("change", update);
    return () => aw.off("change", update);
  }, [provider, generation]);
  return peers;
}
