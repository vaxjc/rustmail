// RustMail — Email Worker for Cloudflare Email Routing.
//
// Cloudflare receives your domain's mail (Email Routing MX records), invokes this Worker once
// per recipient, and the Worker forwards the raw message to your RustMail server:
//
//   POST ${RUSTMAIL_INBOUND_URL}            (e.g. https://mail.example.com/api/inbound)
//   Authorization: Bearer ${RUSTMAIL_INBOUND_SECRET}
//   X-Envelope-From / X-Envelope-To / X-Remote-IP
//   Content-Type: message/rfc822          body = the RFC 5322 message as-is
//
// RustMail responses and what the Worker does:
//   202        → accepted.
//   404        → the mailbox does not exist: permanent rejection (the sender gets a bounce).
//   413        → too large: permanent rejection.
//   401        → wrong secret (configuration error): an exception is thrown so the message is
//                NOT treated as delivered; fix the secret as soon as possible.
//   5xx / network → an exception is thrown (temporary failure).
// When the Worker throws, Cloudflare does not accept the message and the sending server gets an
// error; normal mail servers retry later. Check the outcome in the Cloudflare dashboard
// (Email → Email Routing → Activity) and with `wrangler tail`.
//
// Variables (wrangler.toml / Cloudflare dashboard):
//   RUSTMAIL_INBOUND_URL     full endpoint URL (plain var)
//   RUSTMAIL_INBOUND_SECRET  secret (wrangler secret put RUSTMAIL_INBOUND_SECRET)
//   RUSTMAIL_MAX_BYTES       optional; maximum size in bytes (default 25 MiB)

const DEFAULT_MAX_BYTES = 25 * 1024 * 1024;
const TIMEOUT_MS = 30_000;

export default {
  async email(message, env, ctx) {
    // ORBITA_*: variable names from before the RustMail rename (already deployed Workers).
    const url = env.RUSTMAIL_INBOUND_URL ?? env.ORBITA_INBOUND_URL;
    const secret = env.RUSTMAIL_INBOUND_SECRET ?? env.ORBITA_INBOUND_SECRET;
    if (!url || !secret) {
      // Without configuration we cannot deliver: temporary failure, not a bounce.
      throw new Error("RUSTMAIL_INBOUND_URL or RUSTMAIL_INBOUND_SECRET is missing in the Worker");
    }

    const maxBytes = Number(env.RUSTMAIL_MAX_BYTES ?? env.ORBITA_MAX_BYTES) || DEFAULT_MAX_BYTES;
    if (message.rawSize > maxBytes) {
      message.setReject("Message too large");
      return;
    }

    const raw = await new Response(message.raw).arrayBuffer();

    const headers = {
      "Authorization": `Bearer ${secret}`,
      "Content-Type": "message/rfc822",
      "X-Envelope-From": message.from || "",
      "X-Envelope-To": message.to,
      "User-Agent": "rustmail-email-worker/1",
    };
    const ip = clientIp(message.headers.get("received-spf"));
    if (ip) headers["X-Remote-IP"] = ip;

    let res;
    try {
      res = await fetch(url, {
        method: "POST",
        headers,
        body: raw,
        signal: AbortSignal.timeout(TIMEOUT_MS),
      });
    } catch (err) {
      throw new Error(`Could not reach RustMail (${url}): ${err}`);
    }

    if (res.ok) return; // 202 Accepted

    const detail = (await res.text().catch(() => "")).slice(0, 200);
    if (res.status === 404) {
      message.setReject("Mailbox does not exist");
      return;
    }
    if (res.status === 413) {
      message.setReject("Message too large");
      return;
    }
    if (res.status === 401) {
      throw new Error("RustMail rejected the secret (401): check RUSTMAIL_INBOUND_SECRET");
    }
    // 5xx and any other unexpected response: temporary failure.
    throw new Error(`RustMail responded ${res.status}: ${detail}`);
  },

  // Opening the Worker URL in a browser only shows what it is.
  async fetch(request, env, ctx) {
    return new Response(
      "RustMail · Email Worker\n\n" +
        "This Worker receives mail from Cloudflare Email Routing and delivers it to a RustMail server.\n" +
        "It does not handle HTTP requests.\n",
      { status: 200, headers: { "Content-Type": "text/plain; charset=utf-8" } },
    );
  },
};

// Extracts the sending server's IP from the Received-SPF header that Cloudflare adds,
// e.g.: `pass (...) client-ip=203.0.113.5; envelope-from=...`. Returns null if absent.
function clientIp(receivedSpf) {
  if (!receivedSpf) return null;
  const m = /client-ip=([0-9A-Fa-f:.]+)/.exec(receivedSpf);
  return m ? m[1] : null;
}
