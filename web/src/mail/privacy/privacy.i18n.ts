// Privacy in the mail viewer: tracker shield, blocked remote images, sender warnings and link checks.
import { defineCatalog, type Translations } from "../../lib/i18n";

const en = {
  // Sender warnings
  "reason.homoglyph": "it uses letters or numbers that are easy to mistake for others",
  "reason.other_suffix": "it has the same name with a different ending",
  "reason.typo": "it changes one or two letters",
  "reason.embedded": "it puts that name inside another domain",
  "reason.other": "it's different",
  "warn.spoofed": "<b>Possible impersonation.</b> This message claims to come from your organization ({email}), but it couldn't be verified that it sent it. Don't reply, don't open attachments or links, and tell whoever manages RustMail.",
  "warn.authFail": "This message failed sender verification (DMARC, or SPF and DKIM). It may not have been sent by {email}. Be careful with links, attachments and payment requests.",
  "warn.lookalikeOrg": "The domain <b>{domain}</b> looks like <b>{target}</b> (your organization's), but it isn't the same: {reason}.",
  "warn.lookalikeContact": "The domain <b>{domain}</b> looks like <b>{target}</b> (one of your usual contacts), but it isn't the same: {reason}.",
  "warn.displayAddress": "The name “{name}” suggests the address <b>{claims}</b>, but the message comes from {email}. Look at the address, not the name.",
  "warn.displayOrg": "The name “{name}” suggests your organization ({claims}), but the message comes from {email}. Look at the address, not the name.",
  "warn.displayBrand": "The name “{name}” suggests <b>{claims}</b>, but the message comes from {email}. Look at the address, not the name.",
  "warn.punycode": "The sender's domain uses special characters: it's written <b>{unicode}</b> ({ascii}). Check that it's who you think.",
  "warn.replyTo": "If you reply, the reply will go to <b>{address}</b>, on a different domain from the sender's.",
  "warn.firstTime": "First time you've received an email from this address.",

  // Shield and images
  "shield.blocked": { one: "Blocked {count} tracker", other: "Blocked {count, number} trackers" },
  "shield.active": "Privacy protection on",
  "shield.trackers": "Tracking pixels that tell the sender when and where you open the message were removed.",
  "shield.trackersFrom": "Tracking pixels that tell the sender when and where you open the message were removed, from: <domains>{list}</domains>.",
  "shield.links": { one: "{count} link cleaned: no tracking parameters (utm_…, fbclid, mc_eid…).", other: "{count, number} links cleaned: no tracking parameters (utm_…, fbclid, mc_eid…)." },
  "shield.images": {
    one: "{count} image loaded through the RustMail proxy: the sender doesn't see your IP address or your browser.",
    other: "{count, number} images loaded through the RustMail proxy: the sender doesn't see your IP address or your browser.",
  },
  "shield.settings": "Privacy settings",
  "images.alwaysToast": "Images from {email} will always be shown",
  "images.loadFailed": "Couldn't load the images",
  "images.blocked": {
    one: "There's 1 blocked remote image to protect your privacy.",
    other: "There are {count, number} blocked remote images to protect your privacy.",
  },
  "images.off": "Remote images are turned off in Settings → Privacy.",
  "images.show": "Show images",
  "images.always": "Always show from this sender",

  // Links
  "link.textMismatch": "The link text shows “{shown}”, but it actually goes to another site.",
  "link.punycode": "The domain uses special characters ({ascii}); it may imitate another one with similar letters.",
  "link.nonLatin": "The domain uses letters outside the basic Latin alphabet.",
  "link.ip": "The link goes to an IP address instead of a domain.",
  "link.lookalike": "The domain looks like “{domain}”, but it isn't the same.",
  "link.userinfo": "The link includes a username or password before the domain, a common trick to deceive.",
  "link.title": "You're about to open: {host}",
  "link.open": "Open link",
  "link.leaving": "You're about to leave RustMail.",
  "link.realDomain": "Real domain",
  "link.fullAddress": "Full address",
};

