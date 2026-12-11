// Painting a slide (thumbnails, canvas, presenting, printing and PNG).
import { createContext, memo, useContext, type CSSProperties, type ReactNode } from "react";
import { Play } from "lucide-react";
import { useLocale } from "../../lib/i18n";
import { t } from "../i18n";
import { placeholderPrompt } from "../model/layouts";
import { paragraphs, isEmptyDelta } from "../model/richtext";
import { backgroundCss, resolveColor, resolveFont } from "../model/themes";
import { PT, SLIDE_W, slideHeight, type Delta, type PageSize, type ShapeElement, type Slide, type SlideElement, type TableElement, type TextStyle, type Theme } from "../model/types";
import { ChartSvg } from "./Chart";
import { shapePath, shapeTextInset } from "./shapes";
import { listMarkers, markerLeft, paraStyle, runStyle, textBoxStyle } from "./style";

/** Turns image references ("asset:ID") into servable URLs. */
export const AssetContext = createContext<(src: string) => string>((s) => s);
export const useAsset = () => useContext(AssetContext);

export type RenderMode = "thumb" | "edit" | "present" | "print";

export function RichText({ delta, base, theme }: { delta: Delta; base: TextStyle; theme: Theme }) {
  const ps = paragraphs(delta);
  const marks = listMarkers(ps);
  return (
    <>
      {ps.map((p, i) => (
        <div
          key={i}
          className="sl-p"
          data-marker={marks[i] || undefined}
          style={{ ...paraStyle(p.attrs, base), ["--sl-ml" as string]: `${markerLeft(p.attrs, base)}px` } as CSSProperties}
        >
          {p.runs.length ? (
            p.runs.map((r, j) =>
              r.attrs.link ? (
                <a key={j} href={r.attrs.link} target="_blank" rel="noopener noreferrer" style={{ ...runStyle(r.attrs, theme), color: r.attrs.color ? resolveColor(r.attrs.color, theme) : "inherit" }}>
                  {r.text}
                </a>
              ) : (
                <span key={j} style={runStyle(r.attrs, theme)}>
                  {r.text}
                </span>
              ),
            )
          ) : (
            <br />
          )}
        </div>
      ))}
    </>
  );
}

function TextBox({ el, theme, mode, children, style }: { el: SlideElement & TextStyle & { text: Delta }; theme: Theme; mode: RenderMode; children?: ReactNode; style?: CSSProperties }) {
  const empty = isEmptyDelta(el.text);
  const showPrompt = empty && mode === "edit" && el.placeholder && !children;
  const box = textBoxStyle(el, theme, el.placeholder);
  return (
    <div className="sl-text" style={{ ...box, ...style }}>
      {children ??
        (showPrompt ? (
          <div className="sl-p sl-prompt" style={{ textAlign: el.text[el.text.length - 1]?.attributes?.align ?? "left" }}>
            {placeholderPrompt(el.placeholder!)}
          </div>
        ) : (
          <RichText delta={el.text} base={el} theme={theme} />
        ))}
    </div>
  );
}

function Arrowhead({ id, color }: { id: string; color: string }) {
  return (
    <marker id={id} viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
      <path d="M0,0 L10,5 L0,10 z" fill={color} />
    </marker>
  );
}

function ShapeView({ el, theme, mode, editor }: { el: ShapeElement; theme: Theme; mode: RenderMode; editor?: ReactNode }) {
  const stroke = resolveColor(el.stroke, theme, "none");
  const fill = resolveColor(el.fill, theme, "none");
  const sw = el.stroke ? el.strokeWidth || 1 : 0;
  const dash = el.dash === "dash" ? `${sw * 4} ${sw * 2}` : el.dash === "dot" ? `${sw} ${sw * 1.5}` : undefined;
  if (el.shape === "line") {
    const x1 = el.flipH ? el.w : 0;
    const x2 = el.flipH ? 0 : el.w;
    const y1 = el.flipV ? el.h : 0;
    const y2 = el.flipV ? 0 : el.h;
    const mid = `sl-arrow-${el.id}`;
    return (
      <svg width={Math.max(el.w, 1)} height={Math.max(el.h, 1)} style={{ position: "absolute", inset: 0, overflow: "visible" }}>
        <defs>
          <Arrowhead id={mid} color={stroke} />
        </defs>
        <line x1={x1} y1={y1} x2={x2} y2={y2} stroke={stroke} strokeWidth={el.strokeWidth || 2} strokeDasharray={dash} strokeLinecap="round" markerStart={el.startArrow ? `url(#${mid})` : undefined} markerEnd={el.endArrow ? `url(#${mid})` : undefined} />
      </svg>
    );
  }
  const inset = shapeTextInset(el.shape, el.w, el.h);
  return (
    <>
      <svg width={el.w} height={el.h} style={{ position: "absolute", inset: 0, overflow: "visible" }}>
        <path d={shapePath(el.shape, el.w, el.h)} fill={fill} stroke={stroke} strokeWidth={sw} strokeDasharray={dash} strokeLinejoin="round" />
      </svg>
      <TextBox el={{ ...el, placeholder: null }} theme={theme} mode={mode} style={{ top: inset.top, left: inset.left, right: inset.right, bottom: inset.bottom, inset: undefined }}>
        {editor}
      </TextBox>
    </>
  );
}

