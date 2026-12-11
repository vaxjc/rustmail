// Presentations editor: shared shell (EditorShell), slide strip, canvas, format panel,
// speaker notes, menus, keyboard shortcuts, clipboard, images and AI.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import {
  AlignCenter,
  AlignJustify,
  AlignLeft,
  AlignRight,
  BarChart3,
  Bold,
  ChevronDown,
  Image as ImageIcon,
  Italic,
  LayoutTemplate,
  List,
  ListOrdered,
  Minus,
  MonitorPlay,
  Palette,
  PanelRight,
  Play,
  Plus,
  Redo2,
  Shapes,
  Table as TableIcon,
  Type,
  Underline,
  Undo2,
  Video,
} from "lucide-react";
import * as Y from "yjs";
import { EditorShell, type MenuDef, type MenuEntry as ShellEntry, type CommentAnchorAdapter } from "../../office";
import { AiIcon } from "../../lib/AiIcon";
import { useToast } from "../../lib/toast";
import { useMedia, MOBILE } from "../../lib/useMedia";
import { api } from "../../api";
import { DrivePicker } from "../../drive/Picker";
import { errText, type Item } from "../../drive/driveApi";
import { ASSET_PREFIX, assetUrl, dataUrlToBlob, registerAsset, uploadImage } from "../data/assets";
import { makeAwarenessSetter, useDeck, usePreviewSync, useSlidePeers, useSlidesSession } from "../data/session";
import { useAiWriting } from "../data/slidesApi";
import { LAYOUTS, newShape } from "../model/layouts";
import { plainText, plainToDelta } from "../model/richtext";
import { applyFormat, commonAttrs } from "../model/textops";
import { FONT_CHOICES } from "../model/themes";
import { SLIDE_W, slideHeight, uid, type ChartElement, type Deck, type ImageElement, type LayoutId, type Slide, type SlideElement, type TableElement, type TextAttrs, type TextElement, type VideoElement } from "../model/types";
import { cloneSlide, docToDeck, type DeckStore } from "../model/ydoc";
import { SHAPES } from "../render/shapes";
import { AssetContext, SlideView } from "../render/SlideView";
import type { SlidesExportApp } from "../formats";
import "../formats";
import { AiPanel } from "./AiPanel";
import { Canvas, groupOf } from "./Canvas";
import { Filmstrip } from "./Filmstrip";
import { FormatPanel } from "./FormatPanel";
import { align as alignEls, distribute as distributeEls, type AlignHow } from "./geometry";
import { NotesPane } from "./NotesPane";
import { CLIP_MARK, type TextEditorHandle } from "./TextEditor";
import { LayoutGrid, ThemePanel } from "./ThemePanel";
import { ColorPicker, FloatingMenu, MenuButton, Modal, type MenuEntry } from "./ui";
import { useT } from "../editor.i18n";
import { t as ts } from "../i18n";

type Panel = "format" | "theme" | "ai" | null;
type Clip = { deck: string; elements?: SlideElement[]; slides?: Slide[] };
const CLIP_KEY = "rustmail-slides-clipboard";
const ZOOMS = [0.5, 0.75, 1, 1.5, 2];

function isTyping(t: EventTarget | null) {
  const el = t as HTMLElement | null;
  return !!el && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));
}

function readClip(text: string | null | undefined): Clip | null {
  if (!text?.startsWith(CLIP_MARK)) return null;
  try {
    return JSON.parse(text.slice(CLIP_MARK.length)) as Clip;
  } catch {
    return null;
  }
}

/** Copy of elements with new ids, keeping the groups between them. */
function freshElements(els: SlideElement[], dx: number, dy: number, z0: number): SlideElement[] {
  const groups = new Map<string, string>();
  return [...els]
    .sort((a, b) => a.z - b.z)
    .map((e, i) => {
      const c = structuredClone(e);
      c.id = uid("e");
      c.x += dx;
      c.y += dy;
      c.z = z0 + i + 1;
      c.placeholder = null;
      if (e.group) {
        if (!groups.has(e.group)) groups.set(e.group, uid("g"));
        c.group = groups.get(e.group)!;
      }
      return c;
    });
}

function freshSlide(s: Slide): Slide {
  const c = cloneSlide(s);
  return c;
}

function assetIds(els: SlideElement[], slides: Slide[] = []): string[] {
  const out = new Set<string>();
  const add = (src?: string) => src?.startsWith(ASSET_PREFIX) && out.add(src.slice(ASSET_PREFIX.length));
  for (const e of els) if (e.type === "image") add(e.src);
  for (const s of slides) {
    if (s.background?.kind === "image") add(s.background.src);
    for (const e of s.elements) if (e.type === "image") add(e.src);
  }
  return [...out];
}

async function naturalSize(url: string): Promise<{ width: number; height: number }> {
  const img = new Image();
  img.src = url;
  try {
    await img.decode();
    return { width: img.naturalWidth || 400, height: img.naturalHeight || 300 };
  } catch {
    return { width: 400, height: 300 };
  }
}

export function SlidesEditor({ id }: { id: string }) {
  const { provider, state, store, canEdit } = useSlidesSession(id);
  const deck = useDeck(store);
  const generation = state?.generation ?? 0;
  const ready = !!store && !!deck && !!state?.synced && deck.slides.length > 0;
  return (
    <SlidesShell id={id} provider={provider} state={state} store={store} deck={ready ? deck : null} canEdit={canEdit} key={generation} />
  );
}

type ShellProps = {
  id: string;
  provider: ReturnType<typeof useSlidesSession>["provider"];
  state: ReturnType<typeof useSlidesSession>["state"];
  store: DeckStore | null;
  deck: Deck | null;
  canEdit: boolean;
};

