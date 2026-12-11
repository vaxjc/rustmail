// Documents dialogs and panels: link, page setup, word count, special characters,
// footnote, keyboard shortcuts and find and replace.
import { useEffect, useMemo, useRef, useState } from "react";
import type { Editor } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { ChevronDown, ChevronUp, X } from "lucide-react";
import { Dialog } from "../lib/ui";
import { setHighlights } from "./extensions";
import { pageCount, type PageLayout } from "./pagination";
import { formatNumber } from "../lib/i18n";
import { t as tx, useT } from "./i18n";

// ---------- Link ----------

export function LinkDialog({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  const t = useT();
  const { from, to, empty } = editor.state.selection;
  const [url, setUrl] = useState<string>((editor.getAttributes("link").href as string) ?? "");
  const [text, setText] = useState(empty ? "" : editor.state.doc.textBetween(from, to, " "));
  const save = () => {
    let href = url.trim();
    if (!href) {
      editor.chain().focus().extendMarkRange("link").unsetLink().run();
      onClose();
      return;
    }
    if (!/^(https?:|mailto:|tel:|#|\/)/i.test(href)) href = /@/.test(href) && !/\//.test(href) ? `mailto:${href}` : `https://${href}`;
    if (empty && !editor.isActive("link")) {
      const label = text.trim() || href;
      editor.chain().focus().insertContent({ type: "text", text: label, marks: [{ type: "link", attrs: { href } }] }).run();
    } else editor.chain().focus().extendMarkRange("link").setLink({ href }).run();
    onClose();
  };
  return (
    <Dialog
      title={t("link.title")}
      onClose={onClose}
      footer={
        <>
          {editor.isActive("link") && (
            <button type="button" className="btn outline" onClick={() => { editor.chain().focus().extendMarkRange("link").unsetLink().run(); onClose(); }}>
              {t("link.remove")}
            </button>
          )}
          <button type="button" className="btn primary" onClick={save}>
            {t("action.apply")}
          </button>
        </>
      }
    >
      {empty && !editor.isActive("link") && (
        <label className="field">
          <span>{t("link.text")}</span>
          <input value={text} onChange={(e) => setText(e.target.value)} />
        </label>
      )}
      <label className="field">
        <span>{t("link.address")}</span>
        <input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://…" onKeyDown={(e) => e.key === "Enter" && save()} />
      </label>
    </Dialog>
  );
}

// ---------- Page setup ----------

export function PageSetupDialog({ layout, canEdit, onSave, onClose }: { layout: PageLayout; canEdit: boolean; onSave: (l: PageLayout) => void; onClose: () => void }) {
  const t = useT();
  const [l, setL] = useState<PageLayout>(layout);
  const margin = (k: keyof PageLayout["margins"], label: string) => (
    <label className="field">
      <span>{t("setup.marginMm", { label })}</span>
      <input type="number" min={5} max={80} value={l.margins[k]} disabled={!canEdit} onChange={(e) => setL({ ...l, margins: { ...l.margins, [k]: Math.max(5, Math.min(80, Number(e.target.value) || 0)) } })} />
    </label>
  );
  return (
    <Dialog
      title={t("setup.title")}
      onClose={onClose}
      width={520}
      footer={
        canEdit ? (
          <button type="button" className="btn primary" onClick={() => { onSave(l); onClose(); }}>
            {t("setup.ok")}
          </button>
        ) : undefined
      }
    >
      <div className="doc-setup">
        <fieldset className="doc-setup-row" disabled={!canEdit}>
          <legend>{t("setup.format")}</legend>
          <label className="doc-radio">
            <input type="radio" checked={!l.pageless} onChange={() => setL({ ...l, pageless: false })} /> {t("setup.pages")}
          </label>
          <label className="doc-radio">
            <input type="radio" checked={l.pageless} onChange={() => setL({ ...l, pageless: true })} /> {t("setup.pageless")}
          </label>
        </fieldset>
        <label className="field">
          <span>{t("setup.paperSize")}</span>
          <select value={l.size} disabled={!canEdit} onChange={(e) => setL({ ...l, size: e.target.value as PageLayout["size"] })}>
            <option value="a4">{t("setup.a4")}</option>
            <option value="letter">{t("setup.letter")}</option>
          </select>
        </label>
        <div className="doc-setup-grid">
          {margin("top", t("setup.top"))}
          {margin("bottom", t("setup.bottom"))}
          {margin("left", t("setup.left"))}
          {margin("right", t("setup.right"))}
        </div>
        <label className="field">
          <span>{t("setup.header")}</span>
          <input value={l.header} disabled={!canEdit} onChange={(e) => setL({ ...l, header: e.target.value })} placeholder={t("setup.headerPlaceholder")} />
        </label>
        <label className="field">
          <span>{t("setup.footer")}</span>
          <input value={l.footer} disabled={!canEdit} onChange={(e) => setL({ ...l, footer: e.target.value })} placeholder={t("setup.footerPlaceholder")} />
        </label>
        <label className="doc-radio">
          <input type="checkbox" checked={l.pageNumbers} disabled={!canEdit} onChange={(e) => setL({ ...l, pageNumbers: e.target.checked })} /> {t("setup.pageNumbers")}
        </label>
        <p className="muted small">{t("setup.hint")}</p>
      </div>
    </Dialog>
  );
}

// ---------- Word count ----------

function countWords(text: string) {
  return (text.match(/[\p{L}\p{N}][\p{L}\p{N}'’-]*/gu) ?? []).length;
}

export function WordCountDialog({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  const t = useT();
  const doc = editor.state.doc;
  const all = doc.textBetween(0, doc.content.size, "\n", " ");
  const { from, to, empty } = editor.state.selection;
  const sel = empty ? "" : doc.textBetween(from, to, "\n", " ");
  const rows: [string, number, number | null][] = [
    [t("count.pages"), pageCount(editor), null],
    [t("count.words"), countWords(all), sel ? countWords(sel) : null],
    [t("count.chars"), all.replace(/\n/g, "").length, sel ? sel.replace(/\n/g, "").length : null],
    [t("count.charsNoSpaces"), all.replace(/\s/g, "").length, sel ? sel.replace(/\s/g, "").length : null],
  ];
  return (
    <Dialog title={t("count.title")} onClose={onClose}>
      <table className="doc-count">
        <thead>
          <tr>
            <th />
            <th>{t("count.document")}</th>
            {sel && <th>{t("count.selection")}</th>}
          </tr>
        </thead>
        <tbody>
          {rows.map(([k, v, s]) => (
            <tr key={k}>
              <th scope="row">{k}</th>
              <td>{formatNumber(v)}</td>
              {sel && <td>{s === null ? "—" : formatNumber(s)}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </Dialog>
  );
}

// ---------- Special characters ----------

const SPECIAL = [
  ["chars.punctuation", "«»“”‘’—–…•·¿¡§¶†‡‰№"],
  ["chars.symbols", "©®™°±×÷≠≤≥≈∞√∑∏∫πµΩ∆∂"],
  ["chars.currency", "€£$¥¢₿₹₩"],
  ["chars.arrows", "←→↑↓↔↕⇐⇒⇔↩↪"],
  ["chars.fractions", "½⅓⅔¼¾⅛¹²³⁴⁰₀₁₂₃"],
  ["chars.letters", "áéíóúüñÁÉÍÓÚÜÑçÇàèìòùâêîôûãõäëïöøåæœß"],
  ["chars.greek", "αβγδεζηθικλμνξοπρστυφχψω"],
  ["chars.other", "✓✗★☆♥♦♣♠☐☑☎✉☀☁☂♪"],
] as const;

export function SpecialCharsDialog({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  const t = useT();
  return (
    <Dialog title={t("chars.title")} onClose={onClose} width={520}>
      <div className="doc-chars">
        {SPECIAL.map(([group, chars]) => (
          <section key={group}>
            <h3>{t(group)}</h3>
            <div className="doc-chars-grid">
              {[...chars].map((c) => (
                <button key={c} type="button" title={t("chars.insert", { char: c })} onClick={() => editor.chain().focus().insertContent(c).run()}>
                  {c}
                </button>
              ))}
            </div>
          </section>
        ))}
      </div>
    </Dialog>
  );
}

// ---------- Footnote ----------

export function FootnoteDialog({ initial, onSave, onDelete, onClose }: { initial: string; onSave: (t: string) => void; onDelete?: () => void; onClose: () => void }) {
  const t = useT();
  const [text, setText] = useState(initial);
  return (
    <Dialog
      title={t("footnote.title")}
      onClose={onClose}
      footer={
        <>
          {onDelete && (
            <button type="button" className="btn outline" onClick={() => { onDelete(); onClose(); }}>
              {t("footnote.delete")}
            </button>
          )}
          <button type="button" className="btn primary" disabled={!text.trim()} onClick={() => { onSave(text.trim()); onClose(); }}>
            {t("action.save")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("footnote.text")}</span>
        <textarea rows={3} value={text} onChange={(e) => setText(e.target.value)} />
      </label>
    </Dialog>
  );
}

// ---------- Keyboard shortcuts ----------

/** Shortcuts: label and keys (with "Shift"/"Enter", translated when shown). */
const SHORTCUTS = () =>
  [
    [tx("keys.biu"), "Ctrl+B / Ctrl+I / Ctrl+U"],
    [tx("keys.strike"), "Ctrl+Shift+S"],
    [tx("keys.headings"), "Ctrl+Alt+1 … 6"],
    [tx("keys.normal"), "Ctrl+Alt+0"],
    [tx("keys.lists"), "Ctrl+Shift+8 / 7 / 9"],
    [tx("keys.indent"), "Tab / Shift+Tab"],
    [tx("keys.align"), "Ctrl+Shift+L / E / R / J"],
    [tx("keys.link"), "Ctrl+K"],
    [tx("keys.comment"), "Ctrl+Alt+M"],
    [tx("keys.pageBreak"), "Ctrl+Enter"],
    [tx("keys.find"), "Ctrl+F / Ctrl+H"],
    [tx("keys.undo"), "Ctrl+Z / Ctrl+Y"],
    [tx("keys.print"), "Ctrl+P"],
    [tx("keys.save"), "Ctrl+S"],
    [tx("keys.slash"), tx("keys.slashKey")],
    [tx("keys.markdown"), tx("keys.markdownKeys")],
  ].map(([label, keys]) => [label, keys.replace(/Shift/g, tx("key.shift")).replace(/Enter/g, tx("key.enter"))] as const);

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  return (
    <Dialog title={t("keys.title")} onClose={onClose} width={600}>
      <table className="doc-count doc-keys">
        <tbody>
          {SHORTCUTS().map(([k, v]) => (
            <tr key={k}>
              <th scope="row">{k}</th>
              <td>
                <kbd>{v}</kbd>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="muted small">{t("keys.mac")}</p>
    </Dialog>
  );
}

// ---------- Find and replace ----------

type Match = { from: number; to: number };

export function findMatches(doc: PMNode, query: string, matchCase: boolean): Match[] {
  if (!query) return [];
  const q = matchCase ? query : query.toLocaleLowerCase();
  const out: Match[] = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    let text = "";
    const map: number[] = [];
    node.forEach((child, off) => {
      if (child.isText) {
        const s = child.text ?? "";
        for (let i = 0; i < s.length; i++) map.push(pos + 1 + off + i);
        text += s;
      } else {
        map.push(pos + 1 + off);
        text += "￼";
      }
    });
    const hay = matchCase ? text : text.toLocaleLowerCase();
    let i = hay.indexOf(q);
    while (i >= 0) {
      out.push({ from: map[i], to: map[i + q.length - 1] + 1 });
      i = hay.indexOf(q, i + Math.max(1, q.length));
    }
    return false;
  });
  return out;
}

export function FindReplace({ editor, replace: showReplace, canEdit, onClose }: { editor: Editor; replace: boolean; canEdit: boolean; onClose: () => void }) {
  const t = useT();
  const [q, setQ] = useState(() => {
    const { from, to, empty } = editor.state.selection;
    return empty ? "" : editor.state.doc.textBetween(from, to, " ").slice(0, 100);
  });
  const [r, setR] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  const [withReplace, setWithReplace] = useState(showReplace && canEdit);
  const [idx, setIdx] = useState(0);
  const [version, setVersion] = useState(0);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const bump = () => setVersion((v) => v + 1);
    editor.on("update", bump);
    return () => {
      editor.off("update", bump);
    };
  }, [editor]);
  useEffect(() => setWithReplace((w) => w || (showReplace && canEdit)), [showReplace, canEdit]);
  useEffect(() => input.current?.select(), []);

  // eslint-disable-next-line react-hooks/exhaustive-deps
  const matches = useMemo(() => findMatches(editor.state.doc, q, matchCase), [editor, q, matchCase, version]);
  const cur = matches.length ? Math.min(idx, matches.length - 1) : -1;

  useEffect(() => {
    setHighlights(editor, "search", matches.map((m, i) => ({ ...m, cls: i === cur ? "doc-find cur" : "doc-find" })));
  }, [editor, matches, cur]);
  useEffect(() => () => setHighlights(editor, "search", []), [editor]);

  const go = (d: number) => {
    if (!matches.length) return;
    const n = (cur + d + matches.length) % matches.length;
    setIdx(n);
    const m = matches[n];
    editor.commands.setTextSelection({ from: m.from, to: m.to });
    const dom = editor.view.domAtPos(m.from).node as HTMLElement;
    (dom.nodeType === 1 ? dom : dom.parentElement)?.scrollIntoView({ block: "center", behavior: "smooth" });
  };

  const replaceOne = () => {
    if (cur < 0) return;
    const m = matches[cur];
    editor.chain().focus().insertContentAt({ from: m.from, to: m.to }, r ? { type: "text", text: r } : "").run();
  };
  const replaceAll = () => {
    if (!matches.length) return;
    let tr = editor.state.tr;
    for (const m of [...matches].reverse()) tr = r ? tr.insertText(r, m.from, m.to) : tr.delete(m.from, m.to);
    editor.view.dispatch(tr);
  };

  return (
    <div className="doc-find-box" role="dialog" aria-label={t("find.label")}>
      <div className="doc-find-row">
        <input
          ref={input}
          className="doc-input"
          value={q}
          aria-label={t("find.find")}
          placeholder={t("find.placeholder")}
          onChange={(e) => { setQ(e.target.value); setIdx(0); }}
          onKeyDown={(e) => {
            if (e.key === "Enter") go(e.shiftKey ? -1 : 1);
            if (e.key === "Escape") onClose();
          }}
        />
        <span className="muted small doc-find-count">{q ? (matches.length ? t("find.position", { current: cur + 1, total: matches.length }) : t("find.none")) : ""}</span>
        <button type="button" className="icon-btn" aria-label={t("find.previous")} onClick={() => go(-1)}>
          <ChevronUp size={18} />
        </button>
        <button type="button" className="icon-btn" aria-label={t("find.next")} onClick={() => go(1)}>
          <ChevronDown size={18} />
        </button>
        <button type="button" className="icon-btn" aria-label={t("action.close")} onClick={onClose}>
          <X size={18} />
        </button>
      </div>
      {withReplace ? (
        <div className="doc-find-row">
          <input className="doc-input" value={r} aria-label={t("find.replaceWith")} placeholder={t("find.replaceWith")} onChange={(e) => setR(e.target.value)} onKeyDown={(e) => e.key === "Escape" && onClose()} />
          <button type="button" className="btn outline small" disabled={cur < 0} onClick={replaceOne}>
            {t("find.replace")}
          </button>
          <button type="button" className="btn outline small" disabled={!matches.length} onClick={replaceAll}>
            {t("find.all")}
          </button>
        </div>
      ) : null}
      <div className="doc-find-row small">
        <label className="doc-radio">
          <input type="checkbox" checked={matchCase} onChange={(e) => setMatchCase(e.target.checked)} /> {t("find.matchCase")}
        </label>
        {canEdit && !withReplace && (
          <button type="button" className="link-btn" onClick={() => setWithReplace(true)}>
            {t("find.showReplace")}
          </button>
        )}
      </div>
    </div>
  );
}