export function TableView({ el, theme }: { el: TableElement; theme: Theme }) {
  const border = resolveColor(el.borderColor, theme, "#999");
  const head = resolveColor(el.headerFill, theme, theme.colors.accent1);
  const band = resolveColor("$surface", theme);
  return (
    <table className="sl-table" style={{ width: "100%", height: "100%", borderCollapse: "collapse", tableLayout: "fixed", fontSize: `${el.fontSize * PT}px`, fontFamily: resolveFont("body", theme), color: resolveColor("$text", theme) }}>
      <tbody>
        {Array.from({ length: el.rows }, (_, r) => (
          <tr key={r}>
            {Array.from({ length: el.cols }, (_, c) => {
              const isHead = el.header && r === 0;
              return (
                <td
                  key={c}
                  data-cell={`${r}:${c}`}
                  style={{
                    border: `1px solid ${border}`,
                    padding: "4px 8px",
                    background: isHead ? head : el.banded && r % 2 === 0 && r > 0 ? band : "transparent",
                    color: isHead ? "#fff" : undefined,
                    fontWeight: isHead ? 700 : 400,
                    verticalAlign: "middle",
                    overflow: "hidden",
                    overflowWrap: "break-word",
                    whiteSpace: "pre-wrap",
                  }}
                >
                  {el.cells[`${r}:${c}`] ?? ""}
                </td>
              );
            })}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** Video id and playback URL, if it's a known link. */
export function videoInfo(url: string): { label: string; href: string; file: boolean } {
  const u = url.trim();
  const yt = u.match(/(?:youtube\.com\/(?:watch\?v=|embed\/|shorts\/)|youtu\.be\/)([\w-]{6,})/);
  if (yt) return { label: "YouTube", href: `https://www.youtube.com/watch?v=${yt[1]}`, file: false };
  const vm = u.match(/vimeo\.com\/(\d+)/);
  if (vm) return { label: "Vimeo", href: `https://vimeo.com/${vm[1]}`, file: false };
  const file = /^\/api\//.test(u) || /\.(mp4|webm|ogg|mov)(\?|$)/i.test(u);
  return { label: file ? t("video.file") : t("video.link"), href: u, file };
}

function VideoView({ url, mode, theme }: { url: string; mode: RenderMode; theme: Theme }) {
  const info = videoInfo(url);
  if (info.file && mode === "present") return <video src={url} controls style={{ width: "100%", height: "100%", background: "#000" }} />;
  const content = (
    <>
      <span className="sl-video-play">
        <Play size={36} fill="currentColor" />
      </span>
      <span className="sl-video-label">{url ? info.label : t("video.add")}</span>
    </>
  );
  const style: CSSProperties = { background: "#111", color: "#fff", fontFamily: resolveFont("body", theme) };
  return mode === "present" && url ? (
    <a className="sl-video" href={info.href} target="_blank" rel="noopener noreferrer" style={style} onClick={(e) => e.stopPropagation()}>
      {content}
    </a>
  ) : (
    <div className="sl-video" style={style}>
      {content}
    </div>
  );
}

export type ElementOverride = { editor?: ReactNode; hidden?: boolean; className?: string; style?: CSSProperties };

export const ElementView = memo(function ElementView({ el, theme, mode, override }: { el: SlideElement; theme: Theme; mode: RenderMode; override?: ElementOverride }) {
  useLocale(); // placeholder prompts and video labels follow the language
  const asset = useAsset();
  const style: CSSProperties = {
    position: "absolute",
    left: el.x,
    top: el.y,
    width: Math.max(el.w, el.type === "shape" && el.shape === "line" ? 0 : 1),
    height: Math.max(el.h, el.type === "shape" && el.shape === "line" ? 0 : 1),
    transform: el.rot ? `rotate(${el.rot}deg)` : undefined,
    opacity: el.opacity ?? undefined,
    zIndex: el.z,
    visibility: override?.hidden ? "hidden" : undefined,
    ...override?.style,
  };
  let inner: ReactNode = null;
  switch (el.type) {
    case "text": {
      const fill = resolveColor(el.fill, theme, "transparent");
      const border = el.stroke ? `${el.strokeWidth || 1}px solid ${resolveColor(el.stroke, theme)}` : undefined;
      inner = (
        <>
          {(el.fill || el.stroke) && <div style={{ position: "absolute", inset: 0, background: fill, border, boxSizing: "border-box" }} />}
          <TextBox el={el} theme={theme} mode={mode}>
            {override?.editor}
          </TextBox>
        </>
      );
      break;
    }
    case "shape":
      inner = <ShapeView el={el} theme={theme} mode={mode} editor={override?.editor} />;
      break;
    case "image": {
      const src = el.src ? asset(el.src) : "";
      inner = src ? (
        <img
          src={src}
          alt={el.alt ?? ""}
          draggable={false}
          style={{
            width: "100%",
            height: "100%",
            objectFit: el.fit === "fill" ? "fill" : el.fit === "contain" ? "contain" : "cover",
            display: "block",
            borderRadius: el.radius ?? 0,
            border: el.stroke ? `${el.strokeWidth || 1}px solid ${resolveColor(el.stroke, theme)}` : undefined,
            boxSizing: "border-box",
          }}
        />
      ) : mode === "edit" ? (
        <div className="sl-img-ph" style={{ color: resolveColor("$muted", theme), borderColor: resolveColor("$muted", theme) }}>
          {placeholderPrompt("image")}
        </div>
      ) : null;
      break;
    }
    case "table":
      inner = <TableView el={el} theme={theme} />;
      break;
    case "chart":
      inner = <ChartSvg el={el} theme={theme} />;
      break;
    case "video":
      inner = <VideoView url={el.url} mode={mode} theme={theme} />;
      break;
  }
  return (
    <div className={`sl-el sl-el-${el.type}${override?.className ? ` ${override.className}` : ""}`} data-id={el.id} style={style}>
      {inner}
    </div>
  );
});

/** Theme decoration (accent bar under the title). */
function ThemeDecor({ slide, theme }: { slide: Slide; theme: Theme }) {
  if (!theme.accentBar) return null;
  const title = slide.elements.find((e) => e.placeholder === "title");
  if (!title || slide.layout === "title" || slide.layout === "blank") return null;
  return <div style={{ position: "absolute", left: title.x + 9.6, top: title.y + title.h + 4, width: 72, height: 5, borderRadius: 3, background: theme.colors.accent1, zIndex: 0 }} />;
}

export type SlideViewProps = {
  slide: Slide;
  theme: Theme;
  size: PageSize;
  /** Width in screen pixels (the slide is scaled). */
  width: number;
  mode: RenderMode;
  overrides?: Record<string, ElementOverride>;
  children?: ReactNode;
  className?: string;
};

/** Slide scaled to `width` px. Children are painted on top, in slide units. */
export const SlideView = memo(function SlideView({ slide, theme, size, width, mode, overrides, children, className }: SlideViewProps) {
  const H = slideHeight(size);
  const scale = width / SLIDE_W;
  const asset = useAsset();
  const bg = slide.background?.kind === "image" ? { ...slide.background, src: asset(slide.background.src) } : slide.background;
  const els = [...slide.elements].sort((a, b) => a.z - b.z);
  return (
    <div className={`sl-frame${className ? ` ${className}` : ""}`} style={{ width, height: H * scale }}>
      <div
        className="sl-slide"
        style={{ width: SLIDE_W, height: H, transform: `scale(${scale})`, background: backgroundCss(bg, theme), fontFamily: resolveFont("body", theme), color: theme.colors.text }}
      >
        <ThemeDecor slide={slide} theme={theme} />
        {els.map((el) => (
          <ElementView key={el.id} el={el} theme={theme} mode={mode} override={overrides?.[el.id]} />
        ))}
        {children}
      </div>
    </div>
  );
});
