import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState, type KeyboardEvent, type JSX } from "react";
import { Bold, ImagePlus, Italic, Link2, List, ListOrdered, RemoveFormatting, TextQuote, Underline } from "lucide-react";
import { Dialog } from "../../lib/ui";
import { IMAGE_SIZES, imageTag, insertWidth } from "./signatureHtml";
import { useT, type ComposeKey } from "../compose.i18n";

export type RichEditorHandle = {
  focus: (atStart?: boolean) => void;
  getHtml: () => string;
  setHtml: (html: string) => void;
  /** Inserts HTML at the cursor (or at the beginning if the editor didn't have focus). */
  insertHtml: (html: string) => void;
  element: () => HTMLDivElement | null;
};

type Cmd = "bold" | "italic" | "underline" | "insertUnorderedList" | "insertOrderedList";

// Labels (with their shortcut) are catalogue keys, translated when rendering.
const TOOLS: { cmd: Cmd; labelKey: ComposeKey; icon: JSX.Element }[] = [
  { cmd: "bold", labelKey: "editor.bold", icon: <Bold size={16} /> },
  { cmd: "italic", labelKey: "editor.italic", icon: <Italic size={16} /> },
  { cmd: "underline", labelKey: "editor.underline", icon: <Underline size={16} /> },
  { cmd: "insertUnorderedList", labelKey: "editor.bullets", icon: <List size={16} /> },
  { cmd: "insertOrderedList", labelKey: "editor.numbered", icon: <ListOrdered size={16} /> },
];

/**
 * Rich text editor on `contentEditable` and `execCommand` (supported by every
 * browser and keeps native undo/redo). The resulting HTML is sanitized by the server.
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
     * Images in the text (signatures): the "Insert image" button, pasting and dropping images upload them with this
     * function and insert an `<img>` with the returned URL; clicking an image shows size, alt
     * text and link. `null` = nothing was inserted (the function already reported the error).
     */
    onImageUpload?: (file: File) => Promise<{ url: string; width: number } | null>;
  }
