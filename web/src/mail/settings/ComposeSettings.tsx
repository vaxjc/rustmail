// Configuración de Redactar: firmas (y cuál se usa por defecto), «Deshacer envío» y plantillas.
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Code2, Pencil, Plus, Trash2, Type } from "lucide-react";
import { composeApi, type ComposePrefs, type Signature, type Template } from "../../api";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton, Spinner } from "../../lib/ui";
import { htmlToText, isBlankHtml } from "../compose/html";
import { RichEditor, type RichEditorHandle } from "../compose/RichEditor";
import { refreshComposeData } from "../compose/store";
import {
  EXTERNAL_IMAGES_WARNING,
  externalImageCount,
  imageFileProblem,
  initialSigState,
  pastedSignatureHtml,
  switchSigMode,
  type SigEditState,
} from "../compose/signatureHtml";

const UNDO_LABELS: Record<number, string> = { 0: "Desactivado", 5: "5 segundos", 10: "10 segundos", 20: "20 segundos", 30: "30 segundos" };

export default function ComposeSettings() {
  const toast = useToast();
  const [prefs, setPrefs] = useState<ComposePrefs | null>(null);
  const [signatures, setSignatures] = useState<Signature[]>([]);
  const [templates, setTemplates] = useState<Template[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [p, s, t] = await Promise.all([composeApi.settings(), composeApi.signatures(), composeApi.templates()]);
      setPrefs(p);
      setSignatures(s.signatures);
      setTemplates(t.templates);
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : "No se pudo cargar la configuración");
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  /** Tras cualquier cambio: recarga aquí y en las ventanas de redacción abiertas. */
  const changed = async (msg: string) => {
    await load();
    void refreshComposeData();
    toast(msg);
  };

  const savePrefs = async (patch: Partial<Omit<ComposePrefs, "undo_choices">>) => {
    try {
      setPrefs(await composeApi.updateSettings(patch));
      void refreshComposeData();
      toast("Configuración guardada.");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo guardar");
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
        <h2 id="cmp-set-undo">Deshacer envío</h2>
        <p className="muted">Tras pulsar Enviar, tienes este margen para cancelar el envío con «Deshacer».</p>
        <label className="cmp-set-field">
          <span>Periodo de cancelación</span>
          <select value={prefs.undo_seconds} onChange={(e) => void savePrefs({ undo_seconds: Number(e.target.value) })}>
            {prefs.undo_choices.map((n) => (
              <option key={n} value={n}>
                {UNDO_LABELS[n] ?? `${n} segundos`}
              </option>
            ))}
          </select>
        </label>
      </section>
      <TemplateSection templates={templates} onChanged={changed} />
    </div>
  );
}

// ---------- Firmas ----------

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
  const [editing, setEditing] = useState<Signature | "new" | null>(null);
  const newId = useId();
  const replyId = useId();

  const remove = async (s: Signature) => {
    if (!confirm(`¿Eliminar la firma «${s.name}»?`)) return;
    try {
      await composeApi.deleteSignature(s.id);
      await onChanged("Firma eliminada.");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo eliminar");
    }
  };

  return (
    <section className="cmp-set-section" aria-labelledby="cmp-set-sig">
      <h2 id="cmp-set-sig">Firma</h2>
      <p className="muted">Se añade al final de tus mensajes. Puedes tener varias y cambiarla al redactar.</p>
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
                    await onChanged("Firma guardada.");
                  }}
                />
              </li>
            ) : (
              <li key={s.id} className="cmp-set-item">
                <div className="cmp-set-item-head">
                  <strong className="cmp-ellipsis">{s.name}</strong>
                  <span className="grow" />
                  <IconButton label={`Editar la firma ${s.name}`} onClick={() => setEditing(s)}>
                    <Pencil size={16} />
                  </IconButton>
                  <IconButton label={`Eliminar la firma ${s.name}`} onClick={() => void remove(s)}>
                    <Trash2 size={16} />
                  </IconButton>
                </div>
                {/* HTML saneado por el servidor; `contain` evita que un estilo se salga de la tarjeta. */}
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
              await onChanged("Firma creada.");
            }}
          />
        </div>
      ) : (
        <button type="button" className="btn outline" onClick={() => setEditing("new")}>
          <Plus size={16} /> Crear firma
        </button>
      )}
      {signatures.length > 0 && (
        <div className="cmp-set-defaults">
          <h3>Firma predeterminada</h3>
          <label className="cmp-set-field" htmlFor={newId}>
            <span>Para mensajes nuevos</span>
            <select id={newId} value={prefs.default_signature_new ?? ""} onChange={(e) => void onPrefs({ default_signature_new: e.target.value || null })}>
              <option value="">Sin firma</option>
              {signatures.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </label>
          <label className="cmp-set-field" htmlFor={replyId}>
            <span>Para respuestas y reenvíos</span>
            <select id={replyId} value={prefs.default_signature_reply ?? ""} onChange={(e) => void onPrefs({ default_signature_reply: e.target.value || null })}>
              <option value="">Sin firma</option>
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

// ---------- Plantillas ----------

function TemplateSection({ templates, onChanged }: { templates: Template[]; onChanged: (msg: string) => Promise<void> }) {
  const toast = useToast();
  const [editing, setEditing] = useState<Template | "new" | null>(null);
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);

  const rename = async () => {
    if (!renaming) return;
    const name = renaming.name.trim();
    if (!name) return;
    try {
      await composeApi.updateTemplate(renaming.id, { name });
      setRenaming(null);
      await onChanged("Plantilla renombrada.");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo renombrar");
    }
  };

  const remove = async (t: Template) => {
    if (!confirm(`¿Eliminar la plantilla «${t.name}»?`)) return;
    try {
      await composeApi.deleteTemplate(t.id);
      await onChanged("Plantilla eliminada.");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo eliminar");
    }
  };

  return (
    <section className="cmp-set-section" aria-labelledby="cmp-set-tpl">
      <h2 id="cmp-set-tpl">Plantillas</h2>
      <p className="muted">
        Respuestas prediseñadas para lo que escribes a menudo. Al redactar, insértalas desde el botón de plantillas; también puedes guardar ahí el mensaje
        que estás escribiendo.
      </p>
      {templates.length === 0 && editing !== "new" && <p className="muted small">Aún no tienes plantillas.</p>}
      {templates.length > 0 && (
        <ul className="cmp-set-list">
          {templates.map((t) =>
            editing !== "new" && editing?.id === t.id ? (
              <li key={t.id} className="cmp-set-item editing">
                <SnippetEditor
                  kind="template"
                  initial={t}
                  onCancel={() => setEditing(null)}
                  onSaved={async () => {
                    setEditing(null);
                    await onChanged("Plantilla guardada.");
                  }}
                />
              </li>
            ) : (
              <li key={t.id} className="cmp-set-item">
                <div className="cmp-set-item-head">
                  {renaming?.id === t.id ? (
                    <form
                      className="cmp-set-rename"
                      onSubmit={(e) => {
                        e.preventDefault();
                        void rename();
                      }}
                    >
                      <input
                        aria-label="Nuevo nombre"
                        value={renaming.name}
                        maxLength={80}
                        autoFocus
                        onChange={(e) => setRenaming({ id: t.id, name: e.target.value })}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") {
                            e.stopPropagation();
                            setRenaming(null);
                          }
                        }}
                      />
                      <button type="submit" className="btn primary small" disabled={!renaming.name.trim()}>
                        Guardar
                      </button>
                      <button type="button" className="btn text small" onClick={() => setRenaming(null)}>
                        Cancelar
                      </button>
                    </form>
                  ) : (
                    <>
                      <span className="cmp-set-tpl-name">
                        <strong className="cmp-ellipsis">{t.name}</strong>
                        {t.subject && <span className="muted small cmp-ellipsis">Asunto: {t.subject}</span>}
                      </span>
                      <span className="grow" />
                      <button type="button" className="btn text small" onClick={() => setRenaming({ id: t.id, name: t.name })}>
                        Renombrar
                      </button>
                      <IconButton label={`Editar la plantilla ${t.name}`} onClick={() => setEditing(t)}>
                        <Pencil size={16} />
                      </IconButton>
                      <IconButton label={`Eliminar la plantilla ${t.name}`} onClick={() => void remove(t)}>
                        <Trash2 size={16} />
                      </IconButton>
                    </>
                  )}
                </div>
                <p className="cmp-set-snippet muted small">{t.text}</p>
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
              await onChanged("Plantilla creada.");
            }}
          />
        </div>
      ) : (
        <button type="button" className="btn outline" onClick={() => setEditing("new")}>
          <Plus size={16} /> Crear plantilla
        </button>
      )}
    </section>
  );
}

