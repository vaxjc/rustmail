// Documents templates (/docs home): blank, letter, résumé, meeting minutes and proposal.
// The content is sample text: there's an English version and a Spanish one, and the one for the active
// language is chosen when the document is created.
import type { OfficeTemplate } from "../office/OfficeHome";
import { getLocale, intlLocale, localeData } from "../lib/i18n";
import { t } from "./i18n";

type Line = { w: number; kind?: "h" | "t" | "s" | "gap" | "c" };

function Thumb({ lines, accent = "#2563eb" }: { lines: Line[]; accent?: string }) {
  return (
    <span className="doc-tpl-thumb" aria-hidden="true">
      {lines.map((l, i) =>
        l.kind === "gap" ? (
          <span key={i} className="doc-tpl-gap" />
        ) : (
          <span
            key={i}
            className={`doc-tpl-line${l.kind ? ` ${l.kind}` : ""}`}
            style={{ width: `${l.w}%`, background: l.kind === "h" || l.kind === "t" ? accent : undefined, marginLeft: l.kind === "c" ? `${(100 - l.w) / 2}%` : undefined }}
          />
        ),
      )}
    </span>
  );
}

const today = () => new Date().toLocaleDateString(intlLocale(), { day: "numeric", month: "long", year: "numeric" });

type TemplateId = "letter" | "cv" | "minutes" | "proposal";

/**
 * Template HTML in the active language. English and Spanish are here; the other languages come in
 * src/locales/<locale>/docs.templates.json (one HTML string per template, `{date}` = today's date).
 * A language without that file uses English.
 */
const build = (id: TemplateId, html: { en: () => string; es: () => string }) => async () => {
  const { htmlToUpdate } = await import("./formats");
  const loc = getLocale();
  const other = loc === "en" || loc === "es" ? undefined : localeData<Record<TemplateId, string>>("docs.templates")?.[id];
  return htmlToUpdate(other ? other.replaceAll("{date}", today()) : html[loc === "es" ? "es" : "en"]());
};

const LETTER_ES = () => `
<p style="text-align: right">Tu nombre<br>Calle, número<br>Código postal, ciudad<br>correo@ejemplo.com</p>
<p style="text-align: right">${today()}</p>
<p>Nombre del destinatario<br>Cargo<br>Empresa<br>Dirección</p>
<p></p>
<p>Estimado/a señor/a:</p>
<p>Escribe aquí el motivo de tu carta. Explica con claridad qué necesitas o qué quieres comunicar, y aporta el contexto necesario para que la persona que la reciba pueda entenderlo sin dudas.</p>
<p>En el segundo párrafo puedes ampliar la información, dar detalles o justificar tu petición. Mantén un tono cordial y directo.</p>
<p>Quedo a su disposición para cualquier aclaración. Le agradezco de antemano su atención.</p>
<p>Atentamente,</p>
<p></p>
<p><strong>Tu nombre</strong></p>`;

const CV_ES = () => `
<h1>Nombre Apellidos</h1>
<p>Puesto o perfil profesional · Ciudad · correo@ejemplo.com · +34 600 000 000</p>
<hr>
<h2>Perfil</h2>
<p>Dos o tres frases que resuman tu experiencia, tus puntos fuertes y lo que buscas.</p>
<h2>Experiencia</h2>
<h3>Puesto · Empresa</h3>
<p><em>Mes año – actualidad · Ciudad</em></p>
<ul><li><p>Logro concreto, con cifras si es posible.</p></li><li><p>Responsabilidad principal.</p></li></ul>
<h3>Puesto anterior · Empresa</h3>
<p><em>Mes año – mes año · Ciudad</em></p>
<ul><li><p>Logro o responsabilidad destacada.</p></li></ul>
<h2>Formación</h2>
<p><strong>Titulación</strong> — Centro, año</p>
<h2>Idiomas</h2>
<ul><li><p>Español: nativo</p></li><li><p>Inglés: nivel</p></li></ul>
<h2>Habilidades</h2>
<p>Herramienta · Herramienta · Competencia · Competencia</p>`;