>(function RichEditor({ initialHtml, onChange, onFiles, showToolbar, label, className, autoFocus, onKeyDown, onImageUpload }, ref) {
  const t = useT();
  const el = useRef<HTMLDivElement>(null);
  const savedRange = useRef<Range | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const [active, setActive] = useState<Record<string, boolean>>({});
  const [link, setLink] = useState<{ text: string; url: string; hadSelection: boolean } | null>(null);
  const [img, setImg] = useState<HTMLImageElement | null>(null);
  const [imgDialog, setImgDialog] = useState<"alt" | "link" | null>(null);
  const [uploading, setUploading] = useState(0);
  // The selected image is changed in the DOM: this re-renders its toolbar.
  const [, repaint] = useState(0);

  const emit = useCallback(() => onChange(el.current?.innerHTML ?? ""), [onChange]);

  useEffect(() => {
    if (el.current) el.current.innerHTML = initialHtml;
    try {
      document.execCommand("defaultParagraphSeparator", false, "div");
    } catch {
      /* browsers without support: they use their own separator */
    }
    if (autoFocus) window.setTimeout(() => focusAt(true), 0);
    // Only on mount: after that the content belongs to the user.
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

  // Button state (bold active, etc.) according to the cursor.
  useEffect(() => {
    if (!showToolbar) return;
    const onSel = () => {
      if (!inside()) return;
      const next: Record<string, boolean> = {};
      for (const tool of TOOLS) {
        try {
          next[tool.cmd] = document.queryCommandState(tool.cmd);
        } catch {
          next[tool.cmd] = false;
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

  // ---- Images (only with onImageUpload) ----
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
        // The next ones, after this one.
        range = s?.rangeCount ? s.getRangeAt(0).cloneRange() : null;
        emit();
      }
    } finally {
      setUploading(0);
    }
  };

  // The selected image stops being selected if it leaves the editor (deleted, undo…).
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
        <div className="cmp-toolbar" role="toolbar" aria-label={t("editor.toolbar")}>
          {TOOLS.slice(0, 3).map((tool) => (
            <ToolBtn key={tool.cmd} label={t(tool.labelKey)} on={!!active[tool.cmd]} onClick={() => exec(tool.cmd)}>
              {tool.icon}
            </ToolBtn>
          ))}
          <span className="cmp-toolbar-sep" />
          {TOOLS.slice(3).map((tool) => (
            <ToolBtn key={tool.cmd} label={t(tool.labelKey)} on={!!active[tool.cmd]} onClick={() => exec(tool.cmd)}>
              {tool.icon}
            </ToolBtn>
          ))}
          <span className="cmp-toolbar-sep" />
          <ToolBtn label={t("editor.link")} onClick={openLink}>
            <Link2 size={16} />
          </ToolBtn>
          <ToolBtn label={t("editor.quote")} onClick={toggleQuote}>
            <TextQuote size={16} />
          </ToolBtn>
          <ToolBtn label={t("editor.clear")} onClick={clearFormat}>
            <RemoveFormatting size={16} />
          </ToolBtn>
          {onImageUpload && (
            <>
              <span className="cmp-toolbar-sep" />
              <ToolBtn label={t("editor.insertImage")} onClick={() => fileInput.current?.click()}>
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
              {uploading > 0 && <span className="cmp-toolbar-note" role="status">{t("editor.uploadingImage")}</span>}
            </>
          )}
        </div>
      )}
      {onImageUpload && img && (
        <div className="cmp-imgbar" role="toolbar" aria-label={t("editor.imageBar")}>
          <span className="cmp-imgbar-title">{t("editor.imageLabel")}</span>
          {IMAGE_SIZES.map((s) => {
            const w = img.getAttribute("width");
            const on = s.width === null ? !w : w === String(s.width);
            return (
              <button key={s.labelKey} type="button" className={`cmp-imgbar-btn${on ? " on" : ""}`} aria-pressed={on} onMouseDown={(e) => e.preventDefault()} onClick={() => resizeImg(s.width)}>
                {t(s.labelKey)}
              </button>
            );
          })}
          <span className="cmp-toolbar-sep" />
          <button type="button" className="cmp-imgbar-btn" onClick={() => setImgDialog("alt")}>
            {t("editor.altText")}
          </button>
          <button type="button" className="cmp-imgbar-btn" onClick={() => setImgDialog("link")}>
            {imgLink ? t("editor.changeLink") : t("editor.imageLink")}
          </button>
          <button type="button" className="cmp-imgbar-btn danger" onClick={removeImg}>
            {t("editor.removeImage")}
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
          const target = e.target as HTMLElement;
          setImg(target.tagName === "IMG" ? (target as HTMLImageElement) : null);
        }}
        onPaste={(e) => {
          const files = [...e.clipboardData.files];
          // With images in the text (signatures), pasted images are uploaded and inserted.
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
            // The cursor, where it's dropped.
            const pos = document.caretRangeFromPoint?.(e.clientX, e.clientY);
            if (pos) {
              const s = window.getSelection();
              s?.removeAllRanges();
              s?.addRange(pos);
            }
            void insertImages(imageFiles(files));
            return;
          }
          // Files dropped on the text are attached (not embedded).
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
          title={t("editor.altTitle")}
          label={t("editor.altLabel")}
          initial={img.getAttribute("alt") ?? ""}
          onClose={() => setImgDialog(null)}
          onApply={setImgAlt}
        />
      )}
      {img && imgDialog === "link" && (
        <TextDialog
          title={t("editor.imgLinkTitle")}
          label={t("editor.imgLinkLabel")}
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
      // Keep the button from stealing the editor's selection.
      onMouseDown={(e) => e.preventDefault()}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

function LinkDialog({ initial, onClose, onApply }: { initial: { text: string; url: string }; onClose: () => void; onApply: (text: string, url: string) => void }) {
  const t = useT();
  const [text, setText] = useState(initial.text);
  const [url, setUrl] = useState(initial.url);
  const submit = () => url.trim() && onApply(text, url);
  return (
    <Dialog
      title={t("editor.linkTitle")}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={!url.trim()} onClick={submit}>
            {t("editor.ok")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("editor.linkText")}</span>
        <input value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === "Enter" && submit()} />
      </label>
      <label className="field">
        <span>{t("editor.linkUrl")}</span>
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
  const t = useT();
  const [v, setV] = useState(initial);
  return (
    <Dialog
      title={title}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" onClick={() => onApply(v)}>
            {t("editor.ok")}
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
