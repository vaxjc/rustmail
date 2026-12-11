// Templates for the Presentations home page. The sample content is created in the active language
// at the moment the presentation is created (after that it's user content and doesn't change with the language).
import { getLocale, localeData } from "../../lib/i18n";
import { t, type SlidesKey } from "../i18n";
import { deckFromOutline, emptyDeck } from "./layouts";
import { themeById } from "./themes";
import { uid, type ChartElement, type Deck, type Outline, type TableElement } from "./types";

export type Template = { id: string; nameKey: SlidesKey; descriptionKey: SlidesKey; theme: string; build: () => Deck };

function chart(x: number, y: number, w: number, h: number, chartType: ChartElement["chart"], data: ChartElement["data"], z = 5): ChartElement {
  return { id: uid("e"), type: "chart", chart: chartType, data, x, y, w, h, rot: 0, z, legend: true };
}

function table(x: number, y: number, w: number, h: number, rows: string[][], z = 5): TableElement {
  const cells: Record<string, string> = {};
  rows.forEach((r, i) => r.forEach((c, j) => (cells[`${i}:${j}`] = c)));
  return { id: uid("e"), type: "table", rows: rows.length, cols: rows[0]?.length ?? 1, cells, header: true, fontSize: 14, headerFill: "$accent1", borderColor: "$muted", banded: true, x, y, w, h, rot: 0, z };
}

function fromOutline(o: Outline, theme: string): Deck {
  return deckFromOutline(o, themeById(theme));
}

/** Removes a slide's body to make room for a chart or a table. */
function replaceBody(deck: Deck, index: number, el: ChartElement | TableElement) {
  const s = deck.slides[index];
  if (!s) return;
  s.layout = "title-only";
  s.elements = s.elements.filter((e) => e.placeholder !== "body" && e.placeholder !== "body2");
  s.elements.push(el);
}

type TemplateTexts = {
  proposal: Outline;
  quarterly: Outline & { chart: ChartElement["data"]; table: string[][] };
  course: Outline;
  team: Outline;
  pitch: Outline & { chart: ChartElement["data"] };
};

