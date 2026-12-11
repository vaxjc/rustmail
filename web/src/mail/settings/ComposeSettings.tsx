// Compose settings: signatures (and which is the default), "Undo send" and templates.
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Code2, Pencil, Plus, Trash2, Type } from "lucide-react";
import { composeApi, type ComposePrefs, type Signature, type Template } from "../../api";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton, Spinner } from "../../lib/ui";
import { htmlToText, isBlankHtml } from "../compose/html";
import { RichEditor, type RichEditorHandle } from "../compose/RichEditor";
import { refreshComposeData } from "../compose/store";
import {
  externalImagesWarning,
  externalImageCount,
  imageFileProblem,
  initialSigState,
  pastedSignatureHtml,
  switchSigMode,
  type SigEditState,
} from "../compose/signatureHtml";
import { useT } from "./settings.i18n";


export default function ComposeSettings() {
  const toast = useToast();
  const t = useT();
  const [prefs, setPrefs] = useState<ComposePrefs | null>(null);
  const [signatures, setSignatures] = useState<Signature[]>([]);
  const [templates, setTemplates] = useState<Template[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [p, s, tp] = await Promise.all([composeApi.settings(), composeApi.signatures(), composeApi.templates()]);
      setPrefs(p);
      setSignatures(s.signatures);
      setTemplates(tp.templates);
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : t("error.loadSettings"));
    }
  }, [t]);

  useEffect(() => {
    void load();
  }, [load]);

  /** After any change: reloads here and in the open compose windows. */
  const changed = async (msg: string) => {
    await load();
    void refreshComposeData();
    toast(msg);
  };

  const savePrefs = async (patch: Partial<Omit<ComposePrefs, "undo_choices">>) => {
    try {
      setPrefs(await composeApi.updateSettings(patch));
      void refreshComposeData();
      toast(t("compose.saved"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("error.save"));
    }
  };

  if (error) return <p className="form-error">{error}</p>;
  if (!prefs)
    return (
      <div className="empty">
        <Spinner />
      </div>
    );

  return (
    <div className="cmp-set">
      <SignatureSection signatures={signatures} prefs={prefs} onPrefs={savePrefs} onChanged={changed} />
      <section className="cmp-set-section" aria-labelledby="cmp-set-undo">
        <h2 id="cmp-set-undo">{t("compose.undo")}</h2>
        <p className="muted">{t("compose.undoLead")}</p>
        <label className="cmp-set-field">
          <span>{t("compose.undoPeriod")}</span>
          <select value={prefs.undo_seconds} onChange={(e) => void savePrefs({ undo_seconds: Number(e.target.value) })}>
            {prefs.undo_choices.map((n) => (
              <option key={n} value={n}>
                {n === 0 ? t("compose.undoOff") : t("compose.undoSeconds", { count: n })}
              </option>
            ))}
          </select>
        </label>
      </section>
      <TemplateSection templates={templates} onChanged={changed} />
    </div>
  );
}

// ---------- Signatures ----------

