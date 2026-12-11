// Migración del correo existente a la Bóveda (y de vuelta). Todo el cifrado/descifrado ocurre aquí;
// el servidor solo recibe el resultado. Por tandas y reanudable: lo pendiente se vuelve a pedir siempre.
import PostalMime from "postal-mime";
import { decrypt, encryptBinary, sealEnvelope, toB64, type Envelope } from "./crypto";
import { vaultApi } from "./api";
import { indexEnvelope, requireUnlocked } from "./store";

export async function envelopeFromMime(raw: Uint8Array<ArrayBuffer>): Promise<{ env: Envelope; from: string; fromName?: string; at: number }> {
  const m = await PostalMime.parse(raw);
  const text = (m.text ?? (m.html ? new DOMParser().parseFromString(m.html, "text/html").body.textContent : "") ?? "").replace(/\s+/g, " ").trim();
  const at = m.date ? Math.floor(new Date(m.date).getTime() / 1000) : Math.floor(Date.now() / 1000);
  return {
    env: {
      v: 1,
      subject: m.subject ?? null,
      snippet: text.slice(0, 200),
      text: text.slice(0, 4000),
      attachments: (m.attachments ?? []).map((a, index) => ({
        index,
        filename: a.filename ?? null,
        content_type: a.mimeType ?? "application/octet-stream",
        size: typeof a.content === "string" ? a.content.length : a.content.byteLength,
      })),
    },
    from: m.from?.address ?? "",
    fromName: m.from?.name || undefined,
    at: Number.isFinite(at) ? at : Math.floor(Date.now() / 1000),
  };
}

export type Progress = { done: number; remaining: number; failed: number };

/**
 * Mueve tandas hasta terminar o hasta que `signal` se aborte. Un mensaje que falla se salta (cuenta en
 * `failed`) y se reintenta en la siguiente ejecución.
 */
export async function migrate(direction: "to" | "from", onProgress: (p: Progress) => void, signal: AbortSignal): Promise<Progress> {
  const u = requireUnlocked();
  const p: Progress = { done: 0, remaining: 0, failed: 0 };
  const skipped = new Set<string>();
  for (;;) {
    if (signal.aborted) break;
    const batch = await vaultApi.migration(direction, 10 + skipped.size);
    p.remaining = batch.remaining - skipped.size;
    onProgress({ ...p });
    const todo = batch.messages.filter((m) => !skipped.has(m.id));
    if (!todo.length) break;
    for (const m of todo) {
      if (signal.aborted) break;
      try {
        const r = await vaultApi.raw(m.id);
        if (direction === "to") {
          if (r.vault) continue;
          const info = await envelopeFromMime(r.data);
          const data = await encryptBinary(r.data, [u.publicKey]);
          const meta = await sealEnvelope(info.env, u.publicKey);
          await vaultApi.encryptMessage(m.id, toB64(data), meta);
          await indexEnvelope({ id: m.thread_id }, m.id, info.env, { from: info.from, fromName: info.fromName, at: info.at, folder: m.folder }).catch(() => {});
        } else {
          if (!r.vault) continue;
          const d = await decrypt(r.data, u.privateKey);
          await vaultApi.decryptMessage(m.id, toB64(d.data));
        }
        p.done++;
      } catch {
        skipped.add(m.id);
        p.failed++;
      }
      p.remaining = Math.max(0, p.remaining - 1);
      onProgress({ ...p });
    }
  }
  // Terminado: el servidor compacta el índice para que no queden restos del texto en claro.
  if (direction === "to" && p.done > 0 && !signal.aborted) await vaultApi.migrationFinish().catch(() => {});
  return p;
}
