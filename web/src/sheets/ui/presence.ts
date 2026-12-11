// Presencia: la selección de cada persona (por ids de fila/columna) en el «awareness» de Yjs.

import { useEffect, useState } from "react";
import type { Awareness } from "y-protocols/awareness";
import type { IdRange } from "../model/types";
import type { SheetController } from "./controller";
import type { PeerMark } from "./render";

interface SheetCursor {
  s: string;
  a: [string, string];
  r: IdRange;
}

/** Publica la selección propia (con un pequeño retardo para no inundar la red). */
export function usePublishSelection(ctl: SheetController, awareness: Awareness | null) {
  useEffect(() => {
    if (!awareness) return;
    let t: number | null = null;
    let last = "";
    const send = () => {
      t = null;
      const v = ctl.view;
      const a = ctl.sel.active;
      const rect = ctl.range;
      const rid = v.rowIds[a.r];
      const cid = v.colIds[a.c];
      if (!rid || !cid) return;
      const cur: SheetCursor = { s: ctl.sheetId, a: [rid, cid], r: v.idRange({ r1: rect.r1, c1: rect.c1, r2: Math.min(rect.r2, v.rowCount - 1), c2: Math.min(rect.c2, v.colCount - 1) }) };
      const key = JSON.stringify(cur);
      if (key === last) return;
      last = key;
      awareness.setLocalStateField("sheetCursor", cur);
    };
    const off = ctl.subscribe(() => {
      if (t === null) t = window.setTimeout(send, 120);
    });
    send();
    return () => {
      off();
      if (t !== null) window.clearTimeout(t);
    };
  }, [ctl, awareness]);
}

/** Selecciones de las demás personas en la hoja visible. */
export function usePeerMarks(ctl: SheetController, awareness: Awareness | null): PeerMark[] {
  const [marks, setMarks] = useState<PeerMark[]>([]);
  useEffect(() => {
    if (!awareness) return;
    const update = () => {
      const out: PeerMark[] = [];
      const v = ctl.view;
      awareness.getStates().forEach((st, clientId) => {
        if (clientId === awareness.clientID) return;
        const s = st as { user?: { name?: string; email?: string; color?: string }; sheetCursor?: SheetCursor };
        const cur = s.sheetCursor;
        if (!cur || cur.s !== ctl.sheetId || !s.user) return;
        const r = v.rowIdx.get(cur.a[0]);
        const c = v.colIdx.get(cur.a[1]);
        const rect = v.rectOf(cur.r);
        if (r === undefined || c === undefined || !rect) return;
        out.push({ name: (s.user.name || s.user.email || "").split(" ")[0], color: s.user.color || "#9334e6", rect, active: { r, c } });
      });
      setMarks((prev) => (JSON.stringify(prev) === JSON.stringify(out) ? prev : out));
    };
    update();
    awareness.on("change", update);
    const off = ctl.subscribe(update);
    return () => {
      awareness.off("change", update);
      off();
    };
  }, [ctl, awareness]);
  return marks;
}
