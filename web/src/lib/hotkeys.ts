import { useEffect, useRef } from "react";

/** ¿El foco está en un campo de texto? Entonces las teclas sueltas no son atajos. */
export function isTyping(e: KeyboardEvent): boolean {
  const t = e.target as HTMLElement | null;
  if (!t) return false;
  if (t.isContentEditable) return true;
  const tag = t.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
}

/** Atajos globales: la clave del mapa es la tecla (`e.key`), p. ej. "j", "#", "I" (con Shift). */
export function useHotkeys(map: Record<string, (e: KeyboardEvent) => void>, enabled = true) {
  const ref = useRef(map);
  ref.current = map;
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || isTyping(e)) return;
      if (document.querySelector(".dialog-backdrop")) return;
      // Enter sobre un botón o enlace es su propia acción, no un atajo.
      if (e.key === "Enter" && (e.target as HTMLElement | null)?.closest("button, a, [role=button]")) return;
      const fn = ref.current[e.key];
      if (fn) {
        e.preventDefault();
        fn(e);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled]);
}
