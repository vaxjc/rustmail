// Editor de texto enriquecido propio, ligado a un Y.Text. Un `contentEditable` cuyo DOM se pinta a mano
// desde el delta; las entradas (`beforeinput`) se traducen a operaciones sobre el Y.Text y el DOM se
// repinta conservando el cursor. Los cambios remotos (otros usuarios) mueven el cursor según su delta.
import { forwardRef, useEffect, useImperativeHandle, useLayoutEffect, useRef } from "react";
import * as Y from "yjs";
import { paragraphs } from "../model/richtext";
import { applyFormat, commonAttrs, insertText, paraAttrsAt, paragraphStart, typingAttrs, wordBoundary } from "../model/textops";
import type { Delta, TextAttrs, TextStyle, Theme } from "../model/types";
import { LOCAL } from "../model/ydoc";
import { applyStyle, listMarkers, markerLeft, paraStyle, runStyle } from "../render/style";

export type TextEditorHandle = {
  format: (attrs: TextAttrs) => void;
  attrs: () => TextAttrs;
  selectAll: () => void;
};

type Props = {
  ytext: Y.Text;
  base: TextStyle;
  theme: Theme;
  onAttrs?: (a: TextAttrs) => void;
  onExit?: () => void;
  onUndo?: (redo: boolean) => void;
  /** Alto del contenido (unidades de diapositiva) tras cada cambio, para que el cuadro crezca. */
  onHeight?: (h: number) => void;
  selectAllOnStart?: boolean;
};

function render(root: HTMLElement, t: Y.Text, base: TextStyle, theme: Theme) {
  const ps = paragraphs(t.toDelta() as Delta);
  const marks = listMarkers(ps);
  root.textContent = "";
  ps.forEach((p, i) => {
    const div = document.createElement("div");
    div.className = "sl-p";
    applyStyle(div, paraStyle(p.attrs, base));
    div.style.setProperty("--sl-ml", `${markerLeft(p.attrs, base)}px`);
    if (marks[i]) div.dataset.marker = marks[i];
    if (!p.runs.length) div.appendChild(document.createElement("br"));
    for (const r of p.runs) {
      const span = document.createElement("span");
      applyStyle(span, runStyle(r.attrs, theme));
      span.textContent = r.text;
      div.appendChild(span);
    }
    root.appendChild(div);
  });
}

function paraOf(root: HTMLElement, node: Node): HTMLElement | null {
  let n: Node | null = node;
  while (n && n.parentNode !== root) n = n.parentNode;
  return n instanceof HTMLElement ? n : null;
}

function domToOffset(root: HTMLElement, node: Node, offset: number): number {
  const paras = Array.from(root.children) as HTMLElement[];
  if (node === root) {
    let pos = 0;
    for (let i = 0; i < Math.min(offset, paras.length); i++) pos += (paras[i].textContent ?? "").length + 1;
    return pos;
  }
  const para = paraOf(root, node);
  if (!para) return 0;
  let pos = 0;
  for (const p of paras) {
    if (p === para) break;
    pos += (p.textContent ?? "").length + 1;
  }
  const r = document.createRange();
  r.setStart(para, 0);
  try {
    r.setEnd(node, offset);
  } catch {
    return pos;
  }
  return pos + r.toString().length;
}

function offsetToDom(root: HTMLElement, pos: number): [Node, number] {
  const paras = Array.from(root.children) as HTMLElement[];
  for (const p of paras) {
    const len = (p.textContent ?? "").length;
    if (pos <= len) {
      const walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
      let n = walker.nextNode();
      while (n) {
        const l = (n.textContent ?? "").length;
        if (pos <= l) return [n, pos];
        pos -= l;
        n = walker.nextNode();
      }
      return [p, 0];
    }
    pos -= len + 1;
  }
  const last = paras[paras.length - 1];
  return last ? [last, last.childNodes.length] : [root, 0];
}

/** Recoloca una posición según el delta de un cambio remoto. */
function transformPos(pos: number, delta: { retain?: number; insert?: unknown; delete?: number }[]): number {
  let i = 0;
  let out = pos;
  for (const d of delta) {
    if (d.retain) i += d.retain;
    else if (d.insert !== undefined) {
      const n = typeof d.insert === "string" ? d.insert.length : 1;
      if (i <= pos) out += n;
      i += n;
    } else if (d.delete) {
      if (i < pos) out -= Math.min(d.delete, pos - i);
    }
    if (i > pos) break;
  }
  return Math.max(0, out);
}

