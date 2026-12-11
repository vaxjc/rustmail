// Function autocomplete and argument help while typing a formula.

import { forwardRef, useImperativeHandle, useMemo, useState, type CSSProperties } from "react";
import { allFunctions, CATEGORY_LABELS, fnAtCursor, getFunction, partialFunctionAt, type FnSpec, type FormulaLocale } from "../engine";
import { useT } from "../i18n";

export interface AssistHandle {
  /** Returns true if the autocomplete used the key. */
  key(e: { key: string; preventDefault(): void }): boolean;
}

const fold = (s: string) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toUpperCase();

function nameFor(f: FnSpec, loc: FormulaLocale) {
  return loc.names === "es" ? f.es : f.name;
}

export function suggestions(word: string, loc: FormulaLocale, limit = 8): FnSpec[] {
  const w = fold(word);
  if (!w) return [];
  const all = allFunctions();
  const starts: FnSpec[] = [];
  const contains: FnSpec[] = [];
  for (const f of all) {
    const n = fold(nameFor(f, loc));
    const other = fold(loc.names === "es" ? f.name : f.es);
    if (n.startsWith(w)) starts.push(f);
    else if (other.startsWith(w) || n.includes(w)) contains.push(f);
  }
  starts.sort((a, b) => nameFor(a, loc).length - nameFor(b, loc).length || nameFor(a, loc).localeCompare(nameFor(b, loc)));
  return [...starts, ...contains].slice(0, limit);
}

export const FormulaAssist = forwardRef<
  AssistHandle,
  { text: string; caret: number; loc: FormulaLocale; style: CSSProperties; onPick: (text: string, caret: number) => void }
>(function FormulaAssist({ text, caret, loc, style, onPick }, ref) {
  const t = useT();
  const [active, setActive] = useState(0);
  const [dismissedAt, setDismissedAt] = useState<string | null>(null);
  const partial = useMemo(() => partialFunctionAt(text, caret), [text, caret]);
  const list = useMemo(() => (partial && dismissedAt !== text ? suggestions(partial.word, loc) : []), [partial, loc, dismissedAt, text]);
  const help = useMemo(() => {
    const at = fnAtCursor(text, caret, loc);
    if (!at) return null;
    const f = getFunction(at.name);
    return f ? { f, arg: at.argIndex } : null;
  }, [text, caret, loc]);
  const idx = Math.min(active, Math.max(0, list.length - 1));

  const pick = (f: FnSpec) => {
    if (!partial) return;
    const name = nameFor(f, loc);
    const after = text.slice(caret);
    const addParen = !after.startsWith("(");
    const next = text.slice(0, partial.start) + name + (addParen ? "(" : "") + after;
    onPick(next, partial.start + name.length + 1);
    setActive(0);
  };

  useImperativeHandle(ref, () => ({
    key(e) {
      if (!list.length) return false;
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setActive((idx + 1) % list.length);
        return true;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setActive((idx - 1 + list.length) % list.length);
        return true;
      }
      if (e.key === "Tab" || (e.key === "Enter" && partial && partial.word.length > 0 && list.length)) {
        e.preventDefault();
        pick(list[idx]);
        return true;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setDismissedAt(text);
        return true;
      }
      return false;
    },
  }));

  if (!list.length && !help) return null;
  return (
    <div className="sh-assist" style={style} onMouseDown={(e) => e.preventDefault()}>
      {list.length > 0 ? (
        <ul role="listbox" aria-label={t("tb.functions")}>
          {list.map((f, i) => (
            <li key={f.name} role="option" aria-selected={i === idx} className={i === idx ? "on" : ""} onMouseEnter={() => setActive(i)} onClick={() => pick(f)}>
              <b>{nameFor(f, loc)}</b>
              <span>{f.desc}</span>
            </li>
          ))}
        </ul>
      ) : (
        help && <ArgHelp f={help.f} arg={help.arg} loc={loc} />
      )}
    </div>
  );
});

export function ArgHelp({ f, arg, loc }: { f: FnSpec; arg: number; loc: FormulaLocale }) {
  const sep = loc.argSep + " ";
  // With repeatable arguments ("value2, ...") the highlight stays on the last one.
  const repeat = f.args.findIndex((a) => a.includes("..."));
  const hi = repeat >= 0 && arg >= repeat ? Math.max(0, repeat - 1) : arg;
  return (
    <div className="sh-arghelp">
      <div className="sh-arghelp-sig">
        <b>{nameFor(f, loc)}</b>(
        {f.args.map((a, i) => (
          <span key={i}>
            {i > 0 && sep}
            <span className={i === hi ? "on" : ""}>{a}</span>
          </span>
        ))}
        )
      </div>
      <div className="sh-arghelp-desc">{f.desc}</div>
      <div className="sh-arghelp-cat">{CATEGORY_LABELS[f.cat] ?? f.cat}</div>
    </div>
  );
}
