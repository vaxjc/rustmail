// Speaker notes for the current slide: a textarea bound to the Y.Text (plain text).
import { useEffect, useRef } from "react";
import * as Y from "yjs";
import { LOCAL } from "../model/ydoc";
import { useT } from "../editor.i18n";

/** Applies to the Y.Text the difference between its text and `next` (common prefix and suffix). */
export function syncPlain(t: Y.Text, next: string) {
  const cur = t.toString();
  if (cur === next) return;
  let p = 0;
  while (p < cur.length && p < next.length && cur[p] === next[p]) p++;
  let s = 0;
  while (s < cur.length - p && s < next.length - p && cur[cur.length - 1 - s] === next[next.length - 1 - s]) s++;
  const del = cur.length - p - s;
  const ins = next.slice(p, next.length - s);
  const apply = () => {
    if (del) t.delete(p, del);
    if (ins) t.insert(p, ins);
  };
  if (t.doc) t.doc.transact(apply, LOCAL);
  else apply();
}

export function NotesPane({ ytext, readOnly, height }: { ytext: Y.Text | null; readOnly: boolean; height: number }) {
  const t = useT();
  const ref = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const ta = ref.current;
    if (!ta || !ytext) return;
    ta.value = ytext.toString();
    const obs = (ev: Y.YTextEvent, tr: Y.Transaction) => {
      if (tr.origin === LOCAL && document.activeElement === ta) return;
      const a = ta.selectionStart;
      const b = ta.selectionEnd;
      const shift = (pos: number) => {
        let i = 0;
        let out = pos;
        for (const d of ev.delta as { retain?: number; insert?: string; delete?: number }[]) {
          if (d.retain) i += d.retain;
          else if (d.insert) {
            if (i <= pos) out += d.insert.length;
            i += d.insert.length;
          } else if (d.delete && i < pos) out -= Math.min(d.delete, pos - i);
        }
        return out;
      };
      ta.value = ytext.toString();
      if (document.activeElement === ta) ta.setSelectionRange(shift(a), shift(b));
    };
    ytext.observe(obs);
    return () => ytext.unobserve(obs);
  }, [ytext]);
  return (
    <div className="sl-notes" style={{ height }}>
      <textarea
        ref={ref}
        aria-label={t("notes.label")}
        placeholder={readOnly ? t("notes.empty") : t("notes.placeholder")}
        readOnly={readOnly || !ytext}
        onInput={(e) => ytext && syncPlain(ytext, (e.target as HTMLTextAreaElement).value)}
        onKeyDown={(e) => e.stopPropagation()}
      />
    </div>
  );
}