function SlidesShell({ id, provider, state, store, deck, canEdit }: ShellProps) {
  const t = useT();
  const toast = useToast();
  const navigate = useNavigate();
  const [sp] = useSearchParams();
  const mobile = useMedia(MOBILE);
  const aiOn = useAiWriting();
  const peers = useSlidePeers(provider, state?.generation ?? 0);
  const setAware = useMemo(() => makeAwarenessSetter(provider), [provider]);
  usePreviewSync(provider, deck, canEdit);

  const [currentId, setCurrentId] = useState<string | null>(null);
  const [selectedSlides, setSelectedSlides] = useState<string[]>([]);
  const [selection, setSelectionRaw] = useState<string[]>([]);
  const [editing, setEditingRaw] = useState<{ id: string; all: boolean } | null>(null);
  const [panel, setPanel] = useState<Panel>(null);
  const [zoom, setZoom] = useState<number | "fit">("fit");
  const [grid, setGrid] = useState(false);
  const [rulers, setRulers] = useState(false);
  const [notesOpen, setNotesOpen] = useState(!mobile);
  const [stripOpen, setStripOpen] = useState(true);
  const [textAttrs, setTextAttrs] = useState<TextAttrs>({});
  const [focusArea, setFocusArea] = useState<"canvas" | "strip">("canvas");
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuEntry[] } | null>(null);
  const [modal, setModal] = useState<ReactNode>(null);
  const [picker, setPicker] = useState<null | "insert" | "background">(null);
  const [layoutPick, setLayoutPick] = useState<null | "new" | "change">(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const fileTarget = useRef<{ kind: "insert" } | { kind: "replace"; elId: string } | { kind: "background" }>({ kind: "insert" });
  const textRef = useRef<TextEditorHandle | null>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const [stage, setStage] = useState({ w: 800, h: 500 });

  const slide = useMemo(() => {
    if (!deck) return null;
    return deck.slides.find((s) => s.id === currentId) ?? deck.slides[0] ?? null;
  }, [deck, currentId]);
  const slideIndex = deck && slide ? deck.slides.indexOf(slide) : 0;
  const H = deck ? slideHeight(deck.size) : 540;

  // Initial slide (?slide=N after presenting) and import warnings.
  useEffect(() => {
    if (!deck || currentId) return;
    const n = Number(sp.get("slide"));
    setCurrentId(deck.slides[Number.isFinite(n) && n > 0 ? Math.min(n, deck.slides.length - 1) : 0]?.id ?? null);
    try {
      const w = sessionStorage.getItem("rustmail-slides-import-warnings");
      if (w) {
        sessionStorage.removeItem("rustmail-slides-import-warnings");
        const list = JSON.parse(w) as string[];
        if (list.length) toast(t("toast.importWarnings", { list: list.join(" ") }));
      }
    } catch {
      /* nothing */
    }
  }, [deck, currentId, sp, toast, t]);

  // If the current slide disappears (someone else deletes it), the neighbour is chosen.
  useEffect(() => {
    if (deck && currentId && !deck.slides.some((s) => s.id === currentId)) setCurrentId(deck.slides[Math.min(slideIndex, deck.slides.length - 1)]?.id ?? null);
  }, [deck, currentId, slideIndex]);

  const setSelection = useCallback(
    (ids: string[]) => {
      setSelectionRaw(ids);
      setAware({ sel: ids });
    },
    [setAware],
  );
  const setEditing = useCallback((elId: string | null, all = false) => {
    setEditingRaw(elId ? { id: elId, all } : null);
    if (!elId) setTextAttrs({});
  }, []);

  const goto = useCallback(
    (sid: string) => {
      setCurrentId(sid);
      setSelectedSlides([sid]);
      setSelection([]);
      setEditing(null);
      setAware({ slide: sid, sel: [] });
    },
    [setSelection, setEditing, setAware],
  );
  useEffect(() => {
    if (slide) setAware({ slide: slide.id });
  }, [slide, setAware]);
  // Removes from the selection what someone else deleted.
  useEffect(() => {
    if (!slide) return;
    const ids = new Set(slide.elements.map((e) => e.id));
    if (selection.some((s) => !ids.has(s))) setSelection(selection.filter((s) => ids.has(s)));
    if (editing && !ids.has(editing.id)) setEditing(null);
  }, [slide, selection, editing, setSelection, setEditing]);

  // Size of the canvas area (for "Fit").
  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setStage({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setStage({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, [deck !== null]);
  const pad = mobile ? 16 : rulers ? 56 : 40;
  const fitScale = Math.max(0.1, Math.min((stage.w - pad) / SLIDE_W, (stage.h - pad) / H));
  const scale = zoom === "fit" ? fitScale : zoom;

  const selectedEls = useMemo(() => (slide ? slide.elements.filter((e) => selection.includes(e.id)) : []), [slide, selection]);
  const readOnly = !canEdit;

  // ---------- Images ----------

  // Imported images (data:) are uploaded to Drive so the document doesn't bloat.
  const externalizing = useRef(new Set<string>());
  useEffect(() => {
    if (!deck || !store || !canEdit) return;
    const pending: string[] = [];
    for (const s of deck.slides) {
      if (s.background?.kind === "image" && s.background.src.startsWith("data:")) pending.push(s.background.src);
      for (const e of s.elements) if (e.type === "image" && e.src.startsWith("data:")) pending.push(e.src);
    }
    const todo = [...new Set(pending)].filter((p) => !externalizing.current.has(p));
    if (!todo.length) return;
    todo.forEach((p) => externalizing.current.add(p));
    void (async () => {
      for (const [n, src] of todo.entries()) {
        try {
          const blob = dataUrlToBlob(src);
          const ext = blob.type.split("/")[1]?.replace("jpeg", "jpg") ?? "png";
          const r = await uploadImage(id, blob, `${ts("assets.imageName")}-${n + 1}.${ext}`);
          store.transact(() => {
            const d = docToDeck(store.doc);
            for (const s of d.slides) {
              if (s.background?.kind === "image" && s.background.src === src) store.setSlide(s.id, { background: { ...s.background, src: r.src } });
              const patches: Record<string, Partial<SlideElement>> = {};
              for (const e of s.elements) if (e.type === "image" && e.src === src) patches[e.id] = { src: r.src, driveId: r.item.id } as Partial<SlideElement>;
              if (Object.keys(patches).length) store.updateElements(s.id, patches);
            }
          });
        } catch {
          /* will be retried when reopening */
        }
      }
    })();
  }, [deck, store, canEdit, id]);

  const placeImage = useCallback(
    (src: string, width: number, height: number, driveId?: string, at?: { x: number; y: number }) => {
      if (!store || !slide || !deck) return;
      const k = Math.min(1, (SLIDE_W * 0.6) / width, (H * 0.6) / height);
      const w = Math.round(width * k);
      const h = Math.round(height * k);
      const x = at ? at.x - w / 2 : (SLIDE_W - w) / 2;
      const y = at ? at.y - h / 2 : (H - h) / 2;
      const el: ImageElement = { id: uid("e"), type: "image", src, driveId: driveId ?? null, x: Math.round(x), y: Math.round(y), w, h, rot: 0, z: store.maxZ(slide.id) + 1, fit: "cover" };
      store.addElements(slide.id, [el]);
      setSelection([el.id]);
    },
    [store, slide, deck, H, setSelection],
  );

  const handleFiles = useCallback(
    async (files: File[], at?: { x: number; y: number }) => {
      if (!store || !slide) return;
      const images = files.filter((f) => f.type.startsWith("image/"));
      if (!images.length) {
        toast(t("toast.onlyImages"));
        return;
      }
      const target = fileTarget.current;
      fileTarget.current = { kind: "insert" };
      for (const f of images) {
        try {
          toast(t("toast.uploading", { name: f.name }));
          const r = await uploadImage(id, f, f.name);
          if (target.kind === "replace") store.updateElement(slide.id, target.elId, { src: r.src, driveId: r.item.id } as Partial<SlideElement>);
          else if (target.kind === "background") store.setSlide(slide.id, { background: { kind: "image", src: r.src, fit: "cover" } });
          else placeImage(r.src, r.width, r.height, r.item.id, at);
        } catch (e) {
          toast(errText(e));
        }
        if (target.kind !== "insert") break;
      }
    },
    [store, slide, id, toast, placeImage, t],
  );

  const pickFromDrive = useCallback(
    async (files: Item[]) => {
      if (!store || !slide) return;
      const kind = picker;
      setPicker(null);
      for (const f of files) {
        if (!f.mime?.startsWith("image/")) {
          toast(t("toast.notImage", { name: f.name }));
          continue;
        }
        try {
          const r = await registerAsset(id, f.id);
          if (kind === "background") {
            store.setSlide(slide.id, { background: { kind: "image", src: r.src, fit: "cover" } });
            break;
          }
          const size = await naturalSize(assetUrl(id, r.src));
          placeImage(r.src, size.width, size.height, f.id);
        } catch (e) {
          toast(errText(e));
        }
      }
    },
    [store, slide, id, picker, toast, placeImage, t],
  );

  const openFile = (target: typeof fileTarget.current) => {
    fileTarget.current = target;
    fileRef.current?.click();
  };

  // ---------- Actions ----------

  const undo = useCallback(() => store?.undo.undo(), [store]);
  const redo = useCallback(() => store?.undo.redo(), [store]);

  const addSlide = useCallback(
    (layout: LayoutId = "title-body") => {
      if (!store || readOnly) return;
      const sid = store.addSlide(layout, slide?.id ?? null);
      goto(sid);
    },
    [store, slide, readOnly, goto],
  );

  const slideTargets = selectedSlides.length && slide && selectedSlides.includes(slide.id) ? selectedSlides : slide ? [slide.id] : [];

  const deleteSlides = useCallback(
    (ids: string[]) => {
      if (!store || !deck || readOnly) return;
      if (ids.length >= deck.slides.length) {
        toast(t("toast.minOneSlide"));
        return;
      }
      const idx = deck.slides.findIndex((s) => ids.includes(s.id));
      store.deleteSlides(ids);
      const rest = deck.slides.filter((s) => !ids.includes(s.id));
      goto(rest[Math.min(idx, rest.length - 1)].id);
    },
    [store, deck, readOnly, toast, goto, t],
  );

  const duplicateSlides = useCallback(
    (ids: string[]) => {
      if (!store || readOnly) return;
      const created = store.duplicateSlides(ids);
      if (created.length) goto(created[0]);
    },
    [store, readOnly, goto],
  );

  const deleteElements = useCallback(() => {
    if (!store || !slide || readOnly || !selection.length) return;
    const ids = selection.filter((sid) => !slide.elements.find((e) => e.id === sid)?.locked);
    store.deleteElements(slide.id, ids);
    setSelection([]);
  }, [store, slide, readOnly, selection, setSelection]);

  const nudge = useCallback(
    (dx: number, dy: number) => {
      if (!store || !slide || readOnly) return;
      const patches: Record<string, Partial<SlideElement>> = {};
      for (const e of selectedEls) if (!e.locked) patches[e.id] = { x: e.x + dx, y: e.y + dy };
      store.updateElements(slide.id, patches);
    },
    [store, slide, readOnly, selectedEls],
  );

  const doAlign = (how: AlignHow) => store && slide && store.updateElements(slide.id, alignEls(selectedEls.filter((e) => !e.locked), how, SLIDE_W, H));
  const doDistribute = (axis: "h" | "v") => store && slide && store.updateElements(slide.id, distributeEls(selectedEls.filter((e) => !e.locked), axis));
  const doReorder = (how: "front" | "back" | "forward" | "backward") => store && slide && store.reorder(slide.id, selection, how);
  const group = () => {
    if (!store || !slide || selection.length < 2) return;
    const g = uid("g");
    store.updateElements(slide.id, Object.fromEntries(selection.map((s) => [s, { group: g }])));
  };
  const ungroup = () => {
    if (!store || !slide) return;
    store.updateElements(slide.id, Object.fromEntries(selection.map((s) => [s, { group: null }])));
  };
  const toggleLock = () => {
    if (!store || !slide || !selectedEls.length) return;
    const lock = !selectedEls.every((e) => e.locked);
    store.updateElements(slide.id, Object.fromEntries(selectedEls.map((e) => [e.id, { locked: lock || undefined }])));
  };

  const insert = useCallback(
    (el: SlideElement) => {
      if (!store || !slide || readOnly) return;
      el.z = store.maxZ(slide.id) + 1;
      store.addElements(slide.id, [el]);
      setSelection([el.id]);
      setFocusArea("canvas");
      return el;
    },
    [store, slide, readOnly, setSelection],
  );

  const insertText = () => {
    const el: TextElement = { id: uid("e"), type: "text", x: SLIDE_W / 2 - 180, y: H / 2 - 30, w: 360, h: 60, rot: 0, z: 0, text: [{ insert: "\n" }], fontSize: 20, color: "$text", font: "body" };
    if (insert(el)) setEditing(el.id);
  };
  const insertShape = (shape: (typeof SHAPES)[number]["id"]) => {
    const el = newShape(shape, 0, 0, 0);
    el.x = Math.round((SLIDE_W - el.w) / 2);
    el.y = Math.round((H - el.h) / 2);
    insert(el);
  };
  const insertTable = (rows: number, cols: number) => {
    const w = Math.min(SLIDE_W - 120, cols * 160);
    const h = rows * 40;
    const cells: Record<string, string> = {};
    for (let c = 0; c < cols; c++) cells[`0:${c}`] = t("sample.column", { n: c + 1 });
    const el: TableElement = { id: uid("e"), type: "table", rows, cols, cells, header: true, banded: true, fontSize: 14, headerFill: "$accent1", borderColor: "$muted", x: Math.round((SLIDE_W - w) / 2), y: Math.round((H - h) / 2), w, h, rot: 0, z: 0 };
    insert(el);
  };
  const insertChart = (chart: ChartElement["chart"]) => {
    const el: ChartElement = {
      id: uid("e"),
      type: "chart",
      chart,
      data:
        chart === "pie"
          ? { labels: [t("sample.north"), t("sample.south"), t("sample.east"), t("sample.west")], series: [{ name: t("sample.sales"), values: [35, 25, 22, 18] }] }
          : { labels: [1, 2, 3, 4].map((n) => t("sample.quarter", { n })), series: [{ name: t("sample.thisYear"), values: [12, 18, 15, 22] }, { name: t("sample.lastYear"), values: [10, 13, 14, 16] }] },
      legend: true,
      x: SLIDE_W / 2 - 240,
      y: H / 2 - 150,
      w: 480,
      h: 300,
      rot: 0,
      z: 0,
    };
    insert(el);
    setPanel("format");
  };
  const insertVideo = () => {
    let url = "";
    setModal(
      <Modal
        title={t("video.title")}
        onClose={() => setModal(null)}
        actions={
          <>
            <button type="button" className="btn text" onClick={() => setModal(null)}>
              {t("action.cancel")}
            </button>
            <button
              type="button"
              className="btn primary"
              onClick={() => {
                const u = url.trim();
                if (!/^https?:\/\//i.test(u) && !u.startsWith("/")) {
                  toast(t("video.needHttps"));
                  return;
                }
                const el: VideoElement = { id: uid("e"), type: "video", url: u, x: SLIDE_W / 2 - 240, y: H / 2 - 135, w: 480, h: 270, rot: 0, z: 0 };
                insert(el);
                setModal(null);
              }}
            >
              {t("video.insert")}
            </button>
          </>
        }
      >
        <label className="sl-field">
          <span>{t("video.linkLabel")}</span>
          <input type="url" autoFocus placeholder="https://…" onChange={(e) => (url = e.target.value)} />
        </label>
        <p className="sl-hint">{t("video.hint")}</p>
      </Modal>,
    );
  };

  const renameSection = (sid: string) => {
    if (!store || !deck) return;
    const s = deck.slides.find((x) => x.id === sid);
    let name = s?.section ?? "";
    setModal(
      <Modal
        title={s?.section ? t("section.rename") : t("section.new")}
        onClose={() => setModal(null)}
        actions={
          <>
            {s?.section && (
              <button
                type="button"
                className="btn text"
                onClick={() => {
                  store.setSlide(sid, { section: null });
                  setModal(null);
                }}
              >
                {t("section.remove")}
              </button>
            )}
            <button
              type="button"
              className="btn primary"
              onClick={() => {
                store.setSlide(sid, { section: name.trim() || t("section.untitled") });
                setModal(null);
              }}
            >
              {t("action.save")}
            </button>
          </>
        }
      >
        <label className="sl-field">
          <span>{t("section.nameLabel")}</span>
          <input
            type="text"
            autoFocus
            defaultValue={name}
            onChange={(e) => (name = e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                store.setSlide(sid, { section: name.trim() || t("section.untitled") });
                setModal(null);
              }
            }}
          />
        </label>
      </Modal>,
    );
  };

  // ---------- Text formatting ----------

  const textTargets = selectedEls.filter((e): e is SlideElement & { text: import("../model/types").Delta } => e.type === "text" || e.type === "shape");
  const shownAttrs: TextAttrs = useMemo(() => {
    if (editing) return textAttrs;
    const first = textTargets[0];
    if (!first || !store || !slide) return {};
    const t = store.text(slide.id, first.id);
    return t ? commonAttrs(t, 0, Math.max(0, t.length - 1)) : {};
  }, [editing, textAttrs, textTargets, store, slide]);
  const baseOf = textTargets[0] ?? (editing ? slide?.elements.find((e) => e.id === editing.id) : undefined);
  const baseSize = (baseOf && "fontSize" in baseOf ? baseOf.fontSize : undefined) ?? 18;

  const format = (attrs: TextAttrs) => {
    if (readOnly) return;
    if (editing && textRef.current) {
      textRef.current.format(attrs);
      return;
    }
    if (!store || !slide || !textTargets.length) return;
    store.transact(() => {
      for (const e of textTargets) {
        const t = store.text(slide.id, e.id);
        if (t) applyFormat(t, 0, t.length, attrs);
      }
    });
  };
  const toggle = (k: "b" | "i" | "u") => format({ [k]: shownAttrs[k] ? undefined : true } as TextAttrs);
  const fontSize = shownAttrs.size ?? baseSize;
  const setFontSize = (n: number) => {
    const v = Math.max(6, Math.min(200, Math.round(n)));
    if (!editing && store && slide && textTargets.length) {
      // Not editing: changes the base size and removes the runs' sizes.
      store.transact(() => {
        for (const e of textTargets) {
          store.updateElement(slide.id, e.id, { fontSize: v } as Partial<SlideElement>);
          const t = store.text(slide.id, e.id);
          if (t) applyFormat(t, 0, t.length, { size: undefined });
        }
      });
    } else format({ size: v });
  };

  // ---------- Clipboard ----------

  const copy = useCallback(
    (cut: boolean, dt?: DataTransfer | null) => {
      if (!deck || !slide) return false;
      let clip: Clip | null = null;
      if (focusArea === "strip" && !selection.length) clip = { deck: id, slides: deck.slides.filter((s) => slideTargets.includes(s.id)) };
      else if (selection.length) {
        const ids = new Set(selection.flatMap((s) => groupOf(slide, s)));
        clip = { deck: id, elements: slide.elements.filter((e) => ids.has(e.id)) };
      }
      if (!clip) return false;
      const text = CLIP_MARK + JSON.stringify(clip);
      try {
        localStorage.setItem(CLIP_KEY, text);
      } catch {
        /* no storage */
      }
      if (dt) {
        dt.setData("text/plain", text);
        const plain = (clip.elements ?? clip.slides?.flatMap((s) => s.elements) ?? []).map((e) => (e.type === "text" || e.type === "shape" ? plainText(e.text).trim() : "")).filter(Boolean).join("\n");
        if (plain) dt.setData("text/rustmail-plain", plain);
      } else void navigator.clipboard?.writeText(text).catch(() => undefined);
      if (cut && !readOnly) {
        if (clip.slides) deleteSlides(clip.slides.map((s) => s.id));
        else deleteElements();
      }
      return true;
    },
    [deck, slide, focusArea, selection, slideTargets, id, readOnly, deleteSlides, deleteElements],
  );

  const pasteClip = useCallback(
    async (clip: Clip) => {
      if (!store || !slide || !deck || readOnly) return;
      if (clip.deck !== id) {
        // Images from another presentation: they're registered in this one too.
        for (const a of assetIds(clip.elements ?? [], clip.slides ?? [])) await registerAsset(id, a).catch(() => undefined);
      }
      if (clip.slides?.length) {
        const slides = clip.slides.map(freshSlide);
        store.insertSlides(slideIndex + 1, slides);
        goto(slides[0].id);
        return;
      }
      if (clip.elements?.length) {
        const same = clip.deck === id && clip.elements.every((e) => slide.elements.some((x) => x.id === e.id));
        const els = freshElements(clip.elements, same ? 16 : 0, same ? 16 : 0, store.maxZ(slide.id));
        store.addElements(slide.id, els);
        setSelection(els.map((e) => e.id));
      }
    },
    [store, slide, deck, readOnly, id, slideIndex, goto, setSelection],
  );

  const pasteFromMenu = useCallback(async () => {
    let text: string | null = null;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      text = null;
    }
    const clip = readClip(text) ?? readClip(localStorage.getItem(CLIP_KEY));
    if (clip) await pasteClip(clip);
    else if (text?.trim()) {
      const el: TextElement = { id: uid("e"), type: "text", x: 80, y: 80, w: SLIDE_W - 160, h: 80, rot: 0, z: 0, text: plainToDelta(text.trim()), fontSize: 18, color: "$text", font: "body" };
      insert(el);
    }
  }, [pasteClip, insert]);

  useEffect(() => {
    const onCopy = (e: ClipboardEvent) => {
      if (editing || isTyping(e.target) || modal) return;
      if (copy(e.type === "cut", e.clipboardData)) e.preventDefault();
    };
    const onPaste = (e: ClipboardEvent) => {
      if (editing || isTyping(e.target) || modal || readOnly) return;
      const dt = e.clipboardData;
      if (!dt) return;
      const files = Array.from(dt.files).filter((f) => f.type.startsWith("image/"));
      const clip = readClip(dt.getData("text/plain"));
      e.preventDefault();
      if (clip) void pasteClip(clip);
      else if (files.length) void handleFiles(files);
      else {
        const text = dt.getData("text/plain").trim();
        if (text) insert({ id: uid("e"), type: "text", x: 80, y: 80, w: SLIDE_W - 160, h: 80, rot: 0, z: 0, text: plainToDelta(text), fontSize: 18, color: "$text", font: "body" });
      }
    };
    document.addEventListener("copy", onCopy);
    document.addEventListener("cut", onCopy);
    document.addEventListener("paste", onPaste);
    return () => {
      document.removeEventListener("copy", onCopy);
      document.removeEventListener("cut", onCopy);
      document.removeEventListener("paste", onPaste);
    };
  }, [editing, modal, readOnly, copy, pasteClip, handleFiles, insert]);

  // ---------- Present ----------

  const present = useCallback(
    (from: number, presenterView = false) => {
      const url = `/slides/${encodeURIComponent(id)}/present?start=${from}`;
      if (presenterView) {
        window.open(`/slides/${encodeURIComponent(id)}/present?view=presenter&start=${from}`, `rustmail-presenter-${id}`, "width=1200,height=760");
      }
      void document.documentElement.requestFullscreen?.().catch(() => undefined);
      navigate(url);
    },
    [id, navigate],
  );

  const presentInMeeting = useCallback(async () => {
    try {
      const r = await api.createRoom(t("meeting.roomName", { title: document.title.replace(/ · [^·]* · RustMail$/, "") }).slice(0, 120), false);
      window.open(`/meet/${encodeURIComponent(r.room.code)}`, "_blank", "noopener");
      toast(t("toast.meetingCreated"));
      present(slideIndex);
    } catch (e) {
      toast(errText(e));
    }
  }, [toast, present, slideIndex, t]);

  // ---------- Keyboard ----------

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (modal || menu) return;
      if (isTyping(e.target)) return;
      const mod = e.ctrlKey || e.metaKey;
      const k = e.key;
      if (mod && !e.shiftKey && (k === "z" || k === "Z")) {
        e.preventDefault();
        undo();
      } else if (mod && ((e.shiftKey && (k === "z" || k === "Z")) || k === "y" || k === "Y")) {
        e.preventDefault();
        redo();
      } else if ((k === "F5" && !mod) || (mod && k === "Enter")) {
        e.preventDefault();
        present(e.shiftKey || k === "F5" ? (k === "F5" && !e.shiftKey ? 0 : slideIndex) : slideIndex);
      } else if (readOnly) {
        if (k === "PageDown" || k === "ArrowDown") deck && slide && goto(deck.slides[Math.min(deck.slides.length - 1, slideIndex + 1)].id);
        else if (k === "PageUp" || k === "ArrowUp") deck && slide && goto(deck.slides[Math.max(0, slideIndex - 1)].id);
      } else if (mod && (k === "m" || k === "M")) {
        e.preventDefault();
        addSlide();
      } else if (mod && (k === "d" || k === "D")) {
        e.preventDefault();
        if (selection.length && slide && store) {
          const ids = new Set(selection.flatMap((s) => groupOf(slide, s)));
          const els = freshElements(slide.elements.filter((x) => ids.has(x.id)), 16, 16, store.maxZ(slide.id));
          store.addElements(slide.id, els);
          setSelection(els.map((x) => x.id));
        } else duplicateSlides(slideTargets);
      } else if (mod && (k === "a" || k === "A") && focusArea === "canvas" && slide) {
        e.preventDefault();
        setSelection(slide.elements.filter((x) => !x.locked).map((x) => x.id));
      } else if (mod && (k === "g" || k === "G")) {
        e.preventDefault();
        if (e.shiftKey) ungroup();
        else group();
      } else if (k === "Delete" || k === "Backspace") {
        e.preventDefault();
        if (selection.length) deleteElements();
        else if (focusArea === "strip") deleteSlides(slideTargets);
      } else if (k === "Escape") {
        if (selection.length) setSelection([]);
        else setPanel(null);
      } else if (k === "Enter" && selection.length === 1 && slide) {
        const el = slide.elements.find((x) => x.id === selection[0]);
        if (el && (el.type === "text" || el.type === "shape") && !el.locked) {
          e.preventDefault();
          setEditing(el.id, true);
        }
      } else if (k.startsWith("Arrow") && selection.length) {
        e.preventDefault();
        const d = e.shiftKey ? 10 : 1;
        nudge(k === "ArrowLeft" ? -d : k === "ArrowRight" ? d : 0, k === "ArrowUp" ? -d : k === "ArrowDown" ? d : 0);
      } else if ((k === "PageDown" || (focusArea === "strip" && k === "ArrowDown")) && deck) {
        e.preventDefault();
        goto(deck.slides[Math.min(deck.slides.length - 1, slideIndex + 1)].id);
      } else if ((k === "PageUp" || (focusArea === "strip" && k === "ArrowUp")) && deck) {
        e.preventDefault();
        goto(deck.slides[Math.max(0, slideIndex - 1)].id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  // ---------- Comments ----------

  const comments: CommentAnchorAdapter = useMemo(
    () => ({
      capture: () => {
        if (!slide || !deck) return null;
        const el = selectedEls[0];
        const quote = el && (el.type === "text" || el.type === "shape") ? plainText(el.text).trim().slice(0, 200) : "";
        return { anchor: JSON.stringify({ slide: slide.id, el: el?.id ?? null }), quote: quote || t("comment.slide", { n: slideIndex + 1 }) };
      },
      exists: (a) => {
        try {
          const { slide: sid } = JSON.parse(a) as { slide: string };
          return !!store && store.slideIndex(sid) >= 0;
        } catch {
          return false;
        }
      },
      focus: (a) => {
        try {
          const { slide: sid, el } = JSON.parse(a) as { slide: string; el: string | null };
          if (!store || store.slideIndex(sid) < 0) return;
          goto(sid);
          if (el) setTimeout(() => setSelection([el]));
        } catch {
          /* invalid anchor */
        }
      },
    }),
    [slide, deck, selectedEls, slideIndex, store, goto, setSelection, t],
  );

  // ---------- Menus ----------

  const exportApp = useCallback((): SlidesExportApp => ({ deckId: id, deck: deck ?? docToDeck(store!.doc), currentSlide: slide?.id ?? null }), [id, deck, store, slide]);
  const print = useCallback(() => {
    if (!deck) return;
    void import("../io/render").then((m) => m.printDeck(deck, (src) => assetUrl(id, src), document.title.replace(/ · [^·]* · RustMail$/, "") || ts("export.fileName")));
  }, [deck, id]);

  const shapeItems: MenuEntry[] = SHAPES.map((s) => ({ label: ts(s.nameKey), onClick: () => insertShape(s.id) }));
  const tableItems: MenuEntry[] = [
    [2, 2],
    [3, 3],
    [4, 3],
    [4, 4],
    [5, 3],
    [6, 4],
  ].map(([r, c]) => ({ label: t("insert.table", { cols: c, rows: r }), onClick: () => insertTable(r, c) }));
  const chartItems: MenuEntry[] = [
    { label: t("chart.bar"), onClick: () => insertChart("bar") },
    { label: t("chart.line"), onClick: () => insertChart("line") },
    { label: t("chart.pie"), onClick: () => insertChart("pie") },
  ];
  const imageItems: MenuEntry[] = [
    { label: t("image.upload"), onClick: () => openFile({ kind: "insert" }) },
    { label: t("image.fromDrive"), onClick: () => setPicker("insert") },
  ];
  const sectionLabel = slide?.section ? t("section.rename") : t("section.start");

  const slideMenu = (sid: string): MenuEntry[] => {
    const s = deck?.slides.find((x) => x.id === sid);
    const ids = selectedSlides.includes(sid) ? selectedSlides : [sid];
    const i = deck ? deck.slides.findIndex((x) => x.id === sid) : 0;
    return [
      { label: t("cmd.newSlide"), shortcut: "Ctrl+M", onClick: () => addSlide(), disabled: readOnly },
      { label: t("cmd.duplicate"), shortcut: "Ctrl+D", onClick: () => duplicateSlides(ids), disabled: readOnly },
      { label: t("action.copy"), onClick: () => (setFocusArea("strip"), copy(false)) },
      { label: t("cmd.paste"), onClick: () => void pasteFromMenu(), disabled: readOnly },
      { label: t("action.delete"), onClick: () => deleteSlides(ids), disabled: readOnly, danger: true },
      "sep",
      { label: s?.skipped ? t("cmd.unskip") : t("cmd.skip"), onClick: () => store?.transact(() => ids.forEach((x) => store.setSlide(x, { skipped: s?.skipped ? undefined : true }))), disabled: readOnly },
      { label: s?.section ? t("section.rename") : t("section.start"), onClick: () => renameSection(sid), disabled: readOnly },
      { label: t("cmd.moveUp"), onClick: () => store?.moveSlides(ids, Math.max(0, i - 1)), disabled: readOnly || i === 0 },
      { label: t("cmd.moveDown"), onClick: () => store?.moveSlides(ids, Math.min((deck?.slides.length ?? 1) - 1, i + 1) + 1), disabled: readOnly || !deck || i >= deck.slides.length - 1 },
      { label: t("cmd.changeLayout"), submenu: LAYOUTS.map((l) => ({ label: ts(l.nameKey), onClick: () => store?.transact(() => ids.forEach((x) => store.applyLayout(x, l.id))) })), disabled: readOnly },
      "sep",
      { label: t("cmd.presentFromHere"), onClick: () => present(i) },
    ];
  };

  const elementMenu = (): MenuEntry[] => [
    { label: t("cmd.cut"), shortcut: "Ctrl+X", onClick: () => copy(true), disabled: readOnly },
    { label: t("action.copy"), shortcut: "Ctrl+C", onClick: () => copy(false) },
    { label: t("cmd.paste"), shortcut: "Ctrl+V", onClick: () => void pasteFromMenu(), disabled: readOnly },
    { label: t("action.delete"), shortcut: t("kbd.delete"), onClick: deleteElements, disabled: readOnly, danger: true },
    "sep",
    { label: t("cmd.bringToFront"), onClick: () => doReorder("front"), disabled: readOnly },
    { label: t("cmd.bringForward"), onClick: () => doReorder("forward"), disabled: readOnly },
    { label: t("cmd.sendBackward"), onClick: () => doReorder("backward"), disabled: readOnly },
    { label: t("cmd.sendToBack"), onClick: () => doReorder("back"), disabled: readOnly },
    "sep",
    { label: t("cmd.group"), shortcut: "Ctrl+G", onClick: group, disabled: readOnly || selection.length < 2 },
    { label: t("cmd.ungroup"), shortcut: t("kbd.ungroup"), onClick: ungroup, disabled: readOnly || !selectedEls.some((e) => e.group) },
    { label: selectedEls.every((e) => e.locked) ? t("cmd.unlock") : t("cmd.lock"), onClick: toggleLock, disabled: readOnly },
    "sep",
    { label: t("cmd.comment"), shortcut: "Ctrl+Alt+M", onClick: () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "m", ctrlKey: true, altKey: true, bubbles: true })) },
    { label: t("menu.format"), onClick: () => setPanel("format") },
  ];

  const toShell = (items: MenuEntry[]): ShellEntry[] => items.map((it) => (it === "sep" ? "sep" : { label: it.label, shortcut: it.shortcut, onClick: it.onClick, disabled: it.disabled, checked: it.checked, submenu: it.submenu ? toShell(it.submenu) : undefined }));

  const menus: MenuDef[] = [
    {
      id: "edit",
      label: t("menu.edit"),
      items: toShell([
        { label: t("cmd.undo"), shortcut: "Ctrl+Z", onClick: undo, disabled: readOnly },
        { label: t("cmd.redo"), shortcut: "Ctrl+Y", onClick: redo, disabled: readOnly },
        "sep",
        { label: t("cmd.cut"), shortcut: "Ctrl+X", onClick: () => copy(true), disabled: readOnly || !selection.length },
        { label: t("action.copy"), shortcut: "Ctrl+C", onClick: () => copy(false), disabled: !selection.length },
        { label: t("cmd.paste"), shortcut: "Ctrl+V", onClick: () => void pasteFromMenu(), disabled: readOnly },
        { label: t("cmd.duplicate"), shortcut: "Ctrl+D", onClick: () => duplicateSlides(slideTargets), disabled: readOnly },
        { label: t("action.delete"), shortcut: t("kbd.delete"), onClick: () => (selection.length ? deleteElements() : deleteSlides(slideTargets)), disabled: readOnly },
        "sep",
        { label: t("cmd.selectAll"), shortcut: "Ctrl+A", onClick: () => slide && setSelection(slide.elements.filter((x) => !x.locked).map((x) => x.id)) },
      ]),
    },
    {
      id: "view",
      label: t("menu.view"),
      items: toShell([
        { label: t("cmd.present"), shortcut: t("kbd.present"), onClick: () => present(slideIndex) },
        { label: t("cmd.presentFromStart"), shortcut: "F5", onClick: () => present(0) },
        { label: ts("present.presenterView"), onClick: () => present(slideIndex, true) },
        "sep",
        { label: t("cmd.fitWindow"), checked: zoom === "fit", onClick: () => setZoom("fit") },
        ...ZOOMS.map((z) => ({ label: t("tb.zoomPct", { n: Math.round(z * 100) }), checked: zoom === z, onClick: () => setZoom(z) })),
        "sep",
        { label: t("cmd.grid"), checked: grid, onClick: () => setGrid((g) => !g) },
        { label: t("cmd.rulers"), checked: rulers, onClick: () => setRulers((r) => !r) },
        { label: t("cmd.speakerNotes"), checked: notesOpen, onClick: () => setNotesOpen((n) => !n) },
        { label: t("cmd.filmstrip"), checked: stripOpen, onClick: () => setStripOpen((s) => !s) },
        { label: t("cmd.formatPanel"), checked: panel === "format", onClick: () => setPanel(panel === "format" ? null : "format") },
      ]),
    },
    {
      id: "insert",
      label: t("menu.insert"),
      items: toShell([
        { label: t("el.textBox"), onClick: insertText, disabled: readOnly },
        { label: t("el.image"), submenu: imageItems, disabled: readOnly },
        { label: t("el.shape"), submenu: shapeItems, disabled: readOnly },
        { label: t("el.table"), submenu: tableItems, disabled: readOnly },
        { label: t("el.chart"), submenu: chartItems, disabled: readOnly },
        { label: t("el.video"), onClick: insertVideo, disabled: readOnly },
        "sep",
        { label: t("cmd.newSlide"), shortcut: "Ctrl+M", onClick: () => addSlide(), disabled: readOnly },
        { label: t("cmd.slideWithLayout"), onClick: () => setLayoutPick("new"), disabled: readOnly },
      ]),
    },
    {
      id: "slide",
      label: t("menu.slide"),
      items: toShell([
        { label: t("cmd.newSlide"), shortcut: "Ctrl+M", onClick: () => addSlide(), disabled: readOnly },
        { label: t("cmd.duplicateSlide"), onClick: () => duplicateSlides(slideTargets), disabled: readOnly },
        { label: t("cmd.deleteSlide"), onClick: () => deleteSlides(slideTargets), disabled: readOnly },
        { label: slide?.skipped ? t("cmd.unskip") : t("cmd.skip"), onClick: () => slide && store?.setSlide(slide.id, { skipped: slide.skipped ? undefined : true }), disabled: readOnly },
        "sep",
        { label: t("cmd.changeLayoutDots"), onClick: () => setLayoutPick("change"), disabled: readOnly },
        { label: t("cmd.changeThemeDots"), onClick: () => setPanel("theme"), disabled: readOnly },
        { label: t("cmd.bgTransitionDots"), onClick: () => (setSelection([]), setPanel("format")), disabled: readOnly },
        { label: sectionLabel, onClick: () => slide && renameSection(slide.id), disabled: readOnly },
        "sep",
        { label: t("cmd.size169"), checked: deck?.size === "16:9", onClick: () => store?.setSize("16:9"), disabled: readOnly },
        { label: t("cmd.size43"), checked: deck?.size === "4:3", onClick: () => store?.setSize("4:3"), disabled: readOnly },
      ]),
    },
    {
      id: "arrange",
      label: t("menu.arrange"),
      items: toShell([
        { label: t("cmd.align"), disabled: readOnly || !selection.length, submenu: [
          { label: t("cmd.alignLeft"), onClick: () => doAlign("left") },
          { label: t("cmd.alignCenter"), onClick: () => doAlign("hcenter") },
          { label: t("cmd.alignRight"), onClick: () => doAlign("right") },
          "sep",
          { label: t("cmd.top"), onClick: () => doAlign("top") },
          { label: t("cmd.middle"), onClick: () => doAlign("vcenter") },
          { label: t("cmd.bottom"), onClick: () => doAlign("bottom") },
        ] },
        { label: t("cmd.distribute"), disabled: readOnly || selection.length < 3, submenu: [
          { label: t("cmd.horizontally"), onClick: () => doDistribute("h") },
          { label: t("cmd.vertically"), onClick: () => doDistribute("v") },
        ] },
        { label: t("cmd.order"), disabled: readOnly || !selection.length, submenu: [
          { label: t("cmd.bringToFront"), onClick: () => doReorder("front") },
          { label: t("cmd.bringForward"), onClick: () => doReorder("forward") },
          { label: t("cmd.sendBackward"), onClick: () => doReorder("backward") },
          { label: t("cmd.sendToBack"), onClick: () => doReorder("back") },
        ] },
        "sep",
        { label: t("cmd.group"), shortcut: "Ctrl+G", onClick: group, disabled: readOnly || selection.length < 2 },
        { label: t("cmd.ungroup"), shortcut: t("kbd.ungroup"), onClick: ungroup, disabled: readOnly || !selectedEls.some((e) => e.group) },
        { label: selectedEls.length && selectedEls.every((e) => e.locked) ? t("cmd.unlock") : t("cmd.lock"), onClick: toggleLock, disabled: readOnly || !selection.length },
      ]),
    },
    {
      id: "format",
      label: t("menu.format"),
      items: toShell([
        { label: t("cmd.bold"), shortcut: "Ctrl+B", checked: !!shownAttrs.b, onClick: () => toggle("b"), disabled: readOnly || (!editing && !textTargets.length) },
        { label: t("cmd.italic"), shortcut: "Ctrl+I", checked: !!shownAttrs.i, onClick: () => toggle("i"), disabled: readOnly || (!editing && !textTargets.length) },
        { label: t("cmd.underline"), shortcut: "Ctrl+U", checked: !!shownAttrs.u, onClick: () => toggle("u"), disabled: readOnly || (!editing && !textTargets.length) },
        { label: t("cmd.clearFormat"), onClick: () => format({ b: undefined, i: undefined, u: undefined, s: undefined, color: undefined, size: undefined, font: undefined, bg: undefined } as TextAttrs), disabled: readOnly || (!editing && !textTargets.length) },
        "sep",
        { label: t("cmd.formatOptions"), onClick: () => setPanel("format") },
        { label: t("cmd.theme"), onClick: () => setPanel("theme"), disabled: readOnly },
      ]),
    },
    ...(aiOn
      ? [
          {
            id: "tools",
            label: t("menu.tools"),
            items: toShell([
              { label: t("cmd.aiCreate"), onClick: () => setPanel("ai"), disabled: readOnly },
              { label: t("cmd.aiImprove"), onClick: () => setPanel("ai"), disabled: readOnly },
              { label: t("cmd.aiNotes"), onClick: () => setPanel("ai"), disabled: readOnly },
            ]),
          },
        ]
      : []),
  ];

  const fileExtra: ShellEntry[] = [
    { label: t("cmd.presentInMeeting"), icon: <MonitorPlay size={16} />, onClick: () => void presentInMeeting() },
  ];

  // ---------- Toolbar ----------

  const textMode = !!editing || textTargets.length > 0;
  const currentFont = FONT_CHOICES.find((f) => f.value === shownAttrs.font);
  const tb = (label: string, icon: ReactNode, onClick: () => void, opts: { on?: boolean; disabled?: boolean } = {}) => (
    <button type="button" className={`sl-tb-btn${opts.on ? " on" : ""}`} aria-label={label} title={label} aria-pressed={opts.on} disabled={opts.disabled ?? readOnly} onMouseDown={(e) => e.preventDefault()} onClick={onClick}>
      {icon}
    </button>
  );
  const toolbar = deck && slide && (
    <div className="sl-toolbar" role="toolbar" aria-label={t("tb.label")}>
      {tb(t("tb.undo"), <Undo2 size={18} />, undo)}
      {tb(t("tb.redo"), <Redo2 size={18} />, redo)}
      <span className="sl-tb-sep" />
      <div className="sl-tb-split">
        {tb(t("tb.newSlide"), <Plus size={18} />, () => addSlide())}
        <button type="button" className="sl-tb-btn narrow" aria-label={t("tb.newSlideLayout")} title={t("tb.chooseLayout")} disabled={readOnly} onClick={() => setLayoutPick("new")}>
          <ChevronDown size={14} />
        </button>
      </div>
      <MenuButton className="sl-tb-btn" title={t("tb.zoom")} label={zoom === "fit" ? t("tb.fit") : t("tb.zoomPct", { n: Math.round(zoom * 100) })} items={[{ label: t("tb.fit"), onClick: () => setZoom("fit") }, ...ZOOMS.map((z) => ({ label: t("tb.zoomPct", { n: Math.round(z * 100) }), onClick: () => setZoom(z) }))]} />
      <span className="sl-tb-sep" />
      {tb(t("el.textBox"), <Type size={18} />, insertText)}
      <MenuButton title={t("el.image")} icon={<ImageIcon size={18} />} items={imageItems} disabled={readOnly} />
      <MenuButton title={t("el.shape")} icon={<Shapes size={18} />} items={shapeItems} disabled={readOnly} />
      {tb(ts("shape.line"), <Minus size={18} />, () => insertShape("line"))}
      <MenuButton title={t("el.table")} icon={<TableIcon size={18} />} items={tableItems} disabled={readOnly} />
      <MenuButton title={t("el.chart")} icon={<BarChart3 size={18} />} items={chartItems} disabled={readOnly} />
      {tb(t("el.video"), <Video size={18} />, insertVideo)}
      <span className="sl-tb-sep" />
      {textMode ? (
        <>
          <MenuButton
            className="sl-tb-btn sl-tb-font"
            title={t("tb.font")}
            label={currentFont ? ts(currentFont.labelKey) : t("tb.themeFont")}
            disabled={readOnly}
            items={[{ label: t("tb.themeFont"), onClick: () => format({ font: undefined }) }, ...FONT_CHOICES.map((f) => ({ label: ts(f.labelKey), checked: shownAttrs.font === f.value, onClick: () => format({ font: f.value }) }))]}
          />
          <div className="sl-tb-size">
            {tb(t("tb.smaller"), <Minus size={14} />, () => setFontSize(fontSize - (fontSize > 20 ? 4 : 2)))}
            <input
              type="number"
              aria-label={t("tb.fontSize")}
              value={Math.round(fontSize)}
              min={6}
              max={200}
              disabled={readOnly}
              onMouseDown={(e) => editing && e.stopPropagation()}
              onChange={(e) => Number(e.target.value) && setFontSize(Number(e.target.value))}
            />
            {tb(t("tb.larger"), <Plus size={14} />, () => setFontSize(fontSize + (fontSize >= 20 ? 4 : 2)))}
          </div>
          {tb(t("tb.bold"), <Bold size={18} />, () => toggle("b"), { on: !!shownAttrs.b })}
          {tb(t("tb.italic"), <Italic size={18} />, () => toggle("i"), { on: !!shownAttrs.i })}
          {tb(t("tb.underline"), <Underline size={18} />, () => toggle("u"), { on: !!shownAttrs.u })}
          {deck && <ColorPicker label={t("tb.textColor")} icon={<Type size={16} />} value={shownAttrs.color ?? null} theme={deck.theme} onChange={(c) => format({ color: c ?? undefined })} />}
          <MenuButton
            title={t("tb.alignment")}
            icon={shownAttrs.align === "center" ? <AlignCenter size={18} /> : shownAttrs.align === "right" ? <AlignRight size={18} /> : shownAttrs.align === "justify" ? <AlignJustify size={18} /> : <AlignLeft size={18} />}
            disabled={readOnly}
            items={[
              { label: t("tb.left"), icon: <AlignLeft size={16} />, onClick: () => format({ align: undefined }) },
              { label: t("tb.center"), icon: <AlignCenter size={16} />, onClick: () => format({ align: "center" }) },
              { label: t("tb.right"), icon: <AlignRight size={16} />, onClick: () => format({ align: "right" }) },
              { label: t("tb.justify"), icon: <AlignJustify size={16} />, onClick: () => format({ align: "justify" }) },
            ]}
          />
          {tb(t("tb.bullets"), <List size={18} />, () => format({ list: shownAttrs.list === "bullet" ? undefined : "bullet" }), { on: shownAttrs.list === "bullet" })}
          {tb(t("tb.numbering"), <ListOrdered size={18} />, () => format({ list: shownAttrs.list === "ordered" ? undefined : "ordered" }), { on: shownAttrs.list === "ordered" })}
          <MenuButton
            title={t("tb.lineSpacing")}
            label={`${shownAttrs.spacing ?? 1}`}
            disabled={readOnly}
            items={[1, 1.15, 1.5, 2].map((v) => ({ label: `${v}`, checked: (shownAttrs.spacing ?? 1) === v, onClick: () => format({ spacing: v === 1 ? undefined : v }) }))}
          />
        </>
      ) : (
        <>
          <button type="button" className="sl-tb-btn" disabled={readOnly} onClick={() => (setSelection([]), setPanel("format"))}>
            <Palette size={18} />
            <span className="sl-tb-label">{t("tb.background")}</span>
          </button>
          <button type="button" className="sl-tb-btn" disabled={readOnly} onClick={() => setLayoutPick("change")}>
            <LayoutTemplate size={18} />
            <span className="sl-tb-label">{t("tb.layout")}</span>
          </button>
          <button type="button" className={`sl-tb-btn${panel === "theme" ? " on" : ""}`} disabled={readOnly} onClick={() => setPanel(panel === "theme" ? null : "theme")}>
            <span className="sl-tb-label">{t("tb.theme")}</span>
          </button>
          <button type="button" className="sl-tb-btn" disabled={readOnly} onClick={() => (setSelection([]), setPanel("format"))}>
            <span className="sl-tb-label">{t("tb.transition")}</span>
          </button>
        </>
      )}
      <span className="sl-tb-grow" />
      {tb(t("cmd.formatPanel"), <PanelRight size={18} />, () => setPanel(panel === "format" ? null : "format"), { on: panel === "format", disabled: false })}
    </div>
  );

  const headerExtra = (
    <div className="sl-head-actions">
      {aiOn && canEdit && (
        <button type="button" className={`icon-btn${panel === "ai" ? " active" : ""}`} aria-label={t("head.aiHelp")} title={t("head.aiHelp")} onClick={() => setPanel(panel === "ai" ? null : "ai")}>
          <AiIcon size={20} />
        </button>
      )}
      <div className="sl-present-split">
        <button type="button" className="btn outline sl-present-btn" onClick={() => present(slideIndex)} disabled={!deck}>
          <Play size={16} /> {!mobile && t("cmd.present")}
        </button>
        <MenuButton
          className="btn outline sl-present-more"
          title={t("head.moreOptions")}
          disabled={!deck}
          items={[
            { label: t("cmd.presentFromStart"), shortcut: "F5", onClick: () => present(0) },
            { label: t("cmd.presentFromCurrent"), shortcut: t("kbd.present"), onClick: () => present(slideIndex) },
            { label: ts("present.presenterView"), onClick: () => present(slideIndex, true) },
            "sep",
            { label: t("cmd.presentInMeeting"), icon: <MonitorPlay size={16} />, onClick: () => void presentInMeeting() },
          ]}
        />
      </div>
    </div>
  );

  const resolver = useCallback((src: string) => assetUrl(id, src), [id]);

  const leftPanel =
    deck && slide && stripOpen ? (
      <div className={`sl-strip-wrap${mobile ? " horizontal" : ""}`} onPointerDown={() => setFocusArea("strip")}>
        <AssetContext.Provider value={resolver}>
          <Filmstrip
            deck={deck}
            current={slide.id}
            selected={slideTargets}
            readOnly={readOnly}
            horizontal={mobile}
            peers={peers}
            onSelect={(sid, m) => {
              setFocusArea("strip");
              if (m.toggle) {
                const next = selectedSlides.includes(sid) ? selectedSlides.filter((x) => x !== sid) : [...selectedSlides, sid];
                setSelectedSlides(next.length ? next : [sid]);
                setCurrentId(sid);
                setSelection([]);
              } else if (m.shift && deck && slide) {
                const a = deck.slides.findIndex((s) => s.id === slide.id);
                const b = deck.slides.findIndex((s) => s.id === sid);
                setSelectedSlides(deck.slides.slice(Math.min(a, b), Math.max(a, b) + 1).map((s) => s.id));
              } else goto(sid);
            }}
            onMove={(ids, to) => store?.moveSlides(ids, to)}
            onContext={(e, sid) => {
              e.preventDefault();
              if (!slideTargets.includes(sid)) goto(sid);
              setMenu({ x: e.clientX, y: e.clientY, items: slideMenu(sid) });
            }}
            onAdd={() => addSlide()}
            onRenameSection={renameSection}
          />
        </AssetContext.Provider>
      </div>
    ) : null;

  const notesText = slide && store ? store.notes(slide.id) : null;

  return (
    <EditorShell
      kind="slides"
      itemId={id}
      provider={provider}
      state={state}
      menus={menus}
      fileExtra={fileExtra}
      exportApp={exportApp}
      onPrint={print}
      toolbar={toolbar}
      leftPanel={leftPanel}
      headerExtra={headerExtra}
      comments={comments}
      renderPreview={(doc: Y.Doc) => <VersionPreview doc={doc} id={id} />}
    >
      {!deck || !slide || !store ? (
        <div className="sl-loading" />
      ) : (
        <AssetContext.Provider value={resolver}>
          <div className="sl-main">
            <div className="sl-center">
              <div className="sl-stage-area" ref={stageRef} onPointerDown={() => setFocusArea("canvas")}>
                <Canvas
                  store={store}
                  deck={deck}
                  slide={slide}
                  selection={selection}
                  setSelection={setSelection}
                  editingId={editing?.id ?? null}
                  setEditing={(eid, all) => setEditing(eid, all)}
                  scale={scale}
                  grid={grid}
                  rulers={rulers}
                  readOnly={readOnly}
                  textRef={textRef}
                  onTextAttrs={setTextAttrs}
                  onImageRequest={(elId) => !readOnly && openFile({ kind: "replace", elId })}
                  onOpenFormat={() => setPanel("format")}
                  peers={peers.filter((p) => p.slideId === slide.id)}
                  onCursor={(c) => setAware({ cursor: c })}
                  onUndo={(r) => (r ? redo() : undo())}
                  onDropFiles={(files, at) => !readOnly && void handleFiles(files, at)}
                  onContextMenu={(e, elId) => {
                    e.preventDefault();
                    if (elId && !selection.includes(elId)) setSelection(groupOf(slide, elId));
                    setMenu({ x: e.clientX, y: e.clientY, items: elId ? elementMenu() : slideMenu(slide.id) });
                  }}
                />
              </div>
              {notesOpen && (
                <div className="sl-notes">
                  <NotesPane key={slide.id} ytext={notesText} readOnly={readOnly} height={mobile ? 72 : 96} />
                </div>
              )}
              <div className="sl-statusbar">
                <span>{ts("present.count", { n: slideIndex + 1, total: deck.slides.length })}</span>
                <button type="button" className="sl-link" onClick={() => setNotesOpen((n) => !n)}>
                  {notesOpen ? t("status.hideNotes") : t("cmd.speakerNotes")}
                </button>
              </div>
            </div>
            {panel === "format" && (
              <FormatPanel
                store={store}
                deck={deck}
                slide={slide}
                selected={selectedEls}
                onClose={() => setPanel(null)}
                onAlign={doAlign}
                onDistribute={doDistribute}
                onReorder={doReorder}
                onGroup={group}
                onUngroup={ungroup}
                onDelete={deleteElements}
                onPickImage={(bg) => {
                  if (bg) openFile({ kind: "background" });
                  else if (selectedEls[0]) openFile({ kind: "replace", elId: selectedEls[0].id });
                }}
                onApplyTransitionAll={() => store.setSlidesProp(deck.slides.map((s) => s.id), { transition: slide.transition ?? null })}
              />
            )}
            {panel === "theme" && <ThemePanel deck={deck} onPick={(t) => store.setTheme(t)} onClose={() => setPanel(null)} />}
            {panel === "ai" && aiOn && <AiPanel store={store} deck={deck} slide={slide} onClose={() => setPanel(null)} onGoto={goto} title={document.title.replace(/ · [^·]* · RustMail$/, "")} />}
          </div>
        </AssetContext.Provider>
      )}
      <input
        ref={fileRef}
        type="file"
        accept="image/*"
        multiple
        hidden
        onChange={(e) => {
          const files = Array.from(e.target.files ?? []);
          e.target.value = "";
          if (files.length) void handleFiles(files);
        }}
      />
      {picker && <DrivePicker title={picker === "background" ? t("picker.background") : t("picker.insert")} mode="files" confirmLabel={t("video.insert")} onClose={() => setPicker(null)} onPick={(_f, files) => pickFromDrive(files)} />}
      {layoutPick && deck && (
        <Modal title={layoutPick === "new" ? t("cmd.newSlide") : t("cmd.changeLayout")} onClose={() => setLayoutPick(null)} wide>
          <LayoutGrid
            size={deck.size}
            theme={deck.theme}
            current={layoutPick === "change" ? slide?.layout : undefined}
            onPick={(l) => {
              if (layoutPick === "new") addSlide(l);
              else store?.transact(() => slideTargets.forEach((x) => store.applyLayout(x, l)));
              setLayoutPick(null);
            }}
          />
        </Modal>
      )}
      {menu && <FloatingMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
      {modal}
    </EditorShell>
  );
}

/** Read-only view of an earlier version (history). */
function VersionPreview({ doc, id }: { doc: Y.Doc; id: string }) {
  const deck = useMemo(() => docToDeck(doc), [doc]);
  const resolver = useCallback((src: string) => assetUrl(id, src), [id]);
  return (
    <AssetContext.Provider value={resolver}>
      <div className="sl-version-preview">
        {deck.slides.map((s, i) => (
          <figure key={s.id}>
            <SlideView slide={s} theme={deck.theme} size={deck.size} width={480} mode="thumb" />
            <figcaption>{i + 1}</figcaption>
          </figure>
        ))}
      </div>
    </AssetContext.Provider>
  );
}
