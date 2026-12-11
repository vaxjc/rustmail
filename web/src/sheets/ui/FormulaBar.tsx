// Cuadro de nombre y barra de fórmulas (con autocompletado y ayuda de argumentos).

import { useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronUp } from "lucide-react";
import type { SheetController } from "./controller";
import { FormulaAssist, type AssistHandle } from "./FormulaAssist";

export function FormulaBar({ ctl, focusGrid }: { ctl: SheetController; focusGrid: () => void }) {
  const model = ctl.model;
  const ref = useRef<HTMLTextAreaElement>(null);
  const assistRef = useRef<AssistHandle>(null);
  const [nameText, setNameText] = useState<string | null>(null);
  const [tall, setTall] = useState(false);
  const ed = ctl.editing;
  const value = ed ? ed.text : ctl.editTextOf(ctl.sel.active.r, ctl.sel.active.c);

  useEffect(() => {
    const ta = ref.current;
    if (!ta || !ed?.inBar) return;
    if (document.activeElement !== ta) ta.focus();
  }, [ed?.inBar]);

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (assistRef.current?.key(e)) return;
    if (e.key === "Enter" && !e.altKey) {
      e.preventDefault();
      if (!ctl.commitEdit(e.ctrlKey || e.metaKey)) return;
      ctl.advance(e.shiftKey ? -1 : 1, 0);
      focusGrid();
    } else if (e.key === "Enter" && e.altKey) {
      e.preventDefault();
      const ta = e.currentTarget;
      const s = ta.selectionStart;
      ctl.setEditText(ta.value.slice(0, s) + "\n" + ta.value.slice(ta.selectionEnd), s + 1);
      requestAnimationFrame(() => ta.setSelectionRange(s + 1, s + 1));
    } else if (e.key === "Tab") {
      e.preventDefault();
      if (!ctl.commitEdit()) return;
      ctl.advance(0, e.shiftKey ? -1 : 1);
      focusGrid();
    } else if (e.key === "Escape") {
      e.preventDefault();
      ctl.cancelEdit();
      focusGrid();
    }
  };

  return (
    <div className={"sh-fbar" + (tall ? " tall" : "")}>
      <input
        className="sh-namebox"
        aria-label="Cuadro de nombre"
        value={nameText ?? ctl.nameBoxText()}
        onFocus={(e) => {
          setNameText(ctl.nameBoxText());
          requestAnimationFrame(() => e.target.select());
        }}
        onChange={(e) => setNameText(e.target.value)}
        onBlur={() => setNameText(null)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            if (!ctl.goTo(nameText ?? "")) ctl.notify("Referencia o nombre no válido");
            setNameText(null);
            focusGrid();
          } else if (e.key === "Escape") {
            setNameText(null);
            focusGrid();
          }
        }}
      />
      <span className="sh-fx" aria-hidden="true">
        fx
      </span>
      <div className="sh-fbar-input">
        <textarea
          ref={ref}
          aria-label="Contenido de la celda"
          value={value}
          readOnly={ctl.readOnly}
          rows={1}
          spellCheck={false}
          onFocus={() => {
            if (ctl.readOnly) return;
            if (!ctl.editing) ctl.startEdit({ mode: "edit", inBar: true });
            else if (!ctl.editing.inBar) {
              ctl.editing = { ...ctl.editing, inBar: true, mode: "edit" };
              ctl.changed();
            }
          }}
          onChange={(e) => {
            if (!ctl.editing) ctl.startEdit({ mode: "edit", inBar: true });
            ctl.setEditText(e.target.value, e.target.selectionStart);
          }}
          onSelect={(e) => {
            const c = e.currentTarget.selectionStart;
            if (ctl.editing && ctl.editing.caret !== c) {
              ctl.editing.caret = c;
              ctl.changed();
            }
          }}
          onBlur={() => {
            window.setTimeout(() => {
              const a = document.activeElement as HTMLElement | null;
              if (ctl.editing?.inBar && a !== ref.current && !a?.closest(".sh-grid,.sh-assist")) ctl.commitEdit();
            }, 0);
          }}
          onKeyDown={onKeyDown}
        />
        {ed?.inBar && (
          <FormulaAssist
            ref={assistRef}
            text={ed.text}
            caret={ed.caret}
            loc={model.formulaLocale}
            style={{ left: 0, top: "100%" }}
            onPick={(text, caret) => {
              ctl.setEditText(text, caret);
              requestAnimationFrame(() => {
                ref.current?.focus();
                ref.current?.setSelectionRange(caret, caret);
              });
            }}
          />
        )}
      </div>
      <button type="button" className="sh-fbar-expand" aria-label={tall ? "Reducir barra de fórmulas" : "Ampliar barra de fórmulas"} onClick={() => setTall(!tall)}>
        {tall ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
      </button>
    </div>
  );
}
