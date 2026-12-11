// "/" menu: typing "/" at the start of a line (or after a space) shows a list of blocks
// to insert; it filters as you keep typing and you pick with the arrows and Enter.
import { useEffect, useMemo, useState } from "react";
import type { Editor } from "@tiptap/core";
import { type TFunction, intlLocale } from "../lib/i18n";
import { useT, type DocsKey } from "./i18n";

type Id = "p" | "h1" | "h2" | "h3" | "ul" | "ol" | "task" | "table" | "quote" | "code" | "hr" | "pb" | "toc";
type Item = { id: Id | "date"; label: string; hint: string; keys: string; run: (e: Editor) => void };

const RUN: [Id, (e: Editor) => void][] = [
  ["p", (e) => e.chain().focus().setParagraph().run()],
  ["h1", (e) => e.chain().focus().setHeading({ level: 1 }).run()],
  ["h2", (e) => e.chain().focus().setHeading({ level: 2 }).run()],
  ["h3", (e) => e.chain().focus().setHeading({ level: 3 }).run()],
  ["ul", (e) => e.chain().focus().toggleBulletList().run()],
  ["ol", (e) => e.chain().focus().toggleOrderedList().run()],
  ["task", (e) => e.chain().focus().toggleTaskList().run()],
  ["table", (e) => e.chain().focus().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run()],
  ["quote", (e) => e.chain().focus().setParagraph().setBlockquote().run()],
  ["code", (e) => e.chain().focus().setCodeBlock().run()],
  ["hr", (e) => e.chain().focus().setHorizontalRule().run()],
  ["pb", (e) => e.chain().focus().setPageBreak().run()],
  ["toc", (e) => e.chain().focus().insertToc().run()],
];

/** Menu blocks in the active language (computed when opened, not when the module loads). */
function items(t: TFunction<DocsKey>): Item[] {
  return [
    ...RUN.map(([id, run]) => ({ id, label: t(`slash.${id}`), hint: t(`slash.${id}.hint`), keys: t(`slash.${id}.keys`), run })),
    {
      id: "date",
      label: t("slash.date"),
      hint: new Date().toLocaleDateString(intlLocale()),
      keys: t("slash.date.keys"),
      run: (e) => e.chain().focus().insertContent(new Date().toLocaleDateString(intlLocale(), { day: "numeric", month: "long", year: "numeric" })).run(),
    },
  ];
}

const norm = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

type State = { from: number; to: number; query: string; x: number; y: number } | null;

function detect(editor: Editor): State {
  const { selection } = editor.state;
  if (!selection.empty || !editor.isEditable) return null;
  const $p = selection.$from;
  if (!$p.parent.isTextblock || $p.parent.type.name === "codeBlock") return null;
  const before = $p.parent.textBetween(0, $p.parentOffset, undefined, "￼");
  const m = before.match(/(?:^|\s)\/([\p{L}\d ]{0,20})$/u);
  if (!m || m[1].endsWith("  ")) return null;
  const from = selection.from - m[1].length - 1;
  const coords = editor.view.coordsAtPos(from);
  const host = editor.view.dom.closest(".doc-page")?.getBoundingClientRect();
  return { from, to: selection.from, query: m[1], x: coords.left - (host?.left ?? 0), y: coords.bottom - (host?.top ?? 0) };
}

export function SlashMenu({ editor }: { editor: Editor }) {
  const t = useT();
  const [st, setSt] = useState<State>(null);
  const [idx, setIdx] = useState(0);
  const [closedAt, setClosedAt] = useState<number | null>(null);

  useEffect(() => {
    const upd = () => {
      const s = detect(editor);
      setSt(s && s.from !== closedAt ? s : null);
    };
    editor.on("transaction", upd);
    return () => {
      editor.off("transaction", upd);
    };
  }, [editor, closedAt]);

  const list = useMemo(() => {
    if (!st) return [];
    const q = norm(st.query.trim());
    return items(t).filter((i) => !q || norm(i.label).includes(q) || norm(i.keys).includes(q));
  }, [st, t]);
  useEffect(() => setIdx(0), [st?.query]);

  const pick = (it: Item | undefined) => {
    if (!it || !st) return;
    editor.chain().focus().deleteRange({ from: st.from, to: st.to }).run();
    it.run(editor);
    setSt(null);
  };

  useEffect(() => {
    if (!st || !list.length) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "ArrowDown") setIdx((i) => (i + 1) % list.length);
      else if (e.key === "ArrowUp") setIdx((i) => (i - 1 + list.length) % list.length);
      else if (e.key === "Enter" || e.key === "Tab") pick(list[idx]);
      else if (e.key === "Escape") {
        setClosedAt(st.from);
        setSt(null);
      } else return;
      e.preventDefault();
      e.stopPropagation();
    };
    editor.view.dom.addEventListener("keydown", onKey, true);
    return () => editor.view.dom.removeEventListener("keydown", onKey, true);
  });

  if (!st || !list.length) return null;
  return (
    <div className="doc-slash popover" role="listbox" aria-label={t("slash.label")} style={{ left: Math.max(0, st.x), top: st.y + 4 }}>
      {list.map((it, i) => (
        <button
          key={it.id}
          type="button"
          role="option"
          aria-selected={i === idx}
          className={i === idx ? "on" : ""}
          onMouseDown={(e) => e.preventDefault()}
          onMouseEnter={() => setIdx(i)}
          onClick={() => pick(it)}
        >
          <span>{it.label}</span>
          <span className="muted small">{it.hint}</span>
        </button>
      ))}
    </div>
  );
}
