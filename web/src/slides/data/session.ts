// Sesión de edición: el Y.Doc compartido (capa común de los editores, ver docs/office-internals.md), el
// envoltorio DeckStore, la presencia propia de Presentaciones (diapositiva, selección y puntero de cada
// persona) y la vista previa en texto que guarda el servidor.
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { useAuth } from "../../lib/auth";
import { useCollab, userColor, type OfficeProvider } from "../../office/collab";
import { emptyDeck } from "../model/layouts";
import { plainText } from "../model/richtext";
import type { Deck } from "../model/types";
import { DeckStore, isSeeded, seedDoc } from "../model/ydoc";
import type { RemotePeer } from "../editor/Canvas";

/** Campo de la presencia (awareness) propio de Presentaciones. */
export const AWARE_FIELD = "slides";
export type SlidesAwareness = { slide?: string; sel?: string[]; cursor?: { x: number; y: number } | null };

export function useSlidesSession(id: string) {
  const { user } = useAuth();
  const collabUser = useMemo(() => (user ? { name: user.name || user.email, email: user.email, color: userColor(user.email) } : null), [user]);
  const { provider, state } = useCollab(id, collabUser);
  const generation = state?.generation ?? 0;
  const store = useMemo(() => (provider ? new DeckStore(provider.doc) : null), [provider, generation]);
  useEffect(() => () => store?.destroy(), [store]);
  const canEdit = !!provider && !!state && (state.role === "editor" || state.role === "owner");

  // Un documento recién creado sin contenido (p. ej. «Nuevo» de Drive) se rellena al sincronizar.
  useEffect(() => {
    if (!store || !state?.synced || !canEdit) return;
    if (!isSeeded(store.doc) && store.slides.length === 0) seedDoc(store.doc, emptyDeck());
  }, [store, state?.synced, canEdit]);

  return { provider, state, store, canEdit, generation };
}

const empty = (): Deck | null => null;
const noop = () => () => {};

export function useDeck(store: DeckStore | null): Deck | null {
  return useSyncExternalStore(store ? store.subscribe : noop, store ? store.getDeck : empty);
}

/** Texto de la presentación (títulos, cuerpo y notas) para la vista previa y la búsqueda. */
export function deckText(deck: Deck, withNotes = false): string {
  const out: string[] = [];
  deck.slides.forEach((s, i) => {
    const texts = [...s.elements]
      .sort((a, b) => (a.placeholder === "title" ? -1 : b.placeholder === "title" ? 1 : a.y - b.y))
      .flatMap((e) => (e.type === "text" || e.type === "shape" ? [plainText(e.text).trim()] : e.type === "table" ? [Object.values(e.cells).join(" ")] : []))
      .filter(Boolean);
    out.push(`${i + 1}. ${texts.join("\n")}`);
    if (withNotes && s.notes.trim()) out.push(`Notas: ${s.notes.trim()}`);
  });
  return out.join("\n\n");
}

/** Envía al servidor la vista previa (texto) cuando cambia la presentación, con calma. */
export function usePreviewSync(provider: OfficeProvider | null, deck: Deck | null, canEdit: boolean) {
  useEffect(() => {
    if (!provider || !deck || !canEdit) return;
    const t = window.setTimeout(() => provider.sendControl({ t: "preview", text: deckText(deck).slice(0, 1200) }), 3000);
    return () => window.clearTimeout(t);
  }, [provider, deck, canEdit]);
}

/** Otras personas en la presentación, con su diapositiva, selección y puntero. */
export function useSlidePeers(provider: OfficeProvider | null, generation: number): RemotePeer[] {
  const [peers, setPeers] = useState<RemotePeer[]>([]);
  useEffect(() => {
    if (!provider) return;
    const aw = provider.awareness;
    const update = () => {
      const out: RemotePeer[] = [];
      aw.getStates().forEach((st, clientId) => {
        if (clientId === provider.doc.clientID) return;
        const u = (st as { user?: { name?: string; email?: string; color?: string } }).user;
        if (!u?.email) return;
        const s = (st as Record<string, unknown>)[AWARE_FIELD] as SlidesAwareness | undefined;
        out.push({ id: clientId, name: u.name || u.email, color: u.color || userColor(u.email), slideId: s?.slide, selection: s?.sel ?? [], cursor: s?.cursor ?? null });
      });
      setPeers(out);
    };
    update();
    aw.on("change", update);
    return () => aw.off("change", update);
  }, [provider, generation]);
  return peers;
}

/** Publica la presencia propia (se agrupa para no saturar la red con el puntero). */
export function makeAwarenessSetter(provider: OfficeProvider | null) {
  let pending: SlidesAwareness | null = null;
  let timer: number | null = null;
  return (patch: SlidesAwareness) => {
    if (!provider) return;
    const cur = (provider.awareness.getLocalState()?.[AWARE_FIELD] as SlidesAwareness | undefined) ?? {};
    pending = { ...cur, ...(pending ?? {}), ...patch };
    if (timer !== null) return;
    timer = window.setTimeout(() => {
      timer = null;
      provider.awareness.setLocalStateField(AWARE_FIELD, pending);
      pending = null;
    }, 60);
  };
}
