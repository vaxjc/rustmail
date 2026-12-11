import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState, type KeyboardEvent } from "react";
import { Bold, ImagePlus, Italic, Link2, List, ListOrdered, RemoveFormatting, TextQuote, Underline } from "lucide-react";
import { Dialog } from "../../lib/ui";
import { IMAGE_SIZES, imageTag, insertWidth } from "./signatureHtml";

export type RichEditorHandle = {
  focus: (atStart?: boolean) => void;
  getHtml: () => string;
  setHtml: (html: string) => void;
  /** Inserta HTML en el cursor (o al principio si el editor no tenía el foco). */
  insertHtml: (html: string) => void;
  element: () => HTMLDivElement | null;
};

type Cmd = "bold" | "italic" | "underline" | "insertUnorderedList" | "insertOrderedList";

const TOOLS: { cmd: Cmd; label: string; key: string; icon: JSX.Element }[] = [
  { cmd: "bold", label: "Negrita", key: "Ctrl+B", icon: <Bold size={16} /> },
  { cmd: "italic", label: "Cursiva", key: "Ctrl+I", icon: <Italic size={16} /> },
  { cmd: "underline", label: "Subrayado", key: "Ctrl+U", icon: <Underline size={16} /> },
  { cmd: "insertUnorderedList", label: "Lista con viñetas", key: "Ctrl+Mayús+8", icon: <List size={16} /> },
  { cmd: "insertOrderedList", label: "Lista numerada", key: "Ctrl+Mayús+7", icon: <ListOrdered size={16} /> },
];

/**
 * Editor de texto enriquecido sobre `contentEditable` y `execCommand` (lo soportan todos los
 * navegadores y conserva deshacer/rehacer nativo). El HTML resultante lo sanea el servidor.
 */
export const RichEditor = forwardRef<
  RichEditorHandle,
  {
    initialHtml: string;
    onChange: (html: string) => void;
    onFiles?: (files: File[]) => void;
    showToolbar: boolean;
    label: string;
    className?: string;
    autoFocus?: boolean;
    onKeyDown?: (e: KeyboardEvent<HTMLDivElement>) => void;
    /**
     * Imágenes en el texto (firmas): botón «Insertar imagen», pegar y soltar imágenes las sube con esta
     * función e inserta un `<img>` con la URL devuelta; al pulsar una imagen aparecen tamaño, texto
     * alternativo y enlace. `null` = no se insertó (la función ya avisó del error).
     */
    onImageUpload?: (file: File) => Promise<{ url: string; width: number } | null>;
  }