const es: Translations<typeof en> = {
  "reason.homoglyph": "usa letras o números que se confunden a simple vista",
  "reason.other_suffix": "tiene el mismo nombre con otra terminación",
  "reason.typo": "cambia una o dos letras",
  "reason.embedded": "mete ese nombre dentro de otro dominio",
  "reason.other": "es distinto",
  "warn.spoofed": "<b>Posible suplantación.</b> Este mensaje dice venir de tu organización ({email}), pero no se ha podido verificar que lo enviara ella. No respondas, no abras adjuntos ni enlaces y avisa a quien administra RustMail.",
  "warn.authFail": "Este mensaje no pasó la verificación del remitente (DMARC, o SPF y DKIM). Puede que no lo haya enviado {email}. Ten cuidado con enlaces, adjuntos y peticiones de pago.",
  "warn.lookalikeOrg": "El dominio <b>{domain}</b> se parece a <b>{target}</b> (el de tu organización), pero no es el mismo: {reason}.",
  "warn.lookalikeContact": "El dominio <b>{domain}</b> se parece a <b>{target}</b> (uno de tus contactos habituales), pero no es el mismo: {reason}.",
  "warn.displayAddress": "El nombre «{name}» hace pensar en la dirección <b>{claims}</b>, pero el mensaje llega de {email}. Fíjate en la dirección, no en el nombre.",
  "warn.displayOrg": "El nombre «{name}» hace pensar en tu organización ({claims}), pero el mensaje llega de {email}. Fíjate en la dirección, no en el nombre.",
  "warn.displayBrand": "El nombre «{name}» hace pensar en <b>{claims}</b>, pero el mensaje llega de {email}. Fíjate en la dirección, no en el nombre.",
  "warn.punycode": "El dominio del remitente usa caracteres especiales: se escribe <b>{unicode}</b> ({ascii}). Comprueba que es quien crees.",
  "warn.replyTo": "Si respondes, la respuesta irá a <b>{address}</b>, de otro dominio distinto al del remitente.",
  "warn.firstTime": "Primera vez que recibes un correo de esta dirección.",

  "shield.blocked": { one: "Se bloqueó {count} rastreador", other: "Se bloquearon {count} rastreadores" },
  "shield.active": "Protección de privacidad activa",
  "shield.trackers": "Se quitaron píxeles de seguimiento que avisan al remitente de cuándo y dónde abres el mensaje.",
  "shield.trackersFrom": "Se quitaron píxeles de seguimiento que avisan al remitente de cuándo y dónde abres el mensaje de: <domains>{list}</domains>.",
  "shield.links": { one: "{count} enlace limpiado: sin parámetros de seguimiento (utm_…, fbclid, mc_eid…).", other: "{count} enlaces limpiados: sin parámetros de seguimiento (utm_…, fbclid, mc_eid…)." },
  "shield.images": {
    one: "{count} imagen cargada a través del proxy de RustMail: el remitente no ve tu dirección IP ni tu navegador.",
    other: "{count} imágenes cargadas a través del proxy de RustMail: el remitente no ve tu dirección IP ni tu navegador.",
  },
  "shield.settings": "Configuración de privacidad",
  "images.alwaysToast": "Se mostrarán siempre las imágenes de {email}",
  "images.loadFailed": "No se pudieron cargar las imágenes",
  "images.blocked": {
    one: "Hay 1 imagen remota bloqueada para proteger tu privacidad.",
    other: "Hay {count} imágenes remotas bloqueadas para proteger tu privacidad.",
  },
  "images.off": "Las imágenes remotas están desactivadas en Configuración → Privacidad.",
  "images.show": "Mostrar imágenes",
  "images.always": "Mostrar siempre las de este remitente",

  "link.textMismatch": "El texto del enlace muestra «{shown}», pero en realidad lleva a otro sitio.",
  "link.punycode": "El dominio usa caracteres especiales ({ascii}); puede imitar a otro con letras parecidas.",
  "link.nonLatin": "El dominio usa letras que no son del alfabeto latino básico.",
  "link.ip": "El enlace lleva a una dirección IP en lugar de a un dominio.",
  "link.lookalike": "El dominio se parece a «{domain}», pero no es el mismo.",
  "link.userinfo": "El enlace incluye un usuario o contraseña antes del dominio, un truco habitual para engañar.",
  "link.title": "Vas a abrir: {host}",
  "link.open": "Abrir enlace",
  "link.leaving": "Vas a salir de RustMail.",
  "link.realDomain": "Dominio real",
  "link.fullAddress": "Dirección completa",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "mail.privacy.privacy");