const MINUTES_ES = () => `
<h1>Acta de reunión</h1>
<table><tbody>
<tr><th><p>Fecha</p></th><td><p>${today()}</p></td></tr>
<tr><th><p>Asistentes</p></th><td><p>Nombre, Nombre, Nombre</p></td></tr>
<tr><th><p>Objetivo</p></th><td><p>Para qué es la reunión</p></td></tr>
</tbody></table>
<h2>Orden del día</h2>
<ol><li><p>Tema 1</p></li><li><p>Tema 2</p></li><li><p>Ruegos y preguntas</p></li></ol>
<h2>Notas</h2>
<p>Resumen de lo que se trató en cada punto.</p>
<h2>Acuerdos</h2>
<ul><li><p>Acuerdo alcanzado.</p></li></ul>
<h2>Tareas</h2>
<ul data-type="taskList"><li data-type="taskItem" data-checked="false"><p>Tarea — responsable — fecha</p></li><li data-type="taskItem" data-checked="false"><p>Tarea — responsable — fecha</p></li></ul>
<h2>Próxima reunión</h2>
<p>Fecha y hora.</p>`;

const PROPOSAL_ES = () => `
<h1>Propuesta de proyecto</h1>
<p><em>Preparada para Cliente · ${today()}</em></p>
<div data-toc></div>
<h2>Resumen</h2>
<p>En un párrafo: qué problema resolvemos, cómo y qué resultado esperamos.</p>
<h2>Contexto y necesidad</h2>
<p>Describe la situación actual y por qué hace falta este proyecto.</p>
<h2>Objetivos</h2>
<ul><li><p>Objetivo medible 1.</p></li><li><p>Objetivo medible 2.</p></li></ul>
<h2>Alcance y entregables</h2>
<table><tbody>
<tr><th><p>Entregable</p></th><th><p>Descripción</p></th><th><p>Fecha</p></th></tr>
<tr><td><p>Fase 1</p></td><td><p>Qué incluye</p></td><td><p>Fecha</p></td></tr>
<tr><td><p>Fase 2</p></td><td><p>Qué incluye</p></td><td><p>Fecha</p></td></tr>
</tbody></table>
<h2>Presupuesto</h2>
<p>Importe total y condiciones de pago.</p>
<h2>Equipo</h2>
<p>Personas y funciones.</p>
<h2>Próximos pasos</h2>
<ol><li><p>Revisión de la propuesta.</p></li><li><p>Firma y arranque.</p></li></ol>`;

const LETTER_EN = () => `
<p style="text-align: right">Your name<br>Street address<br>City, postal code<br>email@example.com</p>
<p style="text-align: right">${today()}</p>
<p>Recipient's name<br>Title<br>Company<br>Address</p>
<p></p>
<p>Dear Sir or Madam,</p>
<p>Write the reason for your letter here. Explain clearly what you need or what you want to say, and give enough context for the reader to understand it without any doubt.</p>
<p>In the second paragraph you can expand on the information, give details or explain your request. Keep the tone friendly and direct.</p>
<p>Please don't hesitate to contact me if you need any clarification. Thank you in advance for your attention.</p>
<p>Yours faithfully,</p>
<p></p>
<p><strong>Your name</strong></p>`;

const CV_EN = () => `
<h1>First Last</h1>
<p>Job title or professional profile · City · email@example.com · +1 555 000 0000</p>
<hr>
<h2>Profile</h2>
<p>Two or three sentences summing up your experience, your strengths and what you're looking for.</p>
<h2>Experience</h2>
<h3>Job title · Company</h3>
<p><em>Month year – present · City</em></p>
<ul><li><p>A concrete achievement, with figures if possible.</p></li><li><p>Main responsibility.</p></li></ul>
<h3>Previous job title · Company</h3>
<p><em>Month year – month year · City</em></p>
<ul><li><p>A notable achievement or responsibility.</p></li></ul>
<h2>Education</h2>
<p><strong>Degree</strong> — School, year</p>
<h2>Languages</h2>
<ul><li><p>English: native</p></li><li><p>Spanish: level</p></li></ul>
<h2>Skills</h2>
<p>Tool · Tool · Skill · Skill</p>`;

const MINUTES_EN = () => `
<h1>Meeting minutes</h1>
<table><tbody>
<tr><th><p>Date</p></th><td><p>${today()}</p></td></tr>
<tr><th><p>Attendees</p></th><td><p>Name, Name, Name</p></td></tr>
<tr><th><p>Purpose</p></th><td><p>What the meeting is for</p></td></tr>
</tbody></table>
<h2>Agenda</h2>
<ol><li><p>Topic 1</p></li><li><p>Topic 2</p></li><li><p>Any other business</p></li></ol>
<h2>Notes</h2>
<p>Summary of what was discussed under each item.</p>
<h2>Decisions</h2>
<ul><li><p>Decision made.</p></li></ul>
<h2>Action items</h2>
<ul data-type="taskList"><li data-type="taskItem" data-checked="false"><p>Task — owner — date</p></li><li data-type="taskItem" data-checked="false"><p>Task — owner — date</p></li></ul>
<h2>Next meeting</h2>
<p>Date and time.</p>`;