// ---------- Editor de firma o plantilla ----------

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
  const [name, setName] = useState(initial?.name ?? "");
  const [subject, setSubject] = useState(initial?.subject ?? "");
  const [html, setHtml] = useState(initial?.html ?? "");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const editor = useRef<RichEditorHandle>(null);
  const nameId = useId();
  const subjectId = useId();
  const codeId = useId();
  const what = kind === "signature" ? "firma" : "plantilla";
  const isSig = kind === "signature";
  // Firmas: modo visual o HTML (código + vista previa). Ver compose/signatureHtml.ts.
  const [sig, setSig] = useState<SigEditState>(() => initialSigState(initial?.html ?? ""));
  // Cambia al volver a montar el editor visual (con el HTML editado en el otro modo).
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
      setErr(e instanceof Error ? e.message : "No se pudo subir la imagen");
      return null;
    }
  };

  const save = async () => {
    const body = current();
    if (!name.trim()) return setErr(`Ponle un nombre a la ${what}.`);
    if (isBlankHtml(body) && !(kind === "template" && subject.trim())) return setErr(`La ${what} está vacía.`);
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
      setErr(e instanceof Error ? e.message : "No se pudo guardar");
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
        <span>Nombre</span>
        <input id={nameId} value={name} maxLength={80} autoFocus placeholder={kind === "signature" ? "Trabajo, Personal…" : "Gracias por tu interés…"} onChange={(e) => setName(e.target.value)} />
      </label>
      {kind === "template" && (
        <label className="cmp-set-field" htmlFor={subjectId}>
          <span>Asunto (opcional)</span>
          <input id={subjectId} value={subject} maxLength={998} onChange={(e) => setSubject(e.target.value)} />
        </label>
      )}
      {isSig && (
        <div className="cmp-sig-modes" role="group" aria-label="Modo de edición">
          <button type="button" className={`cmp-sig-mode${!htmlMode ? " on" : ""}`} aria-pressed={!htmlMode} onClick={() => switchMode("visual")}>
            <Type size={15} /> Visual
          </button>
          <button type="button" className={`cmp-sig-mode${htmlMode ? " on" : ""}`} aria-pressed={htmlMode} onClick={() => switchMode("html")}>
            <Code2 size={15} /> HTML
          </button>
          <span className="grow" />
          <button type="button" className="btn text small" onClick={() => setImporting(true)}>
            Importar HTML
          </button>
        </div>
      )}
      {htmlMode ? (
        <div className="cmp-snippet-editor cmp-sig-html">
          <label className="sr-only" htmlFor={codeId}>
            Código HTML de la firma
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
              Esta firma usa {sig.blocked.join(", ")}: el editor visual no puede editarlo sin perder el formato. Edita el código; abajo ves cómo
              queda.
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
            label={isSig ? "Texto de la firma" : "Texto de la plantilla"}
            onImageUpload={isSig ? uploadImage : undefined}
          />
        </div>
      )}
      {isSig && externalImageCount(htmlMode ? sig.html : html) > 0 && <p className="mset-note warn">{EXTERNAL_IMAGES_WARNING}.</p>}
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
          Cancelar
        </button>
        <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>
          {busy ? "Guardando…" : "Guardar"}
        </button>
      </div>
    </div>
  );
}

