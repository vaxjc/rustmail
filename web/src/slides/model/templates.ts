// Plantillas de la página de inicio de Presentaciones.
import { deckFromOutline, emptyDeck } from "./layouts";
import { themeById } from "./themes";
import { uid, type ChartElement, type Deck, type Outline, type TableElement } from "./types";

export type Template = { id: string; name: string; description: string; theme: string; build: () => Deck };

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

/** Quita el cuerpo de una diapositiva para dejar sitio a un gráfico o una tabla. */
function replaceBody(deck: Deck, index: number, el: ChartElement | TableElement) {
  const s = deck.slides[index];
  if (!s) return;
  s.layout = "title-only";
  s.elements = s.elements.filter((e) => e.placeholder !== "body" && e.placeholder !== "body2");
  s.elements.push(el);
}

export const TEMPLATES: Template[] = [
  { id: "blank", name: "Presentación en blanco", description: "Empieza desde cero", theme: "rustmail", build: () => emptyDeck("rustmail") },
  {
    id: "proposal",
    name: "Propuesta comercial",
    description: "Problema, solución, precio y siguientes pasos",
    theme: "coral",
    build: () =>
      fromOutline(
        {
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
        "coral",
      ),
  },
  {
    id: "quarterly",
    name: "Informe trimestral",
    description: "Resultados, métricas y prioridades",
    theme: "rustmail",
    build: () => {
      const d = fromOutline(
        {
          title: "Informe del trimestre",
          subtitle: "T[N] · [Año]",
          slides: [
            { title: "Resumen", bullets: ["Ingresos por encima del objetivo", "Dos lanzamientos completados", "Nuevo equipo de soporte"] },
            { title: "Ingresos por mes", bullets: ["x"] },
            { title: "Indicadores clave", bullets: ["x"] },
            { title: "Lo que aprendimos", bullets: ["Qué funcionó", "Qué no funcionó", "Qué cambiaremos"] },
            { title: "Prioridades del próximo trimestre", bullets: ["Prioridad 1", "Prioridad 2", "Prioridad 3"] },
          ],
        },
        "rustmail",
      );
      replaceBody(d, 2, chart(100, 140, 760, 360, "bar", { labels: ["Mes 1", "Mes 2", "Mes 3"], series: [{ name: "Ingresos", values: [120, 145, 170] }, { name: "Objetivo", values: [130, 140, 150] }] }));
      replaceBody(d, 3, table(100, 150, 760, 220, [["Indicador", "Objetivo", "Real"], ["Clientes nuevos", "120", "134"], ["Retención", "92 %", "94 %"], ["Satisfacción", "4,5", "4,6"]]));
      return d;
    },
  },
  {
    id: "course",
    name: "Clase o curso",
    description: "Objetivos, contenidos y ejercicios",
    theme: "lavanda",
    build: () =>
      fromOutline(
        {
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
        "lavanda",
      ),
  },
  {
    id: "team",
    name: "Presentación de equipo",
    description: "Quiénes somos y cómo trabajamos",
    theme: "terracota",
    build: () =>
      fromOutline(
        {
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
        "terracota",
      ),
  },
  {
    id: "pitch",
    name: "Pitch",
    description: "Para presentar una idea o un proyecto",
    theme: "medianoche",
    build: () => {
      const d = fromOutline(
        {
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
        },
        "medianoche",
      );
      replaceBody(d, 3, chart(180, 140, 600, 360, "pie", { labels: ["Mercado total", "Mercado accesible", "Objetivo"], series: [{ name: "Mercado", values: [60, 30, 10] }] }));
      return d;
    },
  },
];