/** English and Spanish texts; the other languages come in src/locales/<locale>/slides.templates.json. */
const CONTENT: Record<"en" | "es", TemplateTexts> = {
  en: {
    proposal: {
      title: "Proposal for [Client]",
      subtitle: "Prepared by [Your company] · [Date]",
      slides: [
        { title: "What we've understood", bullets: ["The client's current situation", "Main challenges", "What success means for you"] },
        { title: "Our proposal", bullets: ["A three-phase approach", "A dedicated team", "Measurable results from the first month"] },
        { title: "Timeline", bullets: ["Phase 1 · Discovery (2 weeks)", "Phase 2 · Rollout (6 weeks)", "Phase 3 · Follow-up (ongoing)"] },
        { title: "Investment", bullets: ["Basic plan", "Full plan", "Payment terms"] },
        { title: "Next steps", bullets: ["Review the proposal together", "Sign the agreement", "Kickoff meeting"], notes: "Close with a specific date for the next meeting." },
      ],
    },
    quarterly: {
      title: "Quarterly report",
      subtitle: "Q[N] · [Year]",
      slides: [
        { title: "Summary", bullets: ["Revenue above target", "Two launches completed", "New support team"] },
        { title: "Revenue by month", bullets: ["x"] },
        { title: "Key metrics", bullets: ["x"] },
        { title: "What we learned", bullets: ["What worked", "What didn't work", "What we'll change"] },
        { title: "Next quarter's priorities", bullets: ["Priority 1", "Priority 2", "Priority 3"] },
      ],
      chart: { labels: ["Month 1", "Month 2", "Month 3"], series: [{ name: "Revenue", values: [120, 145, 170] }, { name: "Target", values: [130, 140, 150] }] },
      table: [["Metric", "Target", "Actual"], ["New customers", "120", "134"], ["Retention", "92%", "94%"], ["Satisfaction", "4.5", "4.6"]],
    },
    course: {
      title: "Lesson topic",
      subtitle: "Course · Session [N]",
      slides: [
        { title: "Today's objectives", bullets: ["Understand the main concept", "See practical examples", "Solve an exercise in groups"] },
        { title: "Key concepts", layout: "section", subtitle: "The essentials in a few ideas" },
        { title: "Explanation", bullets: ["Definition", "Why it matters", "Common mistakes"] },
        { title: "Worked example", bullets: ["The problem", "Step-by-step solution", "Result"] },
        { title: "Exercise", bullets: ["Instructions", "Time: 15 minutes", "Group discussion"] },
        { title: "Summary and homework", bullets: ["Ideas to remember", "Recommended reading", "Homework for the next session"] },
      ],
    },
    team: {
      title: "Meet the team",
      subtitle: "[Team name]",
      slides: [
        { title: "Our mission", layout: "section", subtitle: "One sentence that explains why we exist" },
        { title: "Who we are", bullets: ["Person 1 · Role", "Person 2 · Role", "Person 3 · Role", "Person 4 · Role"] },
        { title: "How we work", bullets: ["Weekly meetings", "Quarterly goals", "Open communication"] },
        { title: "Recent achievements", bullets: ["Achievement 1", "Achievement 2", "Achievement 3"] },
        { title: "How to reach us", bullets: ["Team email", "Chat channel", "Office hours"] },
      ],
    },
    pitch: {
      title: "[Project name]",
      subtitle: "One sentence that sums it up",
      slides: [
        { title: "The problem", bullets: ["Who has it", "What it costs them", "Why now"] },
        { title: "The solution", bullets: ["What we do", "How it works", "Why it's better"] },
        { title: "Market", bullets: ["x"] },
        { title: "Business model", bullets: ["How we make money", "Pricing", "Channels"] },
        { title: "Traction", bullets: ["Users", "Revenue", "Partners"] },
        { title: "Team", bullets: ["Founder · experience", "Co-founder · experience"] },
        { title: "Our ask", layout: "section", subtitle: "Investment, partners or support" },
      ],
      chart: { labels: ["Total market", "Addressable market", "Target"], series: [{ name: "Market", values: [60, 30, 10] }] },
    },
  },
  es: {
    proposal: {
      title: "Propuesta para [Cliente]",
      subtitle: "Preparada por [Tu empresa] · [Fecha]",
      slides: [
        { title: "Lo que hemos entendido", bullets: ["Situación actual del cliente", "Retos principales", "Qué significa el éxito para vosotros"] },
        { title: "Nuestra propuesta", bullets: ["Enfoque en tres fases", "Equipo dedicado", "Resultados medibles desde el primer mes"] },
        { title: "Calendario", bullets: ["Fase 1 · Descubrimiento (2 semanas)", "Fase 2 · Implantación (6 semanas)", "Fase 3 · Seguimiento (continuo)"] },
        { title: "Inversión", bullets: ["Plan básico", "Plan completo", "Condiciones de pago"] },
        { title: "Siguientes pasos", bullets: ["Revisión conjunta de la propuesta", "Firma del acuerdo", "Reunión de arranque"], notes: "Cerrar con una fecha concreta para la próxima reunión." },
      ],
    },
    quarterly: {
      title: "Informe del trimestre",
      subtitle: "T[N] · [Año]",
      slides: [
        { title: "Resumen", bullets: ["Ingresos por encima del objetivo", "Dos lanzamientos completados", "Nuevo equipo de soporte"] },
        { title: "Ingresos por mes", bullets: ["x"] },
        { title: "Indicadores clave", bullets: ["x"] },
        { title: "Lo que aprendimos", bullets: ["Qué funcionó", "Qué no funcionó", "Qué cambiaremos"] },
        { title: "Prioridades del próximo trimestre", bullets: ["Prioridad 1", "Prioridad 2", "Prioridad 3"] },
      ],
      chart: { labels: ["Mes 1", "Mes 2", "Mes 3"], series: [{ name: "Ingresos", values: [120, 145, 170] }, { name: "Objetivo", values: [130, 140, 150] }] },
      table: [["Indicador", "Objetivo", "Real"], ["Clientes nuevos", "120", "134"], ["Retención", "92 %", "94 %"], ["Satisfacción", "4,5", "4,6"]],
    },
    course: {
      title: "Tema de la clase",
      subtitle: "Curso · Sesión [N]",
      slides: [
        { title: "Objetivos de hoy", bullets: ["Comprender el concepto principal", "Ver ejemplos prácticos", "Resolver un ejercicio en grupo"] },
        { title: "Conceptos clave", layout: "section", subtitle: "Lo esencial en pocas ideas" },
        { title: "Explicación", bullets: ["Definición", "Por qué importa", "Errores frecuentes"] },
        { title: "Ejemplo práctico", bullets: ["Planteamiento", "Resolución paso a paso", "Resultado"] },
        { title: "Ejercicio", bullets: ["Enunciado", "Tiempo: 15 minutos", "Puesta en común"] },
        { title: "Resumen y tarea", bullets: ["Ideas para recordar", "Lectura recomendada", "Tarea para la próxima sesión"] },
      ],
    },
    team: {
      title: "Conoce al equipo",
      subtitle: "[Nombre del equipo]",
      slides: [
        { title: "Nuestra misión", layout: "section", subtitle: "Una frase que explique por qué existimos" },
        { title: "Quiénes somos", bullets: ["Persona 1 · Rol", "Persona 2 · Rol", "Persona 3 · Rol", "Persona 4 · Rol"] },
        { title: "Cómo trabajamos", bullets: ["Reuniones semanales", "Objetivos trimestrales", "Comunicación abierta"] },
        { title: "Logros recientes", bullets: ["Logro 1", "Logro 2", "Logro 3"] },
        { title: "Cómo contactarnos", bullets: ["Correo del equipo", "Canal de chat", "Horario de atención"] },
      ],
    },
    pitch: {
      title: "[Nombre del proyecto]",
      subtitle: "Una frase que lo resuma",
      slides: [
        { title: "El problema", bullets: ["A quién le pasa", "Cuánto le cuesta", "Por qué ahora"] },
        { title: "La solución", bullets: ["Qué hacemos", "Cómo funciona", "Por qué es mejor"] },
        { title: "Mercado", bullets: ["x"] },
        { title: "Modelo de negocio", bullets: ["Cómo ganamos dinero", "Precios", "Canales"] },
        { title: "Tracción", bullets: ["Usuarios", "Ingresos", "Socios"] },
        { title: "Equipo", bullets: ["Fundadora · experiencia", "Cofundador · experiencia"] },
        { title: "Lo que pedimos", layout: "section", subtitle: "Inversión, socios o apoyo" },
      ],
      chart: { labels: ["Mercado total", "Mercado accesible", "Objetivo"], series: [{ name: "Mercado", values: [60, 30, 10] }] },
    },
  },
};