/** Vista previa del HTML de la firma: aislada en un iframe sin scripts (como los mensajes). */
function SignaturePreview({ html }: { html: string }) {
  const srcDoc = `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'"><style>body{margin:8px;font:14px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:#1f2937}img{max-width:100%}</style></head><body>${html}</body></html>`;
  return (
    <div className="cmp-sig-preview">
      <div className="cmp-sig-preview-title">Vista previa</div>
      {/* Sin allow-scripts: nada del HTML se ejecuta. allow-same-origin: las imágenes de firma necesitan la sesión. */}
      <iframe title="Vista previa de la firma" sandbox="allow-same-origin" srcDoc={srcDoc} />
    </div>
  );
}

/** «Importar HTML»: pegar el código (o la firma ya formateada) de un generador de firmas. */
function ImportHtmlDialog({ onClose, onImport }: { onClose: () => void; onImport: (html: string) => void }) {
  const [code, setCode] = useState("");
  const id = useId();
  return (
    <Dialog
      title="Importar HTML"
      onClose={onClose}
      width={620}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={!code.trim()} onClick={() => onImport(code.trim())}>
            Importar
          </button>
        </>
      }
    >
      <label className="field" htmlFor={id}>
        <span>Pega el código HTML de tu firma (por ejemplo, el de un generador de firmas) o la firma ya copiada. Sustituye la firma actual.</span>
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
          // Firma ya formateada (no su código): se toma el HTML del portapapeles.
          if (rich && !plain.trim().startsWith("<")) {
            e.preventDefault();
            setCode(pastedSignatureHtml(plain, rich));
          }
        }}
      />
      <p className="muted small">Al guardar se quitan los scripts, formularios, iframes y estilos peligrosos. Las imágenes incrustadas (data:) se guardan como imágenes de la firma.</p>
    </Dialog>
  );
}
