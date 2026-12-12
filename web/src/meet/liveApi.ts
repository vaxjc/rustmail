// Meet rooms' settings (co-hosts, bans, stored chat) and recordings saved to Drive.
import { ApiError, req, type Room } from "../api";

export type Cohost = { user_id: string; name: string; email: string; added_at: number };
export type Ban = { id: string; name: string; email: string | null; guest: boolean; created_at: number };
export type StoredChat = { id: number; call_id: string; kind: "chat" | "announce"; name: string; text: string; at: number };
export type RecordingStatus = "recording" | "saving" | "saved" | "failed" | "discarded";
export type MeetRecording = {
  id: string;
  room_code: string;
  title: string;
  status: RecordingStatus;
  size: number;
  started_at: number;
  ended_at: number | null;
  drive_item_id: string | null;
  error: string | null;
};
export type RoomPatch = { name?: string; lobby_enabled?: boolean; members_are_hosts?: boolean; chat_retention_days?: number };

const room = (code: string) => `/api/meet/rooms/${encodeURIComponent(code)}`;
const rec = (id: string) => `/api/meet/recordings/${encodeURIComponent(id)}`;

export const meetLive = {
  update: (code: string, b: RoomPatch) => req<{ room: Room }>("PATCH", room(code), b),
  people: (code: string) => req<{ cohosts: Cohost[]; bans: Ban[] }>("GET", `${room(code)}/people`),
  addCohost: (code: string, email: string) => req<{ ok: true }>("POST", `${room(code)}/cohosts`, { email }),
  removeCohost: (code: string, userId: string) => req<{ ok: true }>("DELETE", `${room(code)}/cohosts/${encodeURIComponent(userId)}`),
  removeBan: (code: string, id: string) => req<{ ok: true }>("DELETE", `${room(code)}/bans/${encodeURIComponent(id)}`),
  chat: (code: string, before?: number) => req<{ messages: StoredChat[] }>("GET", `${room(code)}/chat${before ? `?before=${before}` : ""}`),
  clearChat: (code: string) => req<{ ok: true }>("DELETE", `${room(code)}/chat`),
  recordings: () => req<{ recordings: MeetRecording[] }>("GET", "/api/meet/recordings"),
  finish: (id: string) => req<{ recording: MeetRecording }>("POST", `${rec(id)}/finish`),
  discard: (id: string) => req<{ ok: true }>("POST", `${rec(id)}/discard`),
  retry: (id: string) => req<{ recording: MeetRecording }>("POST", `${rec(id)}/retry`),
  /** Uploads a piece of the recording (WebM bytes as they come from the recorder). */
  async chunk(id: string, seq: number, data: Blob): Promise<void> {
    const res = await fetch(`${rec(id)}/chunks?seq=${seq}`, {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/octet-stream" },
      body: data,
    });
    if (!res.ok) {
      let msg = `Error ${res.status}`;
      try {
        const j = (await res.json()) as { error?: string };
        if (j.error) msg = j.error;
      } catch {
        /* non-JSON body */
      }
      throw new ApiError(res.status, msg);
    }
  },
};
