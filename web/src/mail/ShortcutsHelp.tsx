import { Dialog } from "../lib/ui";

const GROUPS: { title: string; keys: [string, string][] }[] = [
  {
    title: "Navegación",
    keys: [
      ["j / k", "Conversación más antigua / más reciente"],
      ["o / Enter", "Abrir conversación"],
      ["u", "Volver a la lista"],
      ["/", "Buscar"],
      ["?", "Mostrar atajos"],
    ],
  },
  {
    title: "Acciones",
    keys: [
      ["c", "Redactar"],
      ["r", "Responder"],
      ["a", "Responder a todos"],
      ["f", "Reenviar"],
      ["e", "Archivar"],
      ["#", "Eliminar"],
      ["s", "Destacar"],
      ["x", "Seleccionar conversación"],
      ["Shift + i", "Marcar como leído"],
      ["Shift + u", "Marcar como no leído"],
      ["Ctrl/⌘ + Enter", "Enviar"],
    ],
  },
];

export function ShortcutsHelp({ onClose }: { onClose: () => void }) {
  return (
    <Dialog title="Combinaciones de teclas" onClose={onClose} width={640}>
      <div className="shortcuts">
        {GROUPS.map((g) => (
          <section key={g.title}>
            <h3>{g.title}</h3>
            <dl>
              {g.keys.map(([k, d]) => (
                <div key={k} className="shortcut-row">
                  <dt>
                    <kbd>{k}</kbd>
                  </dt>
                  <dd>{d}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
