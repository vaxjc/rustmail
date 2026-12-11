// Presentations AI: create from a topic or document, improve a slide's text and
// generate speaker notes. Everything is previewed before applying it.
import { useState } from "react";
import { FileText, X } from "lucide-react";
import { AiIcon } from "../../lib/AiIcon";
import { DrivePicker } from "../../drive/Picker";
import { errText, type Item } from "../../drive/driveApi";
import { deckFromOutline } from "../model/layouts";
import { plainText, plainToDelta, bulletsToDelta, paragraphs, fromParagraphs } from "../model/richtext";
import type { Deck, Slide, SlideElement } from "../model/types";
import type { DeckStore } from "../model/ydoc";
import { slidesApi, toOutline, type AiOutline } from "../data/slidesApi";
import { useT } from "../editor.i18n";

type Tab = "create" | "improve" | "notes";

// Roles are sent to the server as part of the AI request (not shown in the UI): not translated.
const ROLE: Record<string, string> = { title: "título", subtitle: "subtítulo", body: "cuerpo", body2: "cuerpo", caption: "leyenda" };

/** A slide's text blocks (in reading order). */
export function textBlocks(slide: Slide): { el: SlideElement & { text: import("../model/types").Delta }; role: string; text: string }[] {
  return slide.elements
    .filter((e): e is SlideElement & { text: import("../model/types").Delta } => (e.type === "text" || e.type === "shape") && plainText(e.text).trim() !== "")
    .sort((a, b) => (a.placeholder === "title" ? -1 : b.placeholder === "title" ? 1 : a.y - b.y || a.x - b.x))
    .map((e) => ({ el: e, role: ROLE[e.placeholder ?? ""] ?? (e.type === "shape" ? "forma" : "texto"), text: plainText(e.text) }));
}

/** Replaces a block's text keeping the format of the first run of each paragraph. */
function replaceText(delta: import("../model/types").Delta, text: string) {
  const old = paragraphs(delta);
  const lines = text.split("\n");
  return fromParagraphs(lines.map((l, i) => ({ runs: l ? [{ text: l, attrs: (old[Math.min(i, old.length - 1)]?.runs[0]?.attrs ?? {}) }] : [], attrs: old[Math.min(i, old.length - 1)]?.attrs ?? {} })));
}