>(function RichEditor({ initialHtml, onChange, onFiles, showToolbar, label, className, autoFocus, onKeyDown, onImageUpload }, ref) {
  const el = useRef<HTMLDivElement>(null);
  const savedRange = useRef<Range | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const [active, setActive] = useState<Record<string, boolean>>({});
  const [link, setLink] = useState<{ text: string; url: string; hadSelection: boolean } | null>(null);
  const [img, setImg] = useState<HTMLImageElement | null>(null);
  const [imgDialog, setImgDialog] = useState<"alt" | "link" | null>(null);
  const [uploading, setUploading] = useState(0);
  // La imagen seleccionada se cambia en el DOM: esto vuelve a pintar su barra.
  const [, repaint] = useState(0);

  const emit = useCallback(() => onChange(el.current?.innerHTML ?? ""), [onChange]);

  useEffect(() => {
    if (el.current) el.current.innerHTML = initialHtml;
    try {
      document.execCommand("defaultParagraphSeparator", false, "div");
    } catch {
      /* navegadores sin soporte: usan su separador */
    }
    if (autoFocus) window.setTimeout(() => focusAt(true), 0);
    // Solo al montar: después el contenido es del usuario.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const focusAt = (start: boolean) => {
    const node = el.current;
    if (!node) return;
    node.focus({ preventScroll: true });
    const sel = window.getSelection();
    if (!sel) return;
    const r = document.createRange();
    if (start) {
      const first = node.firstChild;
      if (first) r.setStart(first, 0);
      else r.setStart(node, 0);
      r.collapse(true);
    } else {
      r.selectNodeContents(node);
      r.collapse(false);
    }
    sel.removeAllRanges();
    sel.addRange(r);
  };

  const inside = () => {
    const sel = window.getSelection();
    return !!sel && sel.rangeCount > 0 && !!el.current?.contains(sel.getRangeAt(0).commonAncestorContainer);
  };

  useImperativeHandle(ref, () => ({
    focus: (atStart) => focusAt(!!atStart),
    getHtml: () => el.current?.innerHTML ?? "",
    setHtml: (html) => {
      if (el.current) el.current.innerHTML = html;
    },
    insertHtml: (html) => {
      if (!inside()) focusAt(true);
      document.execCommand("insertHTML", false, html);
      emit();
    },
    element: () => el.current,
  }));

  // Estado de los botones (negrita activa, etc.) según el cursor.
  useEffect(() => {
    if (!showToolbar) return;
    const onSel = () => {
      if (!inside()) return;
      const next: Record<string, boolean> = {};
      for (const t of TOOLS) {
        try {
          next[t.cmd] = document.queryCommandState(t.cmd);
        } catch {
          next[t.cmd] = false;
        }
      }
      setActive(next);
    };
    document.addEventListener("selectionchange", onSel);
    return () => document.removeEventListener("selectionchange", onSel);
  }, [showToolbar]);

  const exec = (cmd: string, value?: string) => {
    if (!inside()) el.current?.focus();
    document.execCommand(cmd, false, value);
    emit();
  };

  const toggleQuote = () => {
    if (!inside()) el.current?.focus();
    const sel = window.getSelection();
    const node = sel?.anchorNode instanceof Element ? sel.anchorNode : sel?.anchorNode?.parentElement;
    const inQuote = !!node?.closest("blockquote") && el.current?.contains(node.closest("blockquote"));
    exec("formatBlock", inQuote ? "div" : "blockquote");
  };

  const clearFormat = () => {
    exec("removeFormat");
    exec("unlink");
  };

  const openLink = () => {
    const sel = window.getSelection();
    savedRange.current = inside() && sel ? sel.getRangeAt(0).cloneRange() : null;
    const text = savedRange.current?.toString() ?? "";
    const anchor = (savedRange.current?.commonAncestorContainer as Element | null)?.parentElement?.closest?.("a");
    setLink({ text, url: anchor?.getAttribute("href") ?? "", hadSelection: !!text });
  };

  const applyLink = (text: string, rawUrl: string) => {
    setLink(null);
    let url = rawUrl.trim();
    if (!url) return;
    if (/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(url)) url = `mailto:${url}`;
    else if (!/^(https?:|mailto:|tel:)/i.test(url)) url = `https://${url}`;
    const node = el.current;
    if (!node) return;
    node.focus();
    const sel = window.getSelection();
    if (savedRange.current && sel) {
      sel.removeAllRanges();
      sel.addRange(savedRange.current);
    } else focusAt(false);
    if (savedRange.current && !savedRange.current.collapsed && text === savedRange.current.toString()) {
      document.execCommand("createLink", false, url);
    } else {
      const a = document.createElement("a");
      a.href = url;
      a.textContent = text.trim() || rawUrl.trim();
      document.execCommand("insertHTML", false, a.outerHTML);
    }
    emit();
  };

  // ---- Imágenes (solo con onImageUpload) ----
  const imageFiles = (files: File[]) => files.filter((f) => f.type.startsWith("image/"));

  const insertImages = async (files: File[]) => {
    if (!onImageUpload || !files.length) return;
    const sel = window.getSelection();
    let range = inside() && sel?.rangeCount ? sel.getRangeAt(0).cloneRange() : null;
    setUploading((n) => n + files.length);
    try {
      for (const f of files) {
        const r = await onImageUpload(f);
        setUploading((n) => n - 1);
        if (!r) continue;
        const node = el.current;
        if (!node) return;
        node.focus();
        const s = window.getSelection();
        if (range && s && node.contains(range.commonAncestorContainer)) {
          s.removeAllRanges();
          s.addRange(range);
        } else focusAt(false);
        document.execCommand("insertHTML", false, imageTag(r.url, insertWidth(r.width)));
        // Las siguientes, detrás de esta.
        range = s?.rangeCount ? s.getRangeAt(0).cloneRange() : null;
        emit();
      }
    } finally {
      setUploading(0);
    }
  };

  // La imagen seleccionada deja de estarlo si sale del editor (borrada, deshacer…).
  useEffect(() => {
    if (img && !el.current?.contains(img)) setImg(null);
  });

  const imgLink = img?.parentElement?.tagName === "A" ? (img.parentElement as HTMLAnchorElement) : null;

  const resizeImg = (width: number | null) => {
    if (!img) return;
    img.removeAttribute("height");
    img.style.removeProperty("width");
    img.style.removeProperty("height");
    if (width === null) img.removeAttribute("width");
    else img.setAttribute("width", String(width));
    emit();
    repaint((n) => n + 1);
  };

  const setImgAlt = (alt: string) => {
    img?.setAttribute("alt", alt);
    setImgDialog(null);
    emit();
  };

  const setImgLink = (raw: string) => {
    setImgDialog(null);
    if (!img) return;
    let url = raw.trim();
    if (!url) {
      if (imgLink) imgLink.replaceWith(img);
    } else {
      if (/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(url)) url = `mailto:${url}`;
      else if (!/^(https?:|mailto:|tel:)/i.test(url)) url = `https://${url}`;
      if (imgLink) imgLink.setAttribute("href", url);
      else {
        const a = document.createElement("a");
        a.href = url;
        img.replaceWith(a);
        a.append(img);
      }
    }
    emit();
    repaint((n) => n + 1);
  };

  const removeImg = () => {
    if (!img) return;
    (imgLink && imgLink.childNodes.length === 1 ? imgLink : img).remove();
    setImg(null);
    emit();
  };

  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    const mod = e.ctrlKey || e.metaKey;
    if (mod && !e.shiftKey && e.key.toLowerCase() === "k") {
      e.preventDefault();
      openLink();
      return;
    }
    if (mod && e.shiftKey && ["Digit7", "Digit8", "Digit9"].includes(e.code)) {
      e.preventDefault();
      if (e.code === "Digit7") exec("insertOrderedList");
      else if (e.code === "Digit8") exec("insertUnorderedList");
      else toggleQuote();
      return;
    }
    onKeyDown?.(e);
  };

  return (
    <>
      {showToolbar && (
        <div className="cmp-toolbar" role="toolbar" aria-label="Formato del texto">
          {TOOLS.slice(0, 3).map((t) => (
            <ToolBtn key={t.cmd} label={`${t.label} (${t.key})`} on={!!active[t.cmd]} onClick={() => exec(t.cmd)}>
              {t.icon}
            </ToolBtn>
          ))}
          <span className="cmp-toolbar-sep" />
          {TOOLS.slice(3).map((t) => (
            <ToolBtn key={t.cmd} label={`${t.label} (${t.key})`} on={!!active[t.cmd]} onClick={() => exec(t.cmd)}>
              {t.icon}
            </ToolBtn>
          ))}
          <span className="cmp-toolbar-sep" />
          <ToolBtn label="Insertar enlace (Ctrl+K)" onClick={openLink}>
            <Link2 size={16} />
          </ToolBtn>
          <ToolBtn label="Cita (Ctrl+Mayús+9)" onClick={toggleQuote}>
            <TextQuote size={16} />
          </ToolBtn>
          <ToolBtn label="Quitar formato" onClick={clearFormat}>
            <RemoveFormatting size={16} />
          </ToolBtn>
          {onImageUpload && (
            <>
              <span className="cmp-toolbar-sep" />
              <ToolBtn label="Insertar imagen" onClick={() => fileInput.current?.click()}>
                <ImagePlus size={16} />
              </ToolBtn>
              <input
                ref={fileInput}
                type="file"
                accept="image/png,image/jpeg,image/gif,image/webp"
                multiple
                hidden
                onChange={(e) => {
                  const files = [...(e.target.files ?? [])];
                  e.target.value = "";
                  void insertImages(files);
                }}
              />
              {uploading > 0 && <span className="cmp-toolbar-note" role="status">Subiendo imagen…</span>}
            </>
          )}
        </div>
      )}
      {onImageUpload && img && (
        <div className="cmp-imgbar" role="toolbar" aria-label="Imagen seleccionada">
          <span className="cmp-imgbar-title">Imagen:</span>
          {IMAGE_SIZES.map((s) => {
            const w = img.getAttribute("width");
            const on = s.width === null ? !w : w === String(s.width);
            return (
              <button key={s.label} type="button" className={`cmp-imgbar-btn${on ? " on" : ""}`} aria-pressed={on} onMouseDown={(e) => e.preventDefault()} onClick={() => resizeImg(s.width)}>
                {s.label}
              </button>
            );
          })}
          <span className="cmp-toolbar-sep" />
          <button type="button" className="cmp-imgbar-btn" onClick={() => setImgDialog("alt")}>
            Texto alternativo…
          </button>
          <button type="button" className="cmp-imgbar-btn" onClick={() => setImgDialog("link")}>
            {imgLink ? "Cambiar enlace…" : "Enlace…"}
          </button>
          <button type="button" className="cmp-imgbar-btn danger" onClick={removeImg}>
            Quitar imagen
          </button>
        </div>
      )}
      <div
        ref={el}
        className={`cmp-editor${className ? " " + className : ""}`}
        contentEditable
        suppressContentEditableWarning
        role="textbox"
        aria-multiline="true"
        aria-label={label}
        spellCheck
        onInput={emit}
        onBlur={emit}
        onKeyDown={keys}
        onClick={(e) => {
          if (!onImageUpload) return;
          const t = e.target as HTMLElement;
          setImg(t.tagName === "IMG" ? (t as HTMLImageElement) : null);
        }}
        onPaste={(e) => {
          const files = [...e.clipboardData.files];
          // Con imágenes en el texto (firmas), las imágenes pegadas se suben y se insertan.
          if (onImageUpload && imageFiles(files).length) {
            e.preventDefault();
            void insertImages(imageFiles(files));
            return;
          }
          if (files.length && onFiles) {
            e.preventDefault();
            onFiles(files);
          }
        }}
        onDrop={(e) => {
          const files = [...e.dataTransfer.files];
          if (onImageUpload && imageFiles(files).length) {
            e.preventDefault();
            e.stopPropagation();
            // El cursor, donde se suelta.
            const pos = document.caretRangeFromPoint?.(e.clientX, e.clientY);
            if (pos) {
              const s = window.getSelection();
              s?.removeAllRanges();
              s?.addRange(pos);
            }
            void insertImages(imageFiles(files));
            return;
          }
          // Los archivos soltados sobre el texto se adjuntan (no se incrustan).
          if (files.length && onFiles) {
            e.preventDefault();
            e.stopPropagation();
            onFiles(files);
          }
        }}
      />
      {link && <LinkDialog initial={link} onClose={() => setLink(null)} onApply={applyLink} />}
      {img && imgDialog === "alt" && (
        <TextDialog
          title="Texto alternativo"
          label="Describe la imagen (lo leen los lectores de pantalla y se ve si la imagen no carga)"
          initial={img.getAttribute("alt") ?? ""}
          onClose={() => setImgDialog(null)}
          onApply={setImgAlt}
        />
      )}
      {img && imgDialog === "link" && (
        <TextDialog
          title="Enlace de la imagen"
          label="Dirección web o correo (vacío para quitar el enlace)"
          initial={imgLink?.getAttribute("href") ?? ""}
          placeholder="https://"
          onClose={() => setImgDialog(null)}
          onApply={setImgLink}
        />
      )}
    </>
  );
});