function SignatureSection({
  signatures,
  prefs,
  onPrefs,
  onChanged,
}: {
  signatures: Signature[];
  prefs: ComposePrefs;
  onPrefs: (p: Partial<ComposePrefs>) => Promise<void>;
  onChanged: (msg: string) => Promise<void>;
}) {
  const toast = useToast();
  const t = useT();
  const [editing, setEditing] = useState<Signature | "new" | null>(null);
  const newId = useId();
  const replyId = useId();

  const remove = async (s: Signature) => {
    if (!confirm(t("sig.deleteConfirm", { name: s.name }))) return;
    try {
      await composeApi.deleteSignature(s.id);
      await onChanged(t("sig.deleted"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("error.delete"));
    }
  };

  return (
    <section className="cmp-set-section" aria-labelledby="cmp-set-sig">
      <h2 id="cmp-set-sig">{t("sig.title")}</h2>
      <p className="muted">{t("sig.lead")}</p>
      {signatures.length > 0 && (
        <ul className="cmp-set-list">
          {signatures.map((s) =>
            editing !== "new" && editing?.id === s.id ? (
              <li key={s.id} className="cmp-set-item editing">
                <SnippetEditor
                  kind="signature"
                  initial={s}
                  onCancel={() => setEditing(null)}
                  onSaved={async () => {
                    setEditing(null);
                    await onChanged(t("sig.saved"));
                  }}
                />
              </li>
            ) : (
              <li key={s.id} className="cmp-set-item">
                <div className="cmp-set-item-head">
                  <strong className="cmp-ellipsis">{s.name}</strong>
                  <span className="grow" />
                  <IconButton label={t("sig.editAria", { name: s.name })} onClick={() => setEditing(s)}>
                    <Pencil size={16} />
                  </IconButton>
                  <IconButton label={t("sig.deleteAria", { name: s.name })} onClick={() => void remove(s)}>
                    <Trash2 size={16} />
                  </IconButton>
                </div>
                {/* HTML sanitized by the server; `contain` keeps a style from leaking out of the card. */}
                <div className="cmp-set-preview" dangerouslySetInnerHTML={{ __html: s.html }} />
              </li>
            ),
          )}
        </ul>
      )}
      {editing === "new" ? (
        <div className="cmp-set-item editing">
          <SnippetEditor
            kind="signature"
            onCancel={() => setEditing(null)}
            onSaved={async () => {
              setEditing(null);
              await onChanged(t("sig.created"));
            }}
          />
        </div>
      ) : (
        <button type="button" className="btn outline" onClick={() => setEditing("new")}>
          <Plus size={16} /> {t("sig.create")}
        </button>
      )}
      {signatures.length > 0 && (
        <div className="cmp-set-defaults">
          <h3>{t("sig.default")}</h3>
          <label className="cmp-set-field" htmlFor={newId}>
            <span>{t("sig.forNew")}</span>
            <select id={newId} value={prefs.default_signature_new ?? ""} onChange={(e) => void onPrefs({ default_signature_new: e.target.value || null })}>
              <option value="">{t("sig.none")}</option>
              {signatures.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </label>
          <label className="cmp-set-field" htmlFor={replyId}>
            <span>{t("sig.forReplies")}</span>
            <select id={replyId} value={prefs.default_signature_reply ?? ""} onChange={(e) => void onPrefs({ default_signature_reply: e.target.value || null })}>
              <option value="">{t("sig.none")}</option>
              {signatures.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </label>
        </div>
      )}
    </section>
  );
}

// ---------- Templates ----------

function TemplateSection({ templates, onChanged }: { templates: Template[]; onChanged: (msg: string) => Promise<void> }) {
  const toast = useToast();
  const t = useT();
  const [editing, setEditing] = useState<Template | "new" | null>(null);
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);

  const rename = async () => {
    if (!renaming) return;
    const name = renaming.name.trim();
    if (!name) return;
    try {
      await composeApi.updateTemplate(renaming.id, { name });
      setRenaming(null);
      await onChanged(t("tpl.renamed"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("tpl.renameFailed"));
    }
  };

  const remove = async (tpl: Template) => {
    if (!confirm(t("tpl.deleteConfirm", { name: tpl.name }))) return;
    try {
      await composeApi.deleteTemplate(tpl.id);
      await onChanged(t("tpl.deleted"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("error.delete"));
    }
  };

  return (
    <section className="cmp-set-section" aria-labelledby="cmp-set-tpl">
      <h2 id="cmp-set-tpl">{t("tpl.title")}</h2>
      <p className="muted">{t("tpl.lead")}</p>
      {templates.length === 0 && editing !== "new" && <p className="muted small">{t("tpl.empty")}</p>}
      {templates.length > 0 && (
        <ul className="cmp-set-list">
          {templates.map((tpl) =>
            editing !== "new" && editing?.id === tpl.id ? (
              <li key={tpl.id} className="cmp-set-item editing">
                <SnippetEditor
                  kind="template"
                  initial={tpl}
                  onCancel={() => setEditing(null)}
                  onSaved={async () => {
                    setEditing(null);
                    await onChanged(t("tpl.saved"));
                  }}
                />
              </li>
            ) : (
              <li key={tpl.id} className="cmp-set-item">
                <div className="cmp-set-item-head">
                  {renaming?.id === tpl.id ? (
                    <form
                      className="cmp-set-rename"
                      onSubmit={(e) => {
                        e.preventDefault();
                        void rename();
                      }}
                    >
                      <input
                        aria-label={t("tpl.newName")}
                        value={renaming.name}
                        maxLength={80}
                        autoFocus
                        onChange={(e) => setRenaming({ id: tpl.id, name: e.target.value })}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") {
                            e.stopPropagation();
                            setRenaming(null);
                          }
                        }}
                      />
                      <button type="submit" className="btn primary small" disabled={!renaming.name.trim()}>
                        {t("action.save")}
                      </button>
                      <button type="button" className="btn text small" onClick={() => setRenaming(null)}>
                        {t("action.cancel")}
                      </button>
                    </form>
                  ) : (
                    <>
                      <span className="cmp-set-tpl-name">
                        <strong className="cmp-ellipsis">{tpl.name}</strong>
                        {tpl.subject && <span className="muted small cmp-ellipsis">{t("tpl.subject", { subject: tpl.subject })}</span>}
                      </span>
                      <span className="grow" />
                      <button type="button" className="btn text small" onClick={() => setRenaming({ id: tpl.id, name: tpl.name })}>
                        {t("tpl.rename")}
                      </button>
                      <IconButton label={t("tpl.editAria", { name: tpl.name })} onClick={() => setEditing(tpl)}>
                        <Pencil size={16} />
                      </IconButton>
                      <IconButton label={t("tpl.deleteAria", { name: tpl.name })} onClick={() => void remove(tpl)}>
                        <Trash2 size={16} />
                      </IconButton>
                    </>
                  )}
                </div>
                <p className="cmp-set-snippet muted small">{tpl.text}</p>
              </li>
            ),
          )}
        </ul>
      )}
      {editing === "new" ? (
        <div className="cmp-set-item editing">
          <SnippetEditor
            kind="template"
            onCancel={() => setEditing(null)}
            onSaved={async () => {
              setEditing(null);
              await onChanged(t("tpl.created"));
            }}
          />
        </div>
      ) : (
        <button type="button" className="btn outline" onClick={() => setEditing("new")}>
          <Plus size={16} /> {t("tpl.create")}
        </button>
      )}
    </section>
  );
}

// ---------- Signature or template editor ----------

function SnippetEditor({
  kind,
  initial,
  onCancel,
  onSaved,
}: {
  kind: "signature" | "template";
  initial?: { id: string; name: string; html: string; subject?: string };
  onCancel: () => void;
  onSaved: () => Promise<void>;
}) {
  const t = useT();
  const [name, setName] = useState(initial?.name ?? "");
  const [subject, setSubject] = useState(initial?.subject ?? "");
  const [html, setHtml] = useState(initial?.html ?? "");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const editor = useRef<RichEditorHandle>(null);
  const nameId = useId();
  const subjectId = useId();
  const codeId = useId();
  const isSig = kind === "signature";
  // Signatures: visual or HTML mode (code + preview). See compose/signatureHtml.ts.
  const [sig, setSig] = useState<SigEditState>(() => initialSigState(initial?.html ?? ""));
  // Changes when the visual editor is remounted (with the HTML edited in the other mode).
  const [editorKey, setEditorKey] = useState(0);
  const [importing, setImporting] = useState(false);
  const htmlMode = isSig && sig.mode === "html";
  const current = () => (htmlMode ? sig.html : (editor.current?.getHtml() ?? html));

  const switchMode = (to: "visual" | "html") => {
    const next = switchSigMode(sig, to, current());
    setSig(next);
    setHtml(next.html);
    if (next.mode === "visual" && sig.mode === "html") setEditorKey((k) => k + 1);
  };

  const uploadImage = async (file: File) => {
    const problem = imageFileProblem(file);
    if (problem) {
      setErr(problem);
      return null;
    }
    try {
      const r = await composeApi.uploadSignatureImage(file);
      setErr(null);
      return { url: r.image.url, width: r.image.width };
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("snippet.uploadFailed"));
      return null;
    }
  };

  const save = async () => {
    const body = current();
    if (!name.trim()) return setErr(t(isSig ? "snippet.sigNameRequired" : "snippet.tplNameRequired"));
    if (isBlankHtml(body) && !(kind === "template" && subject.trim())) return setErr(t(isSig ? "snippet.sigEmpty" : "snippet.tplEmpty"));
    setBusy(true);
    try {
      const payload = { name: name.trim(), html: body, text: htmlToText(body) };
      if (kind === "signature") {
        if (initial) await composeApi.updateSignature(initial.id, payload);
        else await composeApi.createSignature(payload);
      } else if (initial) await composeApi.updateTemplate(initial.id, { ...payload, subject });
      else await composeApi.createTemplate({ ...payload, subject });
      await onSaved();
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("error.save"));
      setBusy(false);
    }
  };

  return (
    <div
      className="cmp-snippet"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.defaultPrevented) {
          e.stopPropagation();
          onCancel();
        }
        if ((e.metaKey || e.ctrlKey) && e.key === "Enter") void save();
      }}
    >
      <label className="cmp-set-field" htmlFor={nameId}>
        <span>{t("snippet.name")}</span>
        <input id={nameId} value={name} maxLength={80} autoFocus placeholder={kind === "signature" ? t("snippet.sigNamePlaceholder") : t("snippet.tplNamePlaceholder")} onChange={(e) => setName(e.target.value)} />
      </label>
      {kind === "template" && (
        <label className="cmp-set-field" htmlFor={subjectId}>
          <span>{t("snippet.subjectOptional")}</span>
          <input id={subjectId} value={subject} maxLength={998} onChange={(e) => setSubject(e.target.value)} />
        </label>
      )}
      {isSig && (
        <div className="cmp-sig-modes" role="group" aria-label={t("snippet.modeAria")}>
          <button type="button" className={`cmp-sig-mode${!htmlMode ? " on" : ""}`} aria-pressed={!htmlMode} onClick={() => switchMode("visual")}>
            <Type size={15} /> {t("snippet.visual")}
          </button>
          <button type="button" className={`cmp-sig-mode${htmlMode ? " on" : ""}`} aria-pressed={htmlMode} onClick={() => switchMode("html")}>
            <Code2 size={15} /> HTML
          </button>
          <span className="grow" />
          <button type="button" className="btn text small" onClick={() => setImporting(true)}>
            {t("snippet.importHtml")}
          </button>
        </div>
      )}
      {htmlMode ? (
        <div className="cmp-snippet-editor cmp-sig-html">
          <label className="sr-only" htmlFor={codeId}>
            {t("snippet.codeLabel")}
          </label>
          <textarea
            id={codeId}
            className="cmp-html-src"
            spellCheck={false}
            value={sig.html}
            onChange={(e) => {
              const v = e.target.value;
              setSig((st) => ({ ...st, html: v }));
              setHtml(v);
            }}
          />
          {sig.blocked.length > 0 && (
            <p className="cmp-sig-note" role="status">
              {t("snippet.blocked", { features: sig.blocked.join(", ") })}
            </p>
          )}
          <SignaturePreview html={sig.html} />
        </div>
      ) : (
        <div className="cmp-snippet-editor">
          <RichEditor
            key={editorKey}
            ref={editor}
            initialHtml={html}
            onChange={setHtml}
            showToolbar
            label={isSig ? t("snippet.sigText") : t("snippet.tplText")}
            onImageUpload={isSig ? uploadImage : undefined}
          />
        </div>
      )}
      {isSig && externalImageCount(htmlMode ? sig.html : html) > 0 && <p className="mset-note warn">{externalImagesWarning()}.</p>}
      {err && <p className="form-error">{err}</p>}
      {importing && (
        <ImportHtmlDialog
          onClose={() => setImporting(false)}
          onImport={(code) => {
            setImporting(false);
            setSig(switchSigMode(sig, "html", code));
            setHtml(code);
          }}
        />
      )}
      <div className="cmp-snippet-foot">
        <button type="button" className="btn text" onClick={onCancel}>
          {t("action.cancel")}
        </button>
        <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>
          {busy ? t("action.saving") : t("action.save")}
        </button>
      </div>
    </div>
  );
}

