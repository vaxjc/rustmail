import { AiIcon } from "../../../lib/AiIcon";
// "Help me write" and "Rewrite" inside Compose. The generated text is shown as it
// arrives and the user decides: Insert, Replace, Try again or Discard. Nothing is sent on its own.

import { useCallback, useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { X } from "lucide-react";
import { useToast } from "../../../lib/toast";
import type { RichEditorHandle } from "../../compose/RichEditor";
import type { Draft } from "../../compose/useDraftSync";
import { aiWrite, useWritingAi, type RewriteMode } from "./aiWriteApi";
import { LANGUAGES, userLanguage } from "./languages";
import { editableText, plainToHtml, rangeTouchesProtected, replaceEditable } from "./text";
import { inlineLanguage, languageLabel, useT } from "../ai.i18n";
import "./aiWrite.css";

const REWRITES = [
  { mode: "formal", labelKey: "compose.formal" },
  { mode: "friendly", labelKey: "compose.friendly" },
  { mode: "shorter", labelKey: "compose.shorter" },
  { mode: "longer", labelKey: "compose.longer" },
  { mode: "proofread", labelKey: "compose.proofread" },
  { mode: "bullets", labelKey: "compose.bullets" },
] as const satisfies readonly { mode: RewriteMode; labelKey: string }[];

type Job =
  | { kind: "compose"; instruction: string }
  | { kind: "rewrite"; mode: RewriteMode; language?: string; instruction?: string; label: string };

type Stage =
  | { step: "ask"; what: "compose" | "translate" | "custom" }
  | { step: "run"; job: Job; status: "streaming" | "done" | "error"; text: string; subject: string | null };

type Props = {
  editor: RefObject<RichEditorHandle | null>;
  /** Current draft (always the latest). */
  getDraft: () => Draft;
  set: (patch: Partial<Draft>) => void;
  showSubject: boolean;
};

/** AI button (for the footer) and panel (under the body) in Compose. */
export function useComposeAi({ editor, getDraft, set, showSubject }: Props): { button: ReactNode; panel: ReactNode } {
  const on = useWritingAi();
  const toast = useToast();
  const t = useT();
  const [menu, setMenu] = useState(false);
  const [stage, setStage] = useState<Stage | null>(null);
  /** Selection (or cursor) in the editor when the menu was opened. */
  const range = useRef<Range | null>(null);
  const [hasSelection, setHasSelection] = useState(false);
  const abort = useRef<AbortController | null>(null);
  const popRef = useRef<HTMLDivElement>(null);

  useEffect(() => () => abort.current?.abort(), []);
  useEffect(() => {
    if (!menu) return;
    const onDown = (e: MouseEvent) => {
      if (!popRef.current?.contains(e.target as Node)) setMenu(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setMenu(false);
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [menu]);

  const captureSelection = () => {
    const root = editor.current?.element();
    const sel = window.getSelection();
    range.current = null;
    if (root && sel && sel.rangeCount > 0) {
      const r = sel.getRangeAt(0);
      if (root.contains(r.commonAncestorContainer) && !rangeTouchesProtected(r, root)) range.current = r.cloneRange();
    }
    setHasSelection(!!range.current && !range.current.collapsed && !!range.current.toString().trim());
  };

  /** The text being worked on: the selection or the draft without signature or quote. */
  const sourceText = () => {
    if (range.current && !range.current.collapsed && range.current.toString().trim()) return range.current.toString();
    return editableText(editor.current?.getHtml() ?? getDraft().html);
  };

  const run = useCallback(
    async (job: Job) => {
      abort.current?.abort();
      const ac = new AbortController();
      abort.current = ac;
      setMenu(false);
      setStage({ step: "run", job, status: "streaming", text: "", subject: null });
      const on = {
        delta: (chunk: string) => setStage((s) => (s?.step === "run" ? { ...s, text: s.text + chunk } : s)),
        subject: (subject: string) => setStage((s) => (s?.step === "run" ? { ...s, subject } : s)),
      };
      try {
        const d = getDraft();
        const r =
          job.kind === "compose"
            ? await aiWrite.compose(
                {
                  instruction: job.instruction,
                  draft: editableText(editor.current?.getHtml() ?? d.html),
                  to: d.to,
                  cc: d.cc,
                  subject: showSubject ? d.subject : "",
                  reply_to_message_id: d.replyToMessageId,
                },
                on,
                ac.signal,
              )
            : await aiWrite.rewrite({ text: sourceText(), mode: job.mode, language: job.language, instruction: job.instruction }, on, ac.signal);
        if (ac.signal.aborted) return;
        setStage({ step: "run", job, status: "done", text: r.text, subject: r.subject });
      } catch (e) {
        if (ac.signal.aborted) return;
        toast(e instanceof Error ? e.message : t("compose.generateFailed"));
        setStage((s) => (s?.step === "run" && s.text ? { ...s, status: "error" } : null));
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [getDraft, showSubject, toast, t],
  );

  const close = () => {
    abort.current?.abort();
    setStage(null);
  };

  const restoreRange = (collapseToEnd: boolean) => {
    const root = editor.current?.element();
    const r = range.current;
    if (!root || !r || !root.contains(r.commonAncestorContainer)) return false;
    root.focus({ preventScroll: true });
    const sel = window.getSelection();
    if (!sel) return false;
    const c = r.cloneRange();
    if (collapseToEnd) c.collapse(false);
    sel.removeAllRanges();
    sel.addRange(c);
    return true;
  };

  const apply = (how: "insert" | "replace") => {
    if (stage?.step !== "run") return;
    const ed = editor.current;
    if (!ed) return;
    const html = plainToHtml(stage.text);
    const selected = !!range.current && !range.current.collapsed && stage.job.kind === "rewrite";
    if (how === "replace" && selected && restoreRange(false)) {
      ed.insertHtml(html);
    } else if (how === "replace") {
      const next = replaceEditable(ed.getHtml(), html);
      ed.setHtml(next);
      set({ html: next });
    } else {
      // Insert: at the cursor (or after the selection); if there was none, at the beginning.
      if (!restoreRange(true)) ed.focus(true);
      ed.insertHtml(html);
    }
    const patch: Partial<Draft> = { html: ed.getHtml() };
    if (stage.subject && showSubject && !getDraft().subject.trim()) patch.subject = stage.subject;
    set(patch);
    range.current = null;
    setStage(null);
  };

  if (!on) return { button: null, panel: null };

  const button = (
    <div className="cmp-pop" ref={popRef}>
      <button
        type="button"
        className={`icon-btn aiw-btn${menu || stage ? " active" : ""}`}
        aria-label={t("compose.button")}
        title={t("compose.button")}
        aria-haspopup="menu"
        aria-expanded={menu}
        onMouseDown={(e) => {
          e.preventDefault();
          captureSelection();
        }}
        onClick={() => setMenu((v) => !v)}
      >
        <AiIcon size={18} />
      </button>
      {menu && (
        <div className="cmp-menu aiw-menu" role="menu" aria-label={t("compose.button")}>
          <button type="button" role="menuitem" className="menu-item" onMouseDown={(e) => e.preventDefault()} onClick={() => (setMenu(false), setStage({ step: "ask", what: "compose" }))}>
            <AiIcon size={16} /> {t("compose.helpMeWrite")}
          </button>
          <div className="cmp-menu-sep" />
          <div className="menu-title">{hasSelection ? t("compose.rewriteSelection") : t("compose.rewriteDraft")}</div>
          {REWRITES.map((r) => (
            <button key={r.mode} type="button" role="menuitem" className="menu-item" onMouseDown={(e) => e.preventDefault()} onClick={() => void startRewrite({ kind: "rewrite", mode: r.mode, label: t(r.labelKey) })}>
              {t(r.labelKey)}
            </button>
          ))}
          <button type="button" role="menuitem" className="menu-item" onMouseDown={(e) => e.preventDefault()} onClick={() => askOrEmpty("translate")}>
            {t("compose.translateTo")}
          </button>
          <button type="button" role="menuitem" className="menu-item" onMouseDown={(e) => e.preventDefault()} onClick={() => askOrEmpty("custom")}>
            {t("compose.askChange")}
          </button>
        </div>
      )}
    </div>
  );

  function startRewrite(job: Job) {
    if (!sourceText().trim()) {
      setMenu(false);
      toast(t("compose.writeFirst"));
      return;
    }
    return run(job);
  }
  function askOrEmpty(what: "translate" | "custom") {
    setMenu(false);
    if (!sourceText().trim()) {
      toast(t("compose.writeFirst"));
      return;
    }
    setStage({ step: "ask", what });
  }

  const panel = stage ? (
    <AiPanel
      stage={stage}
      selection={hasSelection}
      showSubject={showSubject}
      onClose={close}
      onRun={(job) => void run(job)}
      onApply={apply}
    />
  ) : null;

  return { button, panel };
}

function AiPanel({
  stage,
  selection,
  showSubject,
  onClose,
  onRun,
  onApply,
}: {
  stage: Stage;
  selection: boolean;
  showSubject: boolean;
  onClose: () => void;
  onRun: (job: Job) => void;
  onApply: (how: "insert" | "replace") => void;
}) {
  const t = useT();
  const [instruction, setInstruction] = useState("");
  const [language, setLanguage] = useState(() => (userLanguage() === "español" ? "inglés" : "español"));
  const title =
    stage.step === "ask"
      ? stage.what === "compose"
        ? t("compose.helpMeWrite")
        : stage.what === "translate"
          ? t(selection ? "compose.translateSelection" : "compose.translateDraft")
          : t(selection ? "compose.changeSelection" : "compose.changeDraft")
      : stage.job.kind === "compose"
        ? t("compose.helpMeWrite")
        : t(selection ? "compose.jobSelection" : "compose.jobDraft", { job: stage.job.label });

  const submit = () => {
    if (stage.step !== "ask") return;
    if (stage.what === "compose") instruction.trim() && onRun({ kind: "compose", instruction: instruction.trim() });
    else if (stage.what === "translate") onRun({ kind: "rewrite", mode: "translate", language, label: t("compose.translateJob", { language: inlineLanguage(language, t) }) });
    else instruction.trim() && onRun({ kind: "rewrite", mode: "custom", instruction: instruction.trim(), label: t("compose.customJob") });
  };

  return (
    <section className="aiw-panel" aria-label={title} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), e.preventDefault(), onClose())}>
      <div className="aiw-panel-head">
        <AiIcon size={16} className="aiw-accent" />
        <span className="aiw-panel-title">{title}</span>
        <button type="button" className="icon-btn aiw-x" aria-label={t("action.close")} title={t("action.close")} onClick={onClose}>
          <X size={16} />
        </button>
      </div>
      {stage.step === "ask" && (
        <form
          className="aiw-ask"
          onSubmit={(e) => {
            e.preventDefault();
            submit();
          }}
        >
          {stage.what === "translate" ? (
            <label className="aiw-lang">
              <span>{t("compose.language")}</span>
              <select value={language} onChange={(e) => setLanguage(e.target.value)} autoFocus>
                {LANGUAGES.map((l) => (
                  <option key={l} value={l}>
                    {languageLabel(l, t)}
                  </option>
                ))}
              </select>
            </label>
          ) : (
            <textarea
              className="aiw-input"
              rows={2}
              autoFocus
              maxLength={2000}
              value={instruction}
              aria-label={stage.what === "compose" ? t("compose.whatToWrite") : t("compose.whatChange")}
              placeholder={stage.what === "compose" ? t("compose.writePlaceholder") : t("compose.changePlaceholder")}
              onChange={(e) => setInstruction(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  e.stopPropagation();
                  submit();
                }
              }}
            />
          )}
          <div className="aiw-actions">
            <button type="button" className="btn text" onClick={onClose}>
              {t("action.cancel")}
            </button>
            <button type="submit" className="btn primary" disabled={stage.what !== "translate" && !instruction.trim()}>
              {stage.what === "compose" ? t("action.create") : stage.what === "translate" ? t("compose.translate") : t("action.apply")}
            </button>
          </div>
        </form>
      )}
      {stage.step === "run" && (
        <>
          {stage.subject && showSubject && (
            <div className="aiw-subject">
              <span className="muted small">{t("compose.suggestedSubject")}</span> <strong>{stage.subject}</strong>
            </div>
          )}
          <div className="aiw-output" aria-live="polite" aria-busy={stage.status === "streaming"}>
            {stage.text}
            {stage.status === "streaming" && <span className="aiw-caret" aria-hidden="true" />}
            {stage.status === "streaming" && !stage.text && <span className="muted"> {t("writing")}</span>}
          </div>
          <div className="aiw-actions">
            {stage.status === "streaming" ? (
              <button type="button" className="btn text" onClick={onClose}>
                {t("stop")}
              </button>
            ) : (
              <>
                <button type="button" className="btn text" onClick={onClose}>
                  {t("discard")}
                </button>
                <button type="button" className="btn text" onClick={() => onRun(stage.job)}>
                  {t("tryAgain")}
                </button>
                <span className="grow" />
                <button type="button" className="btn outline" disabled={!stage.text.trim()} onMouseDown={(e) => e.preventDefault()} onClick={() => onApply("insert")}>
                  {t("compose.insert")}
                </button>
                <button type="button" className="btn primary" disabled={!stage.text.trim()} onMouseDown={(e) => e.preventDefault()} onClick={() => onApply("replace")}>
                  {t("compose.replace")}
                </button>
              </>
            )}
          </div>
          <p className="aiw-note">{t("compose.review")}</p>
        </>
      )}
    </section>
  );
}