export const TextEditor = forwardRef<TextEditorHandle, Props>(function TextEditor({ ytext, base, theme, onAttrs, onExit, onUndo, onHeight, selectAllOnStart }, ref) {
  const root = useRef<HTMLDivElement>(null);
  const sel = useRef<[number, number]>([0, 0]);
  const pending = useRef<TextAttrs | null>(null);
  const composing = useRef(false);
  const props = useRef({ base, theme, onAttrs, onExit, onUndo, onHeight });
  props.current = { base, theme, onAttrs, onExit, onUndo, onHeight };

  const readSel = (): [number, number] => {
    const el = root.current;
    const s = window.getSelection();
    if (!el || !s || !s.rangeCount || !el.contains(s.anchorNode)) return sel.current;
    const a = domToOffset(el, s.anchorNode!, s.anchorOffset);
    const b = domToOffset(el, s.focusNode!, s.focusOffset);
    sel.current = [Math.min(a, b), Math.max(a, b)];
    return sel.current;
  };

  const writeSel = (start: number, end = start) => {
    const el = root.current;
    if (!el) return;
    const max = Math.max(0, ytext.length - 1);
    start = Math.min(start, max);
    end = Math.min(end, max);
    sel.current = [start, end];
    if (document.activeElement !== el) return;
    const [sn, so] = offsetToDom(el, start);
    const [en, eo] = offsetToDom(el, end);
    const s = window.getSelection();
    if (!s) return;
    const r = document.createRange();
    r.setStart(sn, so);
    r.setEnd(en, eo);
    s.removeAllRanges();
    s.addRange(r);
  };

  const emitAttrs = () => {
    const [a, b] = sel.current;
    const at = { ...commonAttrs(ytext, a, b), ...(pending.current ?? {}) };
    props.current.onAttrs?.(at);
  };

  const measure = () => {
    const el = root.current;
    if (!el || !props.current.onHeight) return;
    // Alto del contenido en unidades de diapositiva (el lienzo está escalado).
    const box = el.parentElement;
    const k = box ? box.getBoundingClientRect().height / (box.offsetHeight || 1) : 1;
    let h = 0;
    for (const c of Array.from(el.children) as HTMLElement[]) h = Math.max(h, c.offsetTop + c.offsetHeight);
    if (k > 0) props.current.onHeight(h + 10);
  };

  const repaint = (caret?: [number, number]) => {
    const el = root.current;
    if (!el || composing.current) return;
    render(el, ytext, props.current.base, props.current.theme);
    const [a, b] = caret ?? sel.current;
    writeSel(a, b);
    measure();
  };

  const doc = () => ytext.doc;
  const tx = (fn: () => void) => {
    const d = doc();
    if (d) d.transact(fn, LOCAL);
    else fn();
  };

  // Pintado inicial y suscripción a los cambios (propios y de otros).
  useLayoutEffect(() => {
    const el = root.current!;
    render(el, ytext, props.current.base, props.current.theme);
    el.focus({ preventScroll: true });
    if (selectAllOnStart) writeSel(0, Math.max(0, ytext.length - 1));
    else writeSel(Math.max(0, ytext.length - 1));
    emitAttrs();
    measure();
    const obs = (ev: Y.YTextEvent, tr: Y.Transaction) => {
      if (tr.origin === LOCAL) return; // lo propio ya fija el cursor
      const [a, b] = sel.current;
      const d = ev.delta as { retain?: number; insert?: unknown; delete?: number }[];
      repaint([transformPos(a, d), transformPos(b, d)]);
    };
    ytext.observe(obs);
    return () => ytext.unobserve(obs);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ytext]);

  // Cambios de tema o de estilo base: repintar.
  useEffect(() => {
    repaint();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [theme, base.fontSize, base.color, base.font, base.valign]);

  const replace = (start: number, end: number, text: string) => {
    let caret = start;
    tx(() => {
      const attrs = pending.current ?? typingAttrs(ytext, start);
      if (end > start) ytext.delete(start, end - start);
      caret = text ? insertText(ytext, start, text, attrs) : start;
      if (ytext.length === 0 || ytext.toString().slice(-1) !== "\n") ytext.insert(ytext.length, "\n");
    });
    pending.current = null;
    repaint([caret, caret]);
    emitAttrs();
  };

  const remove = (start: number, end: number) => {
    const max = ytext.length - 1; // el último «\n» no se borra
    const a = Math.max(0, Math.min(start, max));
    const b = Math.max(a, Math.min(end, max));
    if (b > a) tx(() => ytext.delete(a, b - a));
    repaint([a, a]);
    emitAttrs();
  };

  const format = (attrs: TextAttrs) => {
    const [a, b] = readSel();
    const charKeys = Object.keys(attrs).filter((k) => !["align", "list", "indent", "spacing"].includes(k));
    if (a === b && charKeys.length) {
      // Sin selección: se aplica a lo que se escriba a continuación (y los de párrafo, al párrafo).
      pending.current = { ...(pending.current ?? typingAttrs(ytext, a)), ...Object.fromEntries(charKeys.map((k) => [k, (attrs as Record<string, unknown>)[k]])) };
      const para = Object.fromEntries(Object.entries(attrs).filter(([k]) => !charKeys.includes(k)));
      if (Object.keys(para).length) tx(() => applyFormat(ytext, a, b, para));
    } else tx(() => applyFormat(ytext, a, b, attrs));
    repaint([a, b]);
    emitAttrs();
    root.current?.focus({ preventScroll: true });
  };

  useImperativeHandle(ref, () => ({
    format,
    attrs: () => commonAttrs(ytext, sel.current[0], sel.current[1]),
    selectAll: () => writeSel(0, Math.max(0, ytext.length - 1)),
  }));

  const toggle = (k: "b" | "i" | "u" | "s") => {
    const [a, b] = readSel();
    const cur = { ...commonAttrs(ytext, a, b), ...(pending.current ?? {}) };
    format({ [k]: cur[k] ? null : true } as TextAttrs);
  };

  const onBeforeInput = (e: InputEvent) => {
    if (composing.current || e.inputType === "insertCompositionText") return;
    const [a, b] = readSel();
    const t = ytext.toString();
    switch (e.inputType) {
      case "insertText":
      case "insertReplacementText":
        e.preventDefault();
        replace(a, b, e.data ?? e.dataTransfer?.getData("text/plain") ?? "");
        return;
      case "insertParagraph":
      case "insertLineBreak":
        e.preventDefault();
        // En un párrafo de lista vacío, Intro quita la viñeta en vez de crear otro.
        if (a === b && paraAttrsAt(ytext, a).list && t[a] === "\n" && (a === 0 || t[a - 1] === "\n")) {
          tx(() => applyFormat(ytext, a, a, { list: null as unknown as undefined, indent: null as unknown as undefined }));
          repaint([a, a]);
          emitAttrs();
          return;
        }
        replace(a, b, "\n");
        return;
      case "deleteContentBackward":
      case "deleteWordBackward":
      case "deleteSoftLineBackward":
      case "deleteHardLineBackward": {
        e.preventDefault();
        if (b > a) return remove(a, b);
        if (a === 0) return;
        // Retroceso al principio de un párrafo de lista: primero se quita la viñeta.
        if (t[a - 1] === "\n" || a === 0) {
          const pa = paraAttrsAt(ytext, a);
          if (pa.list || pa.indent) {
            tx(() => applyFormat(ytext, a, a, pa.indent ? { indent: pa.indent - 1 || (null as unknown as undefined) } : { list: null as unknown as undefined }));
            repaint([a, a]);
            emitAttrs();
            return;
          }
        }
        const from = e.inputType === "deleteWordBackward" ? wordBoundary(t, a, -1) : e.inputType === "deleteContentBackward" ? a - 1 : paragraphStart(ytext, a) || a - 1;
        return remove(from, a);
      }
      case "deleteContentForward":
      case "deleteWordForward":
      case "deleteSoftLineForward":
      case "deleteHardLineForward": {
        e.preventDefault();
        if (b > a) return remove(a, b);
        const to = e.inputType === "deleteWordForward" ? wordBoundary(t, a, 1) : a + 1;
        return remove(a, to);
      }
      case "deleteByCut":
      case "deleteContent":
      case "deleteByDrag":
        e.preventDefault();
        return remove(a, b);
      case "insertFromPaste":
      case "insertFromDrop":
      case "insertFromYank": {
        e.preventDefault();
        const text = e.dataTransfer?.getData("text/plain") ?? "";
        if (text) replace(a, b, text);
        return;
      }
      case "historyUndo":
      case "historyRedo":
        e.preventDefault();
        props.current.onUndo?.(e.inputType === "historyRedo");
        return;
      case "formatBold":
        e.preventDefault();
        return toggle("b");
      case "formatItalic":
        e.preventDefault();
        return toggle("i");
      case "formatUnderline":
        e.preventDefault();
        return toggle("u");
      default:
        // Cualquier otra cosa: se deja hacer al navegador y se sincroniza en `input`.
        return;
    }
  };

  /** Sincroniza el DOM (si el navegador lo cambió por su cuenta) con el Y.Text por diferencia. */
  const syncFromDom = () => {
    const el = root.current;
    if (!el) return;
    const domText = (Array.from(el.children) as HTMLElement[]).map((p) => p.textContent ?? "").join("\n") + "\n";
    const cur = ytext.toString();
    if (domText === cur) return;
    const [caret] = readSel();
    let p = 0;
    while (p < cur.length && p < domText.length && cur[p] === domText[p]) p++;
    let s = 0;
    while (s < cur.length - p && s < domText.length - p && cur[cur.length - 1 - s] === domText[domText.length - 1 - s]) s++;
    const del = cur.length - p - s;
    const ins = domText.slice(p, domText.length - s);
    tx(() => {
      const attrs = typingAttrs(ytext, p);
      if (del > 0) ytext.delete(p, del);
      if (ins) insertText(ytext, p, ins, attrs);
    });
    repaint([caret, caret]);
  };

  useEffect(() => {
    const el = root.current!;
    const bi = (e: Event) => onBeforeInput(e as InputEvent);
    const input = () => {
      if (!composing.current) syncFromDom();
    };
    const cs = () => (composing.current = true);
    const ce = () => {
      composing.current = false;
      syncFromDom();
    };
    const selChange = () => {
      if (document.activeElement !== el) return;
      const prev = sel.current;
      const next = readSel();
      if (prev[0] !== next[0] || prev[1] !== next[1]) {
        pending.current = null;
        emitAttrs();
      }
    };
    el.addEventListener("beforeinput", bi);
    el.addEventListener("input", input);
    el.addEventListener("compositionstart", cs);
    el.addEventListener("compositionend", ce);
    document.addEventListener("selectionchange", selChange);
    return () => {
      el.removeEventListener("beforeinput", bi);
      el.removeEventListener("input", input);
      el.removeEventListener("compositionstart", cs);
      el.removeEventListener("compositionend", ce);
      document.removeEventListener("selectionchange", selChange);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ytext]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    e.stopPropagation();
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      props.current.onExit?.();
      return;
    }
    if (mod && !e.altKey) {
      const k = e.key.toLowerCase();
      if (k === "b" || k === "i" || k === "u") {
        e.preventDefault();
        toggle(k);
        return;
      }
      if (k === "z") {
        e.preventDefault();
        props.current.onUndo?.(e.shiftKey);
        return;
      }
      if (k === "y") {
        e.preventDefault();
        props.current.onUndo?.(true);
        return;
      }
      if (k === "a") {
        e.preventDefault();
        writeSel(0, Math.max(0, ytext.length - 1));
        emitAttrs();
        return;
      }
    }
    if (e.key === "Tab") {
      e.preventDefault();
      const [a, b] = readSel();
      const pa = paraAttrsAt(ytext, a);
      const indent = Math.max(0, Math.min(4, (pa.indent ?? 0) + (e.shiftKey ? -1 : 1)));
      tx(() => applyFormat(ytext, a, b, { indent: indent || (null as unknown as undefined), ...(pa.list ? {} : e.shiftKey ? {} : { list: "bullet" }) }));
      repaint([a, b]);
      emitAttrs();
    }
  };

  return (
    <div
      ref={root}
      className="sl-editable"
      contentEditable
      suppressContentEditableWarning
      spellCheck
      onKeyDown={onKeyDown}
      onPointerDown={(e) => e.stopPropagation()}
      onCopy={(e) => e.stopPropagation()}
      onPaste={(e) => {
        e.stopPropagation();
        e.preventDefault();
        const text = e.clipboardData.getData("text/plain");
        if (text && !text.startsWith(CLIP_MARK)) {
          const [a, b] = readSel();
          replace(a, b, text);
        }
      }}
      onCut={(e) => e.stopPropagation()}
    />
  );
});

/** Prefijo del portapapeles para elementos y diapositivas de RustMail. */
export const CLIP_MARK = "RUSTMAIL-SLIDES:";
