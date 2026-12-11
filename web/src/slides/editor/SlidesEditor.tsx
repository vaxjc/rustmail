// Editor de Presentaciones: armazón común (EditorShell), tira de diapositivas, lienzo, panel de formato,
// notas del orador, menús, atajos de teclado, portapapeles, imágenes e IA.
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

/** Copia de elementos con ids nuevos, conservando los grupos entre ellos. */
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

  // Diapositiva inicial (?slide=N tras presentar) y avisos de la importación.
  useEffect(() => {
    if (!deck || currentId) return;
    const n = Number(sp.get("slide"));
    setCurrentId(deck.slides[Number.isFinite(n) && n > 0 ? Math.min(n, deck.slides.length - 1) : 0]?.id ?? null);
    try {
      const w = sessionStorage.getItem("rustmail-slides-import-warnings");
      if (w) {
        sessionStorage.removeItem("rustmail-slides-import-warnings");
        const list = JSON.parse(w) as string[];
        if (list.length) toast(`Importada con cambios: ${list.join(" ")}`);
      }
    } catch {
      /* nada */
    }
  }, [deck, currentId, sp, toast]);

  // Si la diapositiva actual desaparece (otra persona la borra), se elige la vecina.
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
  // Quita de la selección lo que otra persona haya borrado.
  useEffect(() => {
    if (!slide) return;
    const ids = new Set(slide.elements.map((e) => e.id));
    if (selection.some((s) => !ids.has(s))) setSelection(selection.filter((s) => ids.has(s)));
    if (editing && !ids.has(editing.id)) setEditing(null);
  }, [slide, selection, editing, setSelection, setEditing]);

  // Tamaño del área del lienzo (para «Ajustar»).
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

  // ---------- Imágenes ----------

  // Las imágenes importadas (data:) se suben a Drive para no inflar el documento.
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
          const r = await uploadImage(id, blob, `imagen-${n + 1}.${ext}`);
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
          /* se reintentará al volver a abrir */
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
        toast("Solo se pueden insertar imágenes");
        return;
      }
      const target = fileTarget.current;
      fileTarget.current = { kind: "insert" };
      for (const f of images) {
        try {
          toast(`Subiendo «${f.name}» a Drive…`);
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
    [store, slide, id, toast, placeImage],
  );

  const pickFromDrive = useCallback(
    async (files: Item[]) => {
      if (!store || !slide) return;
      const kind = picker;
      setPicker(null);
      for (const f of files) {
        if (!f.mime?.startsWith("image/")) {
          toast(`«${f.name}» no es una imagen`);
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
    [store, slide, id, picker, toast, placeImage],
  );

  const openFile = (target: typeof fileTarget.current) => {
    fileTarget.current = target;
    fileRef.current?.click();
  };

  // ---------- Acciones ----------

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
        toast("La presentación debe tener al menos una diapositiva");
        return;
      }
      const idx = deck.slides.findIndex((s) => ids.includes(s.id));
      store.deleteSlides(ids);
      const rest = deck.slides.filter((s) => !ids.includes(s.id));
      goto(rest[Math.min(idx, rest.length - 1)].id);
    },
    [store, deck, readOnly, toast, goto],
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
    for (let c = 0; c < cols; c++) cells[`0:${c}`] = `Columna ${c + 1}`;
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
          ? { labels: ["Norte", "Sur", "Este", "Oeste"], series: [{ name: "Ventas", values: [35, 25, 22, 18] }] }
          : { labels: ["T1", "T2", "T3", "T4"], series: [{ name: "Este año", values: [12, 18, 15, 22] }, { name: "Año anterior", values: [10, 13, 14, 16] }] },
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
        title="Insertar vídeo"
        onClose={() => setModal(null)}
        actions={
          <>
            <button type="button" className="btn text" onClick={() => setModal(null)}>
              Cancelar
            </button>
            <button
              type="button"
              className="btn primary"
              onClick={() => {
                const u = url.trim();
                if (!/^https?:\/\//i.test(u) && !u.startsWith("/")) {
                  toast("Escribe una dirección que empiece por https://");
                  return;
                }
                const el: VideoElement = { id: uid("e"), type: "video", url: u, x: SLIDE_W / 2 - 240, y: H / 2 - 135, w: 480, h: 270, rot: 0, z: 0 };
                insert(el);
                setModal(null);
              }}
            >
              Insertar
            </button>
          </>
        }
      >
        <label className="sl-field">
          <span>Enlace del vídeo (o de un vídeo de Drive)</span>
          <input type="url" autoFocus placeholder="https://…" onChange={(e) => (url = e.target.value)} />
        </label>
        <p className="sl-hint">En la presentación se muestra una tarjeta que abre el vídeo; los vídeos de Drive se reproducen en la diapositiva.</p>
      </Modal>,
    );
  };

  const renameSection = (sid: string) => {
    if (!store || !deck) return;
    const s = deck.slides.find((x) => x.id === sid);
    let name = s?.section ?? "";
    setModal(
      <Modal
        title={s?.section ? "Cambiar el nombre de la sección" : "Nueva sección"}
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
                Quitar sección
              </button>
            )}
            <button
              type="button"
              className="btn primary"
              onClick={() => {
                store.setSlide(sid, { section: name.trim() || "Sección sin título" });
                setModal(null);
              }}
            >
              Guardar
            </button>
          </>
        }
      >
        <label className="sl-field">
          <span>Nombre de la sección (empieza en esta diapositiva)</span>
          <input
            type="text"
            autoFocus
            defaultValue={name}
            onChange={(e) => (name = e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                store.setSlide(sid, { section: name.trim() || "Sección sin título" });
                setModal(null);
              }
            }}
          />
        </label>
      </Modal>,
    );
  };

  // ---------- Formato de texto ----------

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
      // Sin edición: cambia el tamaño base y quita los tamaños de los trozos.
      store.transact(() => {
        for (const e of textTargets) {
          store.updateElement(slide.id, e.id, { fontSize: v } as Partial<SlideElement>);
          const t = store.text(slide.id, e.id);
          if (t) applyFormat(t, 0, t.length, { size: undefined });
        }
      });
    } else format({ size: v });
  };

  // ---------- Portapapeles ----------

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
        /* sin almacenamiento */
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
        // Imágenes de otra presentación: se registran también en esta.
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

  // ---------- Presentar ----------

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
      const r = await api.createRoom(`Presentación: ${document.title.replace(/ · [^·]* · RustMail$/, "")}`.slice(0, 120), false);
      window.open(`/meet/${encodeURIComponent(r.room.code)}`, "_blank", "noopener");
      toast("Reunión creada: comparte tu pantalla en la reunión y presenta desde aquí");
      present(slideIndex);
    } catch (e) {
      toast(errText(e));
    }
  }, [toast, present, slideIndex]);

  // ---------- Teclado ----------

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

  // ---------- Comentarios ----------

  const comments: CommentAnchorAdapter = useMemo(
    () => ({
      capture: () => {
        if (!slide || !deck) return null;
        const el = selectedEls[0];
        const quote = el && (el.type === "text" || el.type === "shape") ? plainText(el.text).trim().slice(0, 200) : "";
        return { anchor: JSON.stringify({ slide: slide.id, el: el?.id ?? null }), quote: quote || `Diapositiva ${slideIndex + 1}` };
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
          /* ancla no válida */
        }
      },
    }),
    [slide, deck, selectedEls, slideIndex, store, goto, setSelection],
  );

  // ---------- Menús ----------

  const exportApp = useCallback((): SlidesExportApp => ({ deckId: id, deck: deck ?? docToDeck(store!.doc), currentSlide: slide?.id ?? null }), [id, deck, store, slide]);
  const print = useCallback(() => {
    if (!deck) return;
    void import("../io/render").then((m) => m.printDeck(deck, (src) => assetUrl(id, src), document.title.replace(/ · [^·]* · RustMail$/, "") || "Presentación"));
  }, [deck, id]);

  const shapeItems: MenuEntry[] = SHAPES.map((s) => ({ label: s.name, onClick: () => insertShape(s.id) }));
  const tableItems: MenuEntry[] = [
    [2, 2],
    [3, 3],
    [4, 3],
    [4, 4],
    [5, 3],
    [6, 4],
  ].map(([r, c]) => ({ label: `${c} columnas × ${r} filas`, onClick: () => insertTable(r, c) }));
  const chartItems: MenuEntry[] = [
    { label: "Barras", onClick: () => insertChart("bar") },
    { label: "Líneas", onClick: () => insertChart("line") },
    { label: "Circular", onClick: () => insertChart("pie") },
  ];
  const imageItems: MenuEntry[] = [
    { label: "Subir desde el equipo", onClick: () => openFile({ kind: "insert" }) },
    { label: "Desde Drive", onClick: () => setPicker("insert") },
  ];
  const sectionLabel = slide?.section ? "Cambiar el nombre de la sección" : "Empezar una sección aquí";

  const slideMenu = (sid: string): MenuEntry[] => {
    const s = deck?.slides.find((x) => x.id === sid);
    const ids = selectedSlides.includes(sid) ? selectedSlides : [sid];
    const i = deck ? deck.slides.findIndex((x) => x.id === sid) : 0;
    return [
      { label: "Nueva diapositiva", shortcut: "Ctrl+M", onClick: () => addSlide(), disabled: readOnly },
      { label: "Duplicar", shortcut: "Ctrl+D", onClick: () => duplicateSlides(ids), disabled: readOnly },
      { label: "Copiar", onClick: () => (setFocusArea("strip"), copy(false)) },
      { label: "Pegar", onClick: () => void pasteFromMenu(), disabled: readOnly },
      { label: "Eliminar", onClick: () => deleteSlides(ids), disabled: readOnly, danger: true },
      "sep",
      { label: s?.skipped ? "No saltar la diapositiva" : "Saltar la diapositiva", onClick: () => store?.transact(() => ids.forEach((x) => store.setSlide(x, { skipped: s?.skipped ? undefined : true }))), disabled: readOnly },
      { label: s?.section ? "Cambiar el nombre de la sección" : "Empezar una sección aquí", onClick: () => renameSection(sid), disabled: readOnly },
      { label: "Mover arriba", onClick: () => store?.moveSlides(ids, Math.max(0, i - 1)), disabled: readOnly || i === 0 },
      { label: "Mover abajo", onClick: () => store?.moveSlides(ids, Math.min((deck?.slides.length ?? 1) - 1, i + 1) + 1), disabled: readOnly || !deck || i >= deck.slides.length - 1 },
      { label: "Cambiar diseño", submenu: LAYOUTS.map((l) => ({ label: l.name, onClick: () => store?.transact(() => ids.forEach((x) => store.applyLayout(x, l.id))) })), disabled: readOnly },
      "sep",
      { label: "Presentar desde aquí", onClick: () => present(i) },
    ];
  };

  const elementMenu = (): MenuEntry[] => [
    { label: "Cortar", shortcut: "Ctrl+X", onClick: () => copy(true), disabled: readOnly },
    { label: "Copiar", shortcut: "Ctrl+C", onClick: () => copy(false) },
    { label: "Pegar", shortcut: "Ctrl+V", onClick: () => void pasteFromMenu(), disabled: readOnly },
    { label: "Eliminar", shortcut: "Supr", onClick: deleteElements, disabled: readOnly, danger: true },
    "sep",
    { label: "Traer al frente", onClick: () => doReorder("front"), disabled: readOnly },
    { label: "Traer hacia delante", onClick: () => doReorder("forward"), disabled: readOnly },
    { label: "Enviar hacia atrás", onClick: () => doReorder("backward"), disabled: readOnly },
    { label: "Enviar al fondo", onClick: () => doReorder("back"), disabled: readOnly },
    "sep",
    { label: "Agrupar", shortcut: "Ctrl+G", onClick: group, disabled: readOnly || selection.length < 2 },
    { label: "Desagrupar", shortcut: "Ctrl+Mayús+G", onClick: ungroup, disabled: readOnly || !selectedEls.some((e) => e.group) },
    { label: selectedEls.every((e) => e.locked) ? "Desbloquear" : "Bloquear", onClick: toggleLock, disabled: readOnly },
    "sep",
    { label: "Comentar", shortcut: "Ctrl+Alt+M", onClick: () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "m", ctrlKey: true, altKey: true, bubbles: true })) },
    { label: "Formato", onClick: () => setPanel("format") },
  ];

  const toShell = (items: MenuEntry[]): ShellEntry[] => items.map((it) => (it === "sep" ? "sep" : { label: it.label, shortcut: it.shortcut, onClick: it.onClick, disabled: it.disabled, checked: it.checked, submenu: it.submenu ? toShell(it.submenu) : undefined }));

  const menus: MenuDef[] = [
    {
      id: "edit",
      label: "Editar",
      items: toShell([
        { label: "Deshacer", shortcut: "Ctrl+Z", onClick: undo, disabled: readOnly },
        { label: "Rehacer", shortcut: "Ctrl+Y", onClick: redo, disabled: readOnly },
        "sep",
        { label: "Cortar", shortcut: "Ctrl+X", onClick: () => copy(true), disabled: readOnly || !selection.length },
        { label: "Copiar", shortcut: "Ctrl+C", onClick: () => copy(false), disabled: !selection.length },
        { label: "Pegar", shortcut: "Ctrl+V", onClick: () => void pasteFromMenu(), disabled: readOnly },
        { label: "Duplicar", shortcut: "Ctrl+D", onClick: () => duplicateSlides(slideTargets), disabled: readOnly },
        { label: "Eliminar", shortcut: "Supr", onClick: () => (selection.length ? deleteElements() : deleteSlides(slideTargets)), disabled: readOnly },
        "sep",
        { label: "Seleccionar todo", shortcut: "Ctrl+A", onClick: () => slide && setSelection(slide.elements.filter((x) => !x.locked).map((x) => x.id)) },
      ]),
    },
    {
      id: "view",
      label: "Ver",
      items: toShell([
        { label: "Presentar", shortcut: "Ctrl+Intro", onClick: () => present(slideIndex) },
        { label: "Presentar desde el principio", shortcut: "F5", onClick: () => present(0) },
        { label: "Vista del presentador", onClick: () => present(slideIndex, true) },
        "sep",
        { label: "Ajustar a la ventana", checked: zoom === "fit", onClick: () => setZoom("fit") },
        ...ZOOMS.map((z) => ({ label: `${Math.round(z * 100)} %`, checked: zoom === z, onClick: () => setZoom(z) })),
        "sep",
        { label: "Cuadrícula", checked: grid, onClick: () => setGrid((g) => !g) },
        { label: "Reglas", checked: rulers, onClick: () => setRulers((r) => !r) },
        { label: "Notas del orador", checked: notesOpen, onClick: () => setNotesOpen((n) => !n) },
        { label: "Tira de diapositivas", checked: stripOpen, onClick: () => setStripOpen((s) => !s) },
        { label: "Panel de formato", checked: panel === "format", onClick: () => setPanel(panel === "format" ? null : "format") },
      ]),
    },
    {
      id: "insert",
      label: "Insertar",
      items: toShell([
        { label: "Cuadro de texto", onClick: insertText, disabled: readOnly },
        { label: "Imagen", submenu: imageItems, disabled: readOnly },
        { label: "Forma", submenu: shapeItems, disabled: readOnly },
        { label: "Tabla", submenu: tableItems, disabled: readOnly },
        { label: "Gráfico", submenu: chartItems, disabled: readOnly },
        { label: "Vídeo", onClick: insertVideo, disabled: readOnly },
        "sep",
        { label: "Nueva diapositiva", shortcut: "Ctrl+M", onClick: () => addSlide(), disabled: readOnly },
        { label: "Diapositiva con diseño…", onClick: () => setLayoutPick("new"), disabled: readOnly },
      ]),
    },
    {
      id: "slide",
      label: "Diapositiva",
      items: toShell([
        { label: "Nueva diapositiva", shortcut: "Ctrl+M", onClick: () => addSlide(), disabled: readOnly },
        { label: "Duplicar diapositiva", onClick: () => duplicateSlides(slideTargets), disabled: readOnly },
        { label: "Eliminar diapositiva", onClick: () => deleteSlides(slideTargets), disabled: readOnly },
        { label: slide?.skipped ? "No saltar la diapositiva" : "Saltar la diapositiva", onClick: () => slide && store?.setSlide(slide.id, { skipped: slide.skipped ? undefined : true }), disabled: readOnly },
        "sep",
        { label: "Cambiar diseño…", onClick: () => setLayoutPick("change"), disabled: readOnly },
        { label: "Cambiar tema…", onClick: () => setPanel("theme"), disabled: readOnly },
        { label: "Fondo y transición…", onClick: () => (setSelection([]), setPanel("format")), disabled: readOnly },
        { label: sectionLabel, onClick: () => slide && renameSection(slide.id), disabled: readOnly },
        "sep",
        { label: "Tamaño 16:9", checked: deck?.size === "16:9", onClick: () => store?.setSize("16:9"), disabled: readOnly },
        { label: "Tamaño 4:3", checked: deck?.size === "4:3", onClick: () => store?.setSize("4:3"), disabled: readOnly },
      ]),
    },
    {
      id: "arrange",
      label: "Organizar",
      items: toShell([
        { label: "Alinear", disabled: readOnly || !selection.length, submenu: [
          { label: "A la izquierda", onClick: () => doAlign("left") },
          { label: "Al centro", onClick: () => doAlign("hcenter") },
          { label: "A la derecha", onClick: () => doAlign("right") },
          "sep",
          { label: "Arriba", onClick: () => doAlign("top") },
          { label: "En medio", onClick: () => doAlign("vcenter") },
          { label: "Abajo", onClick: () => doAlign("bottom") },
        ] },
        { label: "Distribuir", disabled: readOnly || selection.length < 3, submenu: [
          { label: "Horizontalmente", onClick: () => doDistribute("h") },
          { label: "Verticalmente", onClick: () => doDistribute("v") },
        ] },
        { label: "Orden", disabled: readOnly || !selection.length, submenu: [
          { label: "Traer al frente", onClick: () => doReorder("front") },
          { label: "Traer hacia delante", onClick: () => doReorder("forward") },
          { label: "Enviar hacia atrás", onClick: () => doReorder("backward") },
          { label: "Enviar al fondo", onClick: () => doReorder("back") },
        ] },
        "sep",
        { label: "Agrupar", shortcut: "Ctrl+G", onClick: group, disabled: readOnly || selection.length < 2 },
        { label: "Desagrupar", shortcut: "Ctrl+Mayús+G", onClick: ungroup, disabled: readOnly || !selectedEls.some((e) => e.group) },
        { label: selectedEls.length && selectedEls.every((e) => e.locked) ? "Desbloquear" : "Bloquear", onClick: toggleLock, disabled: readOnly || !selection.length },
      ]),
    },
    {
      id: "format",
      label: "Formato",
      items: toShell([
        { label: "Negrita", shortcut: "Ctrl+B", checked: !!shownAttrs.b, onClick: () => toggle("b"), disabled: readOnly || (!editing && !textTargets.length) },
        { label: "Cursiva", shortcut: "Ctrl+I", checked: !!shownAttrs.i, onClick: () => toggle("i"), disabled: readOnly || (!editing && !textTargets.length) },
        { label: "Subrayado", shortcut: "Ctrl+U", checked: !!shownAttrs.u, onClick: () => toggle("u"), disabled: readOnly || (!editing && !textTargets.length) },
        { label: "Quitar formato", onClick: () => format({ b: undefined, i: undefined, u: undefined, s: undefined, color: undefined, size: undefined, font: undefined, bg: undefined } as TextAttrs), disabled: readOnly || (!editing && !textTargets.length) },
        "sep",
        { label: "Opciones de formato", onClick: () => setPanel("format") },
        { label: "Tema", onClick: () => setPanel("theme"), disabled: readOnly },
      ]),
    },
    ...(aiOn
      ? [
          {
            id: "tools",
            label: "Herramientas",
            items: toShell([
              { label: "Crear presentación a partir de un tema o de un documento", onClick: () => setPanel("ai"), disabled: readOnly },
              { label: "Mejorar el texto de esta diapositiva", onClick: () => setPanel("ai"), disabled: readOnly },
              { label: "Generar notas del orador", onClick: () => setPanel("ai"), disabled: readOnly },
            ]),
          },
        ]
      : []),
  ];

  const fileExtra: ShellEntry[] = [
    { label: "Presentar en una reunión", icon: <MonitorPlay size={16} />, onClick: () => void presentInMeeting() },
  ];

  // ---------- Barra de herramientas ----------

  const textMode = !!editing || textTargets.length > 0;
  const tb = (label: string, icon: ReactNode, onClick: () => void, opts: { on?: boolean; disabled?: boolean } = {}) => (
    <button type="button" className={`sl-tb-btn${opts.on ? " on" : ""}`} aria-label={label} title={label} aria-pressed={opts.on} disabled={opts.disabled ?? readOnly} onMouseDown={(e) => e.preventDefault()} onClick={onClick}>
      {icon}
    </button>
  );
  const toolbar = deck && slide && (
    <div className="sl-toolbar" role="toolbar" aria-label="Herramientas de la presentación">
      {tb("Deshacer (Ctrl+Z)", <Undo2 size={18} />, undo)}
      {tb("Rehacer (Ctrl+Y)", <Redo2 size={18} />, redo)}
      <span className="sl-tb-sep" />
      <div className="sl-tb-split">
        {tb("Nueva diapositiva (Ctrl+M)", <Plus size={18} />, () => addSlide())}
        <button type="button" className="sl-tb-btn narrow" aria-label="Elegir diseño de la nueva diapositiva" title="Elegir diseño" disabled={readOnly} onClick={() => setLayoutPick("new")}>
          <ChevronDown size={14} />
        </button>
      </div>
      <MenuButton className="sl-tb-btn" title="Zoom" label={zoom === "fit" ? "Ajustar" : `${Math.round(zoom * 100)} %`} items={[{ label: "Ajustar", onClick: () => setZoom("fit") }, ...ZOOMS.map((z) => ({ label: `${Math.round(z * 100)} %`, onClick: () => setZoom(z) }))]} />
      <span className="sl-tb-sep" />
      {tb("Cuadro de texto", <Type size={18} />, insertText)}
      <MenuButton title="Imagen" icon={<ImageIcon size={18} />} items={imageItems} disabled={readOnly} />
      <MenuButton title="Forma" icon={<Shapes size={18} />} items={shapeItems} disabled={readOnly} />
      {tb("Línea", <Minus size={18} />, () => insertShape("line"))}
      <MenuButton title="Tabla" icon={<TableIcon size={18} />} items={tableItems} disabled={readOnly} />
      <MenuButton title="Gráfico" icon={<BarChart3 size={18} />} items={chartItems} disabled={readOnly} />
      {tb("Vídeo", <Video size={18} />, insertVideo)}
      <span className="sl-tb-sep" />
      {textMode ? (
        <>
          <MenuButton
            className="sl-tb-btn sl-tb-font"
            title="Fuente"
            label={FONT_CHOICES.find((f) => f.value === shownAttrs.font)?.label ?? "Fuente del tema"}
            disabled={readOnly}
            items={[{ label: "Fuente del tema", onClick: () => format({ font: undefined }) }, ...FONT_CHOICES.map((f) => ({ label: f.label, checked: shownAttrs.font === f.value, onClick: () => format({ font: f.value }) }))]}
          />
          <div className="sl-tb-size">
            {tb("Reducir tamaño", <Minus size={14} />, () => setFontSize(fontSize - (fontSize > 20 ? 4 : 2)))}
            <input
              type="number"
              aria-label="Tamaño de letra"
              value={Math.round(fontSize)}
              min={6}
              max={200}
              disabled={readOnly}
              onMouseDown={(e) => editing && e.stopPropagation()}
              onChange={(e) => Number(e.target.value) && setFontSize(Number(e.target.value))}
            />
            {tb("Aumentar tamaño", <Plus size={14} />, () => setFontSize(fontSize + (fontSize >= 20 ? 4 : 2)))}
          </div>
          {tb("Negrita (Ctrl+B)", <Bold size={18} />, () => toggle("b"), { on: !!shownAttrs.b })}
          {tb("Cursiva (Ctrl+I)", <Italic size={18} />, () => toggle("i"), { on: !!shownAttrs.i })}
          {tb("Subrayado (Ctrl+U)", <Underline size={18} />, () => toggle("u"), { on: !!shownAttrs.u })}
          {deck && <ColorPicker label="Color del texto" icon={<Type size={16} />} value={shownAttrs.color ?? null} theme={deck.theme} onChange={(c) => format({ color: c ?? undefined })} />}
          <MenuButton
            title="Alineación"
            icon={shownAttrs.align === "center" ? <AlignCenter size={18} /> : shownAttrs.align === "right" ? <AlignRight size={18} /> : shownAttrs.align === "justify" ? <AlignJustify size={18} /> : <AlignLeft size={18} />}
            disabled={readOnly}
            items={[
              { label: "Izquierda", icon: <AlignLeft size={16} />, onClick: () => format({ align: undefined }) },
              { label: "Centro", icon: <AlignCenter size={16} />, onClick: () => format({ align: "center" }) },
              { label: "Derecha", icon: <AlignRight size={16} />, onClick: () => format({ align: "right" }) },
              { label: "Justificado", icon: <AlignJustify size={16} />, onClick: () => format({ align: "justify" }) },
            ]}
          />
          {tb("Viñetas", <List size={18} />, () => format({ list: shownAttrs.list === "bullet" ? undefined : "bullet" }), { on: shownAttrs.list === "bullet" })}
          {tb("Numeración", <ListOrdered size={18} />, () => format({ list: shownAttrs.list === "ordered" ? undefined : "ordered" }), { on: shownAttrs.list === "ordered" })}
          <MenuButton
            title="Interlineado"
            label={`${shownAttrs.spacing ?? 1}`}
            disabled={readOnly}
            items={[1, 1.15, 1.5, 2].map((v) => ({ label: `${v}`, checked: (shownAttrs.spacing ?? 1) === v, onClick: () => format({ spacing: v === 1 ? undefined : v }) }))}
          />
        </>
      ) : (
        <>
          <button type="button" className="sl-tb-btn" disabled={readOnly} onClick={() => (setSelection([]), setPanel("format"))}>
            <Palette size={18} />
            <span className="sl-tb-label">Fondo</span>
          </button>
          <button type="button" className="sl-tb-btn" disabled={readOnly} onClick={() => setLayoutPick("change")}>
            <LayoutTemplate size={18} />
            <span className="sl-tb-label">Diseño</span>
          </button>
          <button type="button" className={`sl-tb-btn${panel === "theme" ? " on" : ""}`} disabled={readOnly} onClick={() => setPanel(panel === "theme" ? null : "theme")}>
            <span className="sl-tb-label">Tema</span>
          </button>
          <button type="button" className="sl-tb-btn" disabled={readOnly} onClick={() => (setSelection([]), setPanel("format"))}>
            <span className="sl-tb-label">Transición</span>
          </button>
        </>
      )}
      <span className="sl-tb-grow" />
      {tb("Panel de formato", <PanelRight size={18} />, () => setPanel(panel === "format" ? null : "format"), { on: panel === "format", disabled: false })}
    </div>
  );

  const headerExtra = (
    <div className="sl-head-actions">
      {aiOn && canEdit && (
        <button type="button" className={`icon-btn${panel === "ai" ? " active" : ""}`} aria-label="Ayuda de la IA" title="Ayuda de la IA" onClick={() => setPanel(panel === "ai" ? null : "ai")}>
          <AiIcon size={20} />
        </button>
      )}
      <div className="sl-present-split">
        <button type="button" className="btn outline sl-present-btn" onClick={() => present(slideIndex)} disabled={!deck}>
          <Play size={16} /> {!mobile && "Presentar"}
        </button>
        <MenuButton
          className="btn outline sl-present-more"
          title="Más opciones de presentación"
          disabled={!deck}
          items={[
            { label: "Presentar desde el principio", shortcut: "F5", onClick: () => present(0) },
            { label: "Presentar desde la diapositiva actual", shortcut: "Ctrl+Intro", onClick: () => present(slideIndex) },
            { label: "Vista del presentador", onClick: () => present(slideIndex, true) },
            "sep",
            { label: "Presentar en una reunión", icon: <MonitorPlay size={16} />, onClick: () => void presentInMeeting() },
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
                <span>
                  Diapositiva {slideIndex + 1} de {deck.slides.length}
                </span>
                <button type="button" className="sl-link" onClick={() => setNotesOpen((n) => !n)}>
                  {notesOpen ? "Ocultar notas" : "Notas del orador"}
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
      {picker && <DrivePicker title={picker === "background" ? "Elegir imagen de fondo" : "Insertar imagen desde Drive"} mode="files" confirmLabel="Insertar" onClose={() => setPicker(null)} onPick={(_f, files) => pickFromDrive(files)} />}
      {layoutPick && deck && (
        <Modal title={layoutPick === "new" ? "Nueva diapositiva" : "Cambiar diseño"} onClose={() => setLayoutPick(null)} wide>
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

/** Vista de solo lectura de una versión anterior (historial). */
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
