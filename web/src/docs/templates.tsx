// Plantillas de Documentos (inicio /docs): en blanco, carta, currículum, acta de reunión y propuesta.
import type { OfficeTemplate } from "../office/OfficeHome";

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

const today = () => new Date().toLocaleDateString("es-ES", { day: "numeric", month: "long", year: "numeric" });

const build = (html: () => string) => async () => {
  const { htmlToUpdate } = await import("./formats");
  return htmlToUpdate(html());
};

const LETTER = () => `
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

const CV = () => `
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

const MINUTES = () => `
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

const PROPOSAL = () => `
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

export const DOC_TEMPLATES: OfficeTemplate[] = [
  { id: "blank", name: "En blanco", thumb: <span className="doc-tpl-thumb blank" aria-hidden="true" /> },
  {
    id: "letter",
    name: "Carta",
    title: "Carta",
    thumb: <Thumb lines={[{ w: 35, kind: "s" }, { w: 30, kind: "s" }, { kind: "gap", w: 0 }, { w: 40 }, { w: 35 }, { kind: "gap", w: 0 }, { w: 95 }, { w: 90 }, { w: 92 }, { w: 60 }, { kind: "gap", w: 0 }, { w: 90 }, { w: 70 }]} />,
    build: build(LETTER),
  },
  {
    id: "cv",
    name: "Currículum",
    title: "Currículum",
    thumb: <Thumb lines={[{ w: 60, kind: "t" }, { w: 80, kind: "s" }, { kind: "gap", w: 0 }, { w: 25, kind: "h" }, { w: 90 }, { w: 70 }, { w: 30, kind: "h" }, { w: 85 }, { w: 80 }, { w: 60 }, { w: 25, kind: "h" }, { w: 70 }]} />,
    build: build(CV),
  },
  {
    id: "minutes",
    name: "Acta de reunión",
    title: "Acta de reunión",
    thumb: <Thumb accent="#0f766e" lines={[{ w: 55, kind: "t" }, { w: 90 }, { w: 90 }, { w: 90 }, { kind: "gap", w: 0 }, { w: 30, kind: "h" }, { w: 70 }, { w: 60 }, { w: 25, kind: "h" }, { w: 85 }, { w: 30, kind: "h" }, { w: 75 }]} />,
    build: build(MINUTES),
  },
  {
    id: "proposal",
    name: "Propuesta",
    title: "Propuesta de proyecto",
    thumb: <Thumb accent="#7c3aed" lines={[{ w: 70, kind: "t" }, { w: 45, kind: "s" }, { kind: "gap", w: 0 }, { w: 30, kind: "h" }, { w: 95 }, { w: 85 }, { w: 40, kind: "h" }, { w: 90 }, { w: 90 }, { w: 90 }, { w: 30, kind: "h" }, { w: 70 }]} />,
    build: build(PROPOSAL),
  },
];
