// Strings of the RustMail Assistant panel (assistant/).
import { defineCatalog, type Translations } from "../lib/i18n";

const en = {
  "name": "RustMail Assistant",
  "button.label": "RustMail Assistant ({shortcut})",
  "button.text": "Assistant",

  // Suggestions on an empty chat. "…" marks where the cursor goes for the ones that aren't sent directly.
  "starter.today": "What do I have pending today?",
  "starter.unread": "Summarize my unread emails",
  "starter.meeting": "Schedule a meeting with … on Thursday",
  "starter.reply": "Draft a reply to …",
  "starter.filter": "Create a filter for …",

  "action.status.pending": "Awaiting confirmation",
  "action.status.running": "Running…",
  "action.status.done": "Done",
  "action.status.failed": "Failed",
  "action.status.cancelled": "Cancelled",
  "action.status.edited": "Opened in Compose",
  "action.label": "Action: {title}",

  "unavailable.ai": "AI isn't available.",
  "unavailable.disabled": "The assistant is turned off on this server or for your account.",
  "unavailable.checkFailed": "Couldn't check AI availability",
  "unavailable.title": "The assistant isn't available.",
  "unavailable.placeholder": "Assistant unavailable",

  "error.openConversation": "Couldn't open the conversation",
  "error.startConversation": "Couldn't start the conversation",
  "error.connection": "Connection error",
  "error.rename": "Couldn't rename",
  "error.delete": "Couldn't delete",
  "tool.failed": "Failed: {summary}",
  "notice.stopped": "Response stopped.",

  "context.thread": "the open email conversation",
  "context.eventNamed": "the event “{label}”",
  "context.eventOpen": "the open event",
  "context.on": "Context: {label}",
  "context.off": "No context",
  "context.remove": "Remove",
  "context.use": "Use",

  "head.history": "Conversation history",
  "head.historyTitle": "History",
  "head.new": "New conversation",
  "head.close": "Close the assistant",
  "head.closeTitle": "Close ({shortcut})",

  "welcome.title": "How can I help?",
  "welcome.text": "I search your email, check your calendar and prepare actions. Nothing is sent or changed until you confirm it.",
  "typing": "Typing",
  "thinking": "Thinking",

  "input.placeholder": "Ask or request something…",
  "input.label": "Message for the assistant",
  "send.stop": "Stop the response",
  "send.stopTitle": "Stop",
  "send.label": "Send",
  "send.title": "Send (Enter)",
  "disclaimer": "The assistant can make mistakes. Review each action before confirming it.",

  "history.empty": "You don't have any conversations with the assistant yet.",
  "history.deleted": "Conversation deleted.",
  "history.newTitle": "New title",
  "history.saveTitle": "Save title",
  "history.deleteConfirm": "Delete “{title}”?",
  "history.delete": "Delete",
  "history.pending": "{count} awaiting confirmation",
  "history.renameLabel": "Rename “{title}”",
  "history.rename": "Rename",
  "history.deleteLabel": "Delete “{title}”",
};

const es: Translations<typeof en> = {
  "name": "Asistente RustMail",
  "button.label": "Asistente RustMail ({shortcut})",
  "button.text": "Asistente",

  "starter.today": "¿Qué tengo pendiente hoy?",
  "starter.unread": "Resume los correos sin leer",
  "starter.meeting": "Agenda una reunión con … el jueves",
  "starter.reply": "Redacta una respuesta a …",
  "starter.filter": "Crea un filtro para …",

  "action.status.pending": "Pendiente de confirmar",
  "action.status.running": "Ejecutando…",
  "action.status.done": "Hecho",
  "action.status.failed": "Falló",
  "action.status.cancelled": "Cancelada",
  "action.status.edited": "Abierta en Redactar",
  "action.label": "Acción: {title}",

  "unavailable.ai": "La IA no está disponible.",
  "unavailable.disabled": "El asistente está desactivado en este servidor o en tu cuenta.",
  "unavailable.checkFailed": "No se pudo comprobar la IA",
  "unavailable.title": "El asistente no está disponible.",
  "unavailable.placeholder": "Asistente no disponible",

  "error.openConversation": "No se pudo abrir la conversación",
  "error.startConversation": "No se pudo empezar la conversación",
  "error.connection": "Error de conexión",
  "error.rename": "No se pudo renombrar",
  "error.delete": "No se pudo borrar",
  "tool.failed": "No se pudo: {summary}",
  "notice.stopped": "Respuesta detenida.",

  "context.thread": "la conversación de correo abierta",
  "context.eventNamed": "el evento «{label}»",
  "context.eventOpen": "el evento abierto",
  "context.on": "Contexto: {label}",
  "context.off": "Sin contexto",
  "context.remove": "Quitar",
  "context.use": "Usar",

  "head.history": "Historial de conversaciones",
  "head.historyTitle": "Historial",
  "head.new": "Nueva conversación",
  "head.close": "Cerrar el asistente",
  "head.closeTitle": "Cerrar ({shortcut})",

  "welcome.title": "¿En qué te ayudo?",
  "welcome.text": "Busco en tu correo, reviso tu calendario y preparo acciones. Nada se envía ni se cambia sin que lo confirmes.",
  "typing": "Escribiendo",
  "thinking": "Pensando",

  "input.placeholder": "Pregunta o pide algo…",
  "input.label": "Mensaje para el asistente",
  "send.stop": "Detener la respuesta",
  "send.stopTitle": "Detener",
  "send.label": "Enviar",
  "send.title": "Enviar (Intro)",
  "disclaimer": "El asistente puede equivocarse. Revisa cada acción antes de confirmarla.",

  "history.empty": "Todavía no tienes conversaciones con el asistente.",
  "history.deleted": "Conversación borrada.",
  "history.newTitle": "Nuevo título",
  "history.saveTitle": "Guardar título",
  "history.deleteConfirm": "¿Borrar «{title}»?",
  "history.delete": "Borrar",
  "history.pending": "{count} por confirmar",
  "history.renameLabel": "Renombrar «{title}»",
  "history.rename": "Renombrar",
  "history.deleteLabel": "Borrar «{title}»",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "assistant");