const PROPOSAL_EN = () => `
<h1>Project proposal</h1>
<p><em>Prepared for Client · ${today()}</em></p>
<div data-toc></div>
<h2>Summary</h2>
<p>In one paragraph: what problem we solve, how, and what result we expect.</p>
<h2>Background and need</h2>
<p>Describe the current situation and why this project is needed.</p>
<h2>Goals</h2>
<ul><li><p>Measurable goal 1.</p></li><li><p>Measurable goal 2.</p></li></ul>
<h2>Scope and deliverables</h2>
<table><tbody>
<tr><th><p>Deliverable</p></th><th><p>Description</p></th><th><p>Date</p></th></tr>
<tr><td><p>Phase 1</p></td><td><p>What it includes</p></td><td><p>Date</p></td></tr>
<tr><td><p>Phase 2</p></td><td><p>What it includes</p></td><td><p>Date</p></td></tr>
</tbody></table>
<h2>Budget</h2>
<p>Total amount and payment terms.</p>
<h2>Team</h2>
<p>People and roles.</p>
<h2>Next steps</h2>
<ol><li><p>Review of the proposal.</p></li><li><p>Sign-off and kickoff.</p></li></ol>`;


/** English template HTML (the source the other languages are translated from; see build()). */
export const TEMPLATE_HTML_EN: Record<TemplateId, () => string> = { letter: LETTER_EN, cv: CV_EN, minutes: MINUTES_EN, proposal: PROPOSAL_EN };

/** Templates in the active language: call it when rendering the home page. */
export const docTemplates = (): OfficeTemplate[] => [
  { id: "blank", name: t("tpl.blank"), thumb: <span className="doc-tpl-thumb blank" aria-hidden="true" /> },
  {
    id: "letter",
    name: t("tpl.letter"),
    title: t("tpl.letter"),
    thumb: <Thumb lines={[{ w: 35, kind: "s" }, { w: 30, kind: "s" }, { kind: "gap", w: 0 }, { w: 40 }, { w: 35 }, { kind: "gap", w: 0 }, { w: 95 }, { w: 90 }, { w: 92 }, { w: 60 }, { kind: "gap", w: 0 }, { w: 90 }, { w: 70 }]} />,
    build: build("letter", { en: LETTER_EN, es: LETTER_ES }),
  },
  {
    id: "cv",
    name: t("tpl.cv"),
    title: t("tpl.cv"),
    thumb: <Thumb lines={[{ w: 60, kind: "t" }, { w: 80, kind: "s" }, { kind: "gap", w: 0 }, { w: 25, kind: "h" }, { w: 90 }, { w: 70 }, { w: 30, kind: "h" }, { w: 85 }, { w: 80 }, { w: 60 }, { w: 25, kind: "h" }, { w: 70 }]} />,
    build: build("cv", { en: CV_EN, es: CV_ES }),
  },
  {
    id: "minutes",
    name: t("tpl.minutes"),
    title: t("tpl.minutes"),
    thumb: <Thumb accent="#0f766e" lines={[{ w: 55, kind: "t" }, { w: 90 }, { w: 90 }, { w: 90 }, { kind: "gap", w: 0 }, { w: 30, kind: "h" }, { w: 70 }, { w: 60 }, { w: 25, kind: "h" }, { w: 85 }, { w: 30, kind: "h" }, { w: 75 }]} />,
    build: build("minutes", { en: MINUTES_EN, es: MINUTES_ES }),
  },
  {
    id: "proposal",
    name: t("tpl.proposal"),
    title: t("tpl.proposalTitle"),
    thumb: <Thumb accent="#7c3aed" lines={[{ w: 70, kind: "t" }, { w: 45, kind: "s" }, { kind: "gap", w: 0 }, { w: 30, kind: "h" }, { w: 95 }, { w: 85 }, { w: 40, kind: "h" }, { w: 90 }, { w: 90 }, { w: 90 }, { w: 30, kind: "h" }, { w: 70 }]} />,
    build: build("proposal", { en: PROPOSAL_EN, es: PROPOSAL_ES }),
  },
];