/** Preview of the signature HTML: isolated in an iframe without scripts (like messages). */
function SignaturePreview({ html }: { html: string }) {
  const t = useT();
  const srcDoc = `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'"><style>body{margin:8px;font:14px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:#1f2937}img{max-width:100%}</style></head><body>${html}</body></html>`;
  return (
    <div className="cmp-sig-preview">
      <div className="cmp-sig-preview-title">{t("preview.title")}</div>
      {/* No allow-scripts: nothing in the HTML runs. allow-same-origin: signature images need the session. */}
      <iframe title={t("preview.iframe")} sandbox="allow-same-origin" srcDoc={srcDoc} />
    </div>
  );
}

/** "Import HTML": paste the code (or the already formatted signature) from a signature generator. */
function ImportHtmlDialog({ onClose, onImport }: { onClose: () => void; onImport: (html: string) => void }) {
  const t = useT();
  const [code, setCode] = useState("");
  const id = useId();
  return (
    <Dialog
      title={t("import.title")}
      onClose={onClose}
      width={620}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={!code.trim()} onClick={() => onImport(code.trim())}>
            {t("import.import")}
          </button>
        </>
      }
    >
      <label className="field" htmlFor={id}>
        <span>{t("import.label")}</span>
      </label>
      <textarea
        id={id}
        className="cmp-html-src"
        rows={12}
        autoFocus
        spellCheck={false}
        value={code}
        placeholder="<table>…</table>"
        onChange={(e) => setCode(e.target.value)}
        onPaste={(e) => {
          const plain = e.clipboardData.getData("text/plain");
          const rich = e.clipboardData.getData("text/html");
          // Already formatted signature (not its code): the clipboard HTML is taken.
          if (rich && !plain.trim().startsWith("<")) {
            e.preventDefault();
            setCode(pastedSignatureHtml(plain, rich));
          }
        }}
      />
      <p className="muted small">{t("import.hint")}</p>
    </Dialog>
  );
}