export function AiPanel({ store, deck, slide, onClose, onGoto, title }: { store: DeckStore; deck: Deck; slide: Slide; onClose: () => void; onGoto: (id: string) => void; title: string }) {
  const t = useT();
  const [tab, setTab] = useState<Tab>(deck.slides.length <= 1 && !textBlocks(deck.slides[0] ?? slide).length ? "create" : "improve");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Create
  const [topic, setTopic] = useState("");
  const [doc, setDoc] = useState<Item | null>(null);
  const [count, setCount] = useState(8);
  const [picker, setPicker] = useState(false);
  const [outline, setOutline] = useState<AiOutline | null>(null);
  // Improve
  const [instruction, setInstruction] = useState("");
  const [improved, setImproved] = useState<{ id: string; before: string; after: string }[] | null>(null);
  // Notes
  const [notes, setNotes] = useState<string | null>(null);

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const applyOutline = (mode: "append" | "replace") => {
    if (!outline) return;
    const d = deckFromOutline(toOutline(outline), deck.theme, deck.size);
    if (mode === "replace") {
      store.transact(() => {
        store.slides.delete(0, store.slides.length);
        store.insertSlides(0, d.slides);
      });
    } else {
      const slides = d.slides[0]?.layout === "title" && deck.slides.length > 1 ? d.slides.slice(1) : d.slides;
      store.insertSlides(deck.slides.length, slides);
    }
    onGoto(d.slides[0]?.id ?? slide.id);
    setOutline(null);
  };

  const blocks = textBlocks(slide);

  return (
    <aside className="sl-panel sl-ai" aria-label={t("ai.panel")}>
      <header className="sl-panel-head">
        <h2>
          <AiIcon size={18} /> {t("ai.help")}
        </h2>
        <button type="button" className="icon-btn" aria-label={t("fmt.closePanel")} onClick={onClose}>
          <X size={18} />
        </button>
      </header>
      <div className="sl-seg sl-ai-tabs" role="tablist">
        {(
          [
            ["create", "ai.tabCreate"],
            ["improve", "ai.tabImprove"],
            ["notes", "ai.tabNotes"],
          ] as const
        ).map(([k, l]) => (
          <button key={k} type="button" role="tab" aria-selected={tab === k} className={tab === k ? "on" : ""} onClick={() => setTab(k)}>
            {t(l)}
          </button>
        ))}
      </div>
      <div className="sl-panel-body" onKeyDown={(e) => e.stopPropagation()}>
        {error && <p className="sl-error">{error}</p>}
        {tab === "create" && !outline && (
          <>
            <p className="sl-hint">{t("ai.createHint")}</p>
            <label className="sl-field">
              <span>{t("ai.topic")}</span>
              <textarea rows={4} value={topic} onChange={(e) => setTopic(e.target.value)} placeholder={t("ai.topicPlaceholder")} />
            </label>
            <div className="sl-row">
              <button type="button" className="btn outline small" onClick={() => setPicker(true)}>
                <FileText size={16} /> {doc ? t("ai.changeDoc") : t("ai.useDoc")}
              </button>
              {doc && (
                <span className="sl-chip">
                  {doc.name}
                  <button type="button" aria-label={t("ai.removeDoc")} onClick={() => setDoc(null)}>
                    <X size={12} />
                  </button>
                </span>
              )}
            </div>
            <label className="sl-num">
              <span>{t("ai.slides")}</span>
              <input type="number" min={3} max={20} value={count} onChange={(e) => setCount(Math.max(3, Math.min(20, Number(e.target.value) || 8)))} />
            </label>
            <button
              type="button"
              className="btn primary"
              disabled={busy || (!topic.trim() && !doc)}
              onClick={() => run(async () => setOutline((await slidesApi.outline({ topic: topic.trim() || undefined, document_id: doc?.id, slides: count })).outline))}
            >
              <AiIcon size={16} /> {busy ? t("ai.generating") : t("ai.generateOutline")}
            </button>
            {picker && (
              <DrivePicker
                title={t("ai.pickDoc")}
                mode="files"
                confirmLabel={t("ai.use")}
                onClose={() => setPicker(false)}
                onPick={(_f, files) => {
                  setDoc(files[0] ?? null);
                  setPicker(false);
                }}
              />
            )}
          </>
        )}
        {tab === "create" && outline && (
          <>
            <h3 className="sl-ai-title">{outline.title}</h3>
            {outline.subtitle && <p className="sl-hint">{outline.subtitle}</p>}
            <ol className="sl-ai-outline">
              {outline.slides.map((s, i) => (
                <li key={i}>
                  <strong>{s.title}</strong>
                  {s.bullets.length > 0 && (
                    <ul>
                      {s.bullets.map((b, j) => (
                        <li key={j}>{b}</li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ol>
            <div className="sl-row wrap">
              <button type="button" className="btn primary small" onClick={() => applyOutline("append")}>
                {t("ai.append")}
              </button>
              <button type="button" className="btn outline small" onClick={() => applyOutline("replace")}>
                {t("ai.replace")}
              </button>
              <button type="button" className="btn text small" onClick={() => setOutline(null)}>
                {t("ai.discard")}
              </button>
            </div>
          </>
        )}
        {tab === "improve" && (
          <>
            <p className="sl-hint">{t("ai.improveHint")}</p>
            {!blocks.length && <p className="sl-hint">{t("ai.noText")}</p>}
            {!improved && blocks.length > 0 && (
              <>
                <label className="sl-field">
                  <span>{t("ai.instructions")}</span>
                  <input type="text" value={instruction} onChange={(e) => setInstruction(e.target.value)} placeholder={t("ai.instructionsPlaceholder")} />
                </label>
                <button
                  type="button"
                  className="btn primary"
                  disabled={busy}
                  onClick={() =>
                    run(async () => {
                      const r = await slidesApi.improve({ blocks: blocks.map((b) => ({ role: b.role, text: b.text })), instruction: instruction.trim() || undefined, deck_title: title });
                      setImproved(blocks.map((b, i) => ({ id: b.el.id, before: b.text, after: r.blocks[i] ?? b.text })));
                    })
                  }
                >
                  <AiIcon size={16} /> {busy ? t("ai.improving") : t("ai.improve")}
                </button>
              </>
            )}
            {improved && (
              <>
                {improved.map((b) => (
                  <div key={b.id} className="sl-ai-diff">
                    <div className="before">{b.before}</div>
                    <div className="after">{b.after}</div>
                  </div>
                ))}
                <div className="sl-row wrap">
                  <button
                    type="button"
                    className="btn primary small"
                    onClick={() => {
                      store.transact(() => {
                        for (const b of improved) {
                          const el = slide.elements.find((e) => e.id === b.id) as (SlideElement & { text: import("../model/types").Delta }) | undefined;
                          if (el) store.setText(slide.id, b.id, el.placeholder === "body" || el.placeholder === "body2" ? (paragraphs(el.text).some((p) => p.attrs.list) ? bulletsToDelta(b.after.split("\n")) : replaceText(el.text, b.after)) : replaceText(el.text, b.after));
                        }
                      });
                      setImproved(null);
                    }}
                  >
                    {t("action.apply")}
                  </button>
                  <button type="button" className="btn text small" onClick={() => setImproved(null)}>
                    {t("ai.discard")}
                  </button>
                </div>
              </>
            )}
          </>
        )}
        {tab === "notes" && (
          <>
            <p className="sl-hint">{t("ai.notesHint")}</p>
            {notes === null ? (
              <button
                type="button"
                className="btn primary"
                disabled={busy || !blocks.length}
                onClick={() =>
                  run(async () => {
                    const i = deck.slides.findIndex((s) => s.id === slide.id);
                    const around = [deck.slides[i - 1], deck.slides[i + 1]].filter(Boolean).map((s) => textBlocks(s!).map((b) => b.text).join(" · ")).join("\n");
                    setNotes((await slidesApi.notes({ slide_text: blocks.map((b) => `${b.role}: ${b.text}`).join("\n"), deck_title: title, context: around || undefined })).notes);
                  })
                }
              >
                <AiIcon size={16} /> {busy ? t("ai.generating") : t("ai.generateNotes")}
              </button>
            ) : (
              <>
                <div className="sl-ai-notes">{notes}</div>
                <div className="sl-row wrap">
                  <button
                    type="button"
                    className="btn primary small"
                    onClick={() => {
                      store.setNotes(slide.id, notes);
                      setNotes(null);
                    }}
                  >
                    {t("ai.useNotes")}
                  </button>
                  {slide.notes.trim() && (
                    <button
                      type="button"
                      className="btn outline small"
                      onClick={() => {
                        store.setNotes(slide.id, `${slide.notes.trim()}\n\n${notes}`);
                        setNotes(null);
                      }}
                    >
                      {t("ai.addToNotes")}
                    </button>
                  )}
                  <button type="button" className="btn text small" onClick={() => setNotes(null)}>
                    {t("ai.discard")}
                  </button>
                </div>
              </>
            )}
          </>
        )}
      </div>
    </aside>
  );
}

export { plainToDelta };
