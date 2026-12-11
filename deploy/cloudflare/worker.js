// RustMail — Email Worker para Cloudflare Email Routing.
//
// Cloudflare recibe el correo de tu dominio (registros MX de Email Routing), invoca este Worker
// una vez por cada destinatario y el Worker reenvía el mensaje crudo a tu servidor RustMail:
//
//   POST ${RUSTMAIL_INBOUND_URL}            (p. ej. https://correo.empresa.com/api/inbound)
//   Authorization: Bearer ${RUSTMAIL_INBOUND_SECRET}
//   X-Envelope-From / X-Envelope-To / X-Remote-IP
//   Content-Type: message/rfc822          cuerpo = mensaje RFC 5322 tal cual
//
// Respuestas de RustMail y qué hace el Worker:
//   202        → aceptado.
//   404        → el buzón no existe: rechazo definitivo (el remitente recibe un rebote).
//   413        → demasiado grande: rechazo definitivo.
//   401        → secreto incorrecto (error de configuración): se lanza una excepción para que
//                el mensaje NO se dé por entregado; corrige el secreto cuanto antes.
//   5xx / red  → se lanza una excepción (fallo temporal).
// Cuando el Worker lanza una excepción, Cloudflare no acepta el mensaje y el servidor remitente
// recibe un error; los servidores de correo normales reintentan más tarde. Revisa el resultado en
// el panel de Cloudflare (Email → Email Routing → Activity) y en `wrangler tail`.
//
// Variables (wrangler.toml / panel de Cloudflare):
//   RUSTMAIL_INBOUND_URL     URL completa del endpoint (var normal)
//   RUSTMAIL_INBOUND_SECRET  secreto (wrangler secret put RUSTMAIL_INBOUND_SECRET)
//   RUSTMAIL_MAX_BYTES       opcional; tamaño máximo en bytes (por defecto 25 MiB)

const DEFAULT_MAX_BYTES = 25 * 1024 * 1024;
const TIMEOUT_MS = 30_000;

export default {
  async email(message, env, ctx) {
    // ORBITA_*: nombres de las variables antes de llamarse RustMail (Workers ya desplegados).
    const url = env.RUSTMAIL_INBOUND_URL ?? env.ORBITA_INBOUND_URL;
    const secret = env.RUSTMAIL_INBOUND_SECRET ?? env.ORBITA_INBOUND_SECRET;
    if (!url || !secret) {
      // Sin configuración no podemos entregar: fallo temporal, no rebote.
      throw new Error("Falta RUSTMAIL_INBOUND_URL o RUSTMAIL_INBOUND_SECRET en el Worker");
    }

    const maxBytes = Number(env.RUSTMAIL_MAX_BYTES ?? env.ORBITA_MAX_BYTES) || DEFAULT_MAX_BYTES;
    if (message.rawSize > maxBytes) {
      message.setReject("Mensaje demasiado grande");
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
      throw new Error(`No se pudo contactar con RustMail (${url}): ${err}`);
    }

    if (res.ok) return; // 202 Accepted

    const detail = (await res.text().catch(() => "")).slice(0, 200);
    if (res.status === 404) {
      message.setReject("Buzón inexistente");
      return;
    }
    if (res.status === 413) {
      message.setReject("Mensaje demasiado grande");
      return;
    }
    if (res.status === 401) {
      throw new Error("RustMail rechazó el secreto (401): revisa RUSTMAIL_INBOUND_SECRET");
    }
    // 5xx y cualquier otra respuesta inesperada: fallo temporal.
    throw new Error(`RustMail respondió ${res.status}: ${detail}`);
  },

  // Visitar la URL del Worker en el navegador solo muestra qué es.
  async fetch(request, env, ctx) {
    return new Response(
      "RustMail · Email Worker\n\n" +
        "Este Worker recibe correo de Cloudflare Email Routing y lo entrega a un servidor RustMail.\n" +
        "No atiende peticiones HTTP.\n",
      { status: 200, headers: { "Content-Type": "text/plain; charset=utf-8" } },
    );
  },
};

// Extrae la IP del servidor remitente de la cabecera Received-SPF que añade Cloudflare,
// p. ej.: `pass (...) client-ip=203.0.113.5; envelope-from=...`. Devuelve null si no está.
function clientIp(receivedSpf) {
  if (!receivedSpf) return null;
  const m = /client-ip=([0-9A-Fa-f:.]+)/.exec(receivedSpf);
  return m ? m[1] : null;
}