/** English sample texts (the source the other languages are translated from). */
export const TEMPLATE_TEXTS_EN = CONTENT.en;

/** Sample texts of the templates in the active language (copies: they can be modified). */
const texts = (): TemplateTexts => {
  const loc = getLocale();
  const t = loc === "en" || loc === "es" ? CONTENT[loc] : (localeData<TemplateTexts>("slides.templates") ?? CONTENT.en);
  return structuredClone(t);
};

export const TEMPLATES: Template[] = [
  { id: "blank", nameKey: "tpl.blank.name", descriptionKey: "tpl.blank.desc", theme: "rustmail", build: () => emptyDeck("rustmail") },
  { id: "proposal", nameKey: "tpl.proposal.name", descriptionKey: "tpl.proposal.desc", theme: "coral", build: () => fromOutline(texts().proposal, "coral") },
  {
    id: "quarterly",
    nameKey: "tpl.quarterly.name",
    descriptionKey: "tpl.quarterly.desc",
    theme: "rustmail",
    build: () => {
      const c = texts().quarterly;
      const d = fromOutline(c, "rustmail");
      replaceBody(d, 2, chart(100, 140, 760, 360, "bar", c.chart));
      replaceBody(d, 3, table(100, 150, 760, 220, c.table));
      return d;
    },
  },
  { id: "course", nameKey: "tpl.course.name", descriptionKey: "tpl.course.desc", theme: "lavanda", build: () => fromOutline(texts().course, "lavanda") },
  { id: "team", nameKey: "tpl.team.name", descriptionKey: "tpl.team.desc", theme: "terracota", build: () => fromOutline(texts().team, "terracota") },
  {
    id: "pitch",
    nameKey: "tpl.pitch.name",
    descriptionKey: "tpl.pitch.desc",
    theme: "medianoche",
    build: () => {
      const c = texts().pitch;
      const d = fromOutline(c, "medianoche");
      replaceBody(d, 3, chart(180, 140, 600, 360, "pie", c.chart));
      return d;
    },
  },
];

/** Display name of a template (in the active language). */
export const templateName = (tpl: Template) => t(tpl.nameKey);
