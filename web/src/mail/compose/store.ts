// Datos de Redactar que cambian poco (firmas, preferencias, remitentes, plantillas): se piden una vez
// y se comparten entre ventanas. Ajustes y Redactar llaman a `refreshComposeData()` al cambiarlos.

import { useEffect, useState } from "react";
import { composeApi, type ComposePrefs, type Identity, type Signature, type Template } from "../../api";

export type ComposeData = {
  prefs: ComposePrefs;
  signatures: Signature[];
  identities: Identity[];
  templates: Template[];
  loaded: boolean;
};

const EMPTY: ComposeData = {
  prefs: { undo_seconds: 5, default_signature_new: null, default_signature_reply: null, undo_choices: [0, 5, 10, 20, 30] },
  signatures: [],
  identities: [],
  templates: [],
  loaded: false,
};

let data: ComposeData = EMPTY;
let inflight: Promise<void> | null = null;
const listeners = new Set<(d: ComposeData) => void>();

function emit() {
  listeners.forEach((l) => l(data));
}

export function refreshComposeData(): Promise<void> {
  inflight = Promise.all([composeApi.settings(), composeApi.signatures(), composeApi.identities(), composeApi.templates()])
    .then(([prefs, sigs, ids, tpls]) => {
      data = { prefs, signatures: sigs.signatures, identities: ids.identities, templates: tpls.templates, loaded: true };
      emit();
    })
    .catch(() => {
      data = { ...data, loaded: true };
      emit();
    });
  return inflight;
}

export function getComposeData(): ComposeData {
  return data;
}

/** Espera a tener los datos (para elegir la firma predeterminada al abrir una ventana). */
export async function ensureComposeData(): Promise<ComposeData> {
  if (!data.loaded) await (inflight ?? refreshComposeData());
  return data;
}

export function useComposeData(): ComposeData {
  const [d, setD] = useState(data);
  useEffect(() => {
    listeners.add(setD);
    if (!data.loaded && !inflight) void refreshComposeData();
    setD(data);
    return () => {
      listeners.delete(setD);
    };
  }, []);
  return d;
}

export function signatureById(id: string | null | undefined): Signature | null {
  return (id && data.signatures.find((s) => s.id === id)) || null;
}