function ToolBtn({ label, on, onClick, children }: { label: string; on?: boolean; onClick: () => void; children: JSX.Element }) {
  return (
    <button
      type="button"
      className={`cmp-tool${on ? " on" : ""}`}
      aria-label={label}
      title={label}
      aria-pressed={on === undefined ? undefined : on}
      // Que el botón no robe la selección del editor.
      onMouseDown={(e) => e.preventDefault()}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

function LinkDialog({ initial, onClose, onApply }: { initial: { text: string; url: string }; onClose: () => void; onApply: (text: string, url: string) => void }) {
  const [text, setText] = useState(initial.text);
  const [url, setUrl] = useState(initial.url);
  const submit = () => url.trim() && onApply(text, url);
  return (
    <Dialog
      title="Insertar enlace"
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={!url.trim()} onClick={submit}>
            Aceptar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Texto que se muestra</span>
        <input value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === "Enter" && submit()} />
      </label>
      <label className="field">
        <span>Dirección web o correo</span>
        <input
          value={url}
          autoFocus
          inputMode="url"
          placeholder="https://"
          onChange={(e) => setUrl(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && submit()}
        />
      </label>
    </Dialog>
  );
}

function TextDialog({ title, label, initial, placeholder, onClose, onApply }: { title: string; label: string; initial: string; placeholder?: string; onClose: () => void; onApply: (v: string) => void }) {
  const [v, setV] = useState(initial);
  return (
    <Dialog
      title={title}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" onClick={() => onApply(v)}>
            Aceptar
          </button>
        </>
      }
    >
      <label className="field">
        <span>{label}</span>
        <input value={v} autoFocus placeholder={placeholder} maxLength={500} onChange={(e) => setV(e.target.value)} onKeyDown={(e) => e.key === "Enter" && onApply(v)} />
      </label>
    </Dialog>
  );
}
