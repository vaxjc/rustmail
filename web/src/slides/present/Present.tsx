// Presenting mode (full screen) and presenter view (second window), synced with
// BroadcastChannel. Keyboard, click and touch gestures; transitions, animations and laser pointer.
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import { ChevronLeft, ChevronRight, Minus, Pause, Play, Plus, RotateCcw, X } from "lucide-react";
import { Spinner } from "../../lib/ui";
import { assetUrl } from "../data/assets";
import { useDeck, useSlidesSession } from "../data/session";
import { SLIDE_W, slideHeight, type Deck, type Slide } from "../model/types";
import { AssetContext, SlideView, type ElementOverride } from "../render/SlideView";
import { firstVisibleFrom, next, prev, slideSteps, visibleSlides, type Pos } from "./steps";
import { formatTime } from "../../lib/i18n";
import { useT } from "../i18n";

type Msg = { t: "pos"; index: number; step: number } | { t: "hello" } | { t: "end" } | { t: "screen"; mode: Screen };
type Screen = "normal" | "black" | "white";

export function channelName(id: string) {
  return `rustmail-slides:${id}`;
}

function useWindowSize() {
  const [s, setS] = useState({ w: window.innerWidth, h: window.innerHeight });
  useEffect(() => {
    const on = () => setS({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener("resize", on);
    return () => window.removeEventListener("resize", on);
  }, []);
  return s;
}

/** Slide with its animations according to the step, and the entry transition. */
export function Stage({ deck, slide, step, width, dir, animate = true }: { deck: Deck; slide: Slide; step: number; width: number; dir: 1 | -1; animate?: boolean }) {
  const { map } = useMemo(() => slideSteps(slide), [slide]);
  const prevStep = useRef(step);
  const prevSlide = useRef(slide.id);
  const entering = prevSlide.current !== slide.id;
  const overrides: Record<string, ElementOverride> = {};
  for (const [id, st] of Object.entries(map)) {
    if (st.step > step) overrides[id] = { hidden: true };
    else if (animate && (st.step === step && (entering ? true : step > prevStep.current || st.step === 0) ? true : false) && dir > 0 && st.type !== "appear") {
      overrides[id] = { className: `sl-anim-${st.type}`, style: { animationDelay: `${st.delay}s`, animationDuration: `${st.duration}s` } };
    } else if (animate && st.step === step && dir > 0 && st.type === "appear" && st.delay > 0) {
      overrides[id] = { className: "sl-anim-appear", style: { animationDelay: `${st.delay}s` } };
    }
  }
  useEffect(() => {
    prevStep.current = step;
    prevSlide.current = slide.id;
  });
  const tr = slide.transition;
  const cls = animate && tr && tr.type !== "none" ? `sl-tr-${tr.type}${dir < 0 ? " back" : ""}` : "";
  return (
    <div key={slide.id} className={`sl-stage ${cls}`} style={{ animationDuration: tr ? `${tr.duration}s` : undefined } as CSSProperties}>
      <SlideView slide={slide} theme={deck.theme} size={deck.size} width={width} mode="present" overrides={overrides} />
    </div>
  );
}

export function PresentPage() {
  const { id = "" } = useParams();
  const [sp] = useSearchParams();
  const presenter = sp.get("view") === "presenter";
  const { store, state } = useSlidesSession(id);
  const deck = useDeck(store);
  const resolver = useCallback((src: string) => assetUrl(id, src), [id]);
  if (state?.denied) return <div className="sl-present-msg">{state.denied}</div>;
  if (!deck || !state?.synced)
    return (
      <div className="sl-present-msg">
        <Spinner />
      </div>
    );
  return (
    <AssetContext.Provider value={resolver}>
      {presenter ? <PresenterView id={id} deck={deck} start={Number(sp.get("start") ?? 0)} /> : <Show id={id} deck={deck} start={Number(sp.get("start") ?? 0)} />}
    </AssetContext.Provider>
  );
}

function useChannel(id: string, onMsg: (m: Msg) => void) {
  const ref = useRef<BroadcastChannel | null>(null);
  const cb = useRef(onMsg);
  cb.current = onMsg;
  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const ch = new BroadcastChannel(channelName(id));
    ch.onmessage = (e) => cb.current(e.data as Msg);
    ref.current = ch;
    return () => {
      ch.close();
      ref.current = null;
    };
  }, [id]);
  return useCallback((m: Msg) => ref.current?.postMessage(m), []);
}

function Show({ id, deck, start }: { id: string; deck: Deck; start: number }) {
  const tr = useT();
  const navigate = useNavigate();
  const [pos, setPos] = useState<Pos>(() => ({ index: firstVisibleFrom(deck, start), step: 0 }));
  const [dir, setDir] = useState<1 | -1>(1);
  const [screen, setScreen] = useState<Screen>("normal");
  const [laser, setLaser] = useState(false);
  const [pointer, setPointer] = useState<{ x: number; y: number } | null>(null);
  const [idle, setIdle] = useState(false);
  const [typed, setTyped] = useState("");
  const [ended, setEnded] = useState(false);
  const size = useWindowSize();
  const H = slideHeight(deck.size);
  const width = Math.min(size.w, (size.h * SLIDE_W) / H);
  const send = useChannel(id, (m) => {
    if (m.t === "pos") {
      setDir(m.index > pos.index || (m.index === pos.index && m.step >= pos.step) ? 1 : -1);
      setPos({ index: m.index, step: m.step });
      setEnded(false);
    } else if (m.t === "hello") send({ t: "pos", ...pos });
    else if (m.t === "end") exit();
    else if (m.t === "screen") setScreen(m.mode);
  });

  // If the current slide disappears (someone else deletes it), adjust.
  useEffect(() => {
    if (pos.index >= deck.slides.length) setPos({ index: Math.max(0, deck.slides.length - 1), step: 0 });
  }, [deck.slides.length, pos.index]);

  const go = useCallback(
    (p: Pos | null, d: 1 | -1) => {
      if (!p) {
        if (d > 0) setEnded(true);
        return;
      }
      setEnded(false);
      setDir(d);
      setPos(p);
      send({ t: "pos", ...p });
    },
    [send],
  );

  const exit = useCallback(() => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => undefined);
    send({ t: "end" });
    if (window.opener && window.name === "rustmail-show") window.close();
    else navigate(`/slides/${encodeURIComponent(id)}?slide=${pos.index}`);
  }, [navigate, id, pos.index, send]);

  const forward = useCallback(() => (ended ? exit() : go(next(deck, pos), 1)), [deck, pos, go, ended, exit]);
  const back = useCallback(() => (ended ? setEnded(false) : go(prev(deck, pos), -1)), [deck, pos, go, ended]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      const k = e.key;
      if (/^\d$/.test(k)) {
        setTyped((t) => (t + k).slice(-3));
        return;
      }
      if (k === "Enter" && typed) {
        const n = Number(typed) - 1;
        setTyped("");
        if (n >= 0 && n < deck.slides.length) go({ index: n, step: 0 }, n >= pos.index ? 1 : -1);
        return;
      }
      setTyped("");
      if (["ArrowRight", "ArrowDown", "PageDown", " ", "Enter", "n", "N"].includes(k)) {
        e.preventDefault();
        forward();
      } else if (["ArrowLeft", "ArrowUp", "PageUp", "Backspace", "p", "P"].includes(k)) {
        e.preventDefault();
        back();
      } else if (k === "Home") go({ index: firstVisibleFrom(deck, 0), step: 0 }, -1);
      else if (k === "End") {
        const v = visibleSlides(deck);
        go({ index: v[v.length - 1] ?? 0, step: 0 }, 1);
      } else if (k === "b" || k === "B" || k === ".") {
        const m = screen === "black" ? "normal" : "black";
        setScreen(m);
        send({ t: "screen", mode: m });
      } else if (k === "w" || k === "W" || k === ",") {
        const m = screen === "white" ? "normal" : "white";
        setScreen(m);
        send({ t: "screen", mode: m });
      } else if (k === "l" || k === "L") setLaser((l) => !l);
      else if (k === "f" || k === "F") {
        if (document.fullscreenElement) void document.exitFullscreen();
        else void document.documentElement.requestFullscreen?.().catch(() => undefined);
      } else if (k === "Escape") {
        // Escape exits full screen (the browser does it) and, if not in full screen, the presentation.
        if (!document.fullscreenElement) exit();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [forward, back, go, deck, pos.index, typed, screen, exit, send]);

  // The cursor hides after being still for a while.
  useEffect(() => {
    if (idle) return;
    const t = window.setTimeout(() => setIdle(true), 2500);
    return () => window.clearTimeout(t);
  }, [idle, pointer]);

  // Touch gestures: swipe left/right.
  const touch = useRef<{ x: number; y: number; t: number } | null>(null);

  const slide = deck.slides[pos.index];
  if (!slide) return <div className="sl-present-msg">{tr("present.empty")}</div>;
  const visible = visibleSlides(deck);
  const num = visible.indexOf(pos.index) + 1;

  return (
    <div
      className={`sl-present${idle && !laser ? " idle" : ""}${laser ? " laser" : ""}`}
      role="application"
      aria-label={tr("present.label")}
      onPointerMove={(e) => {
        setIdle(false);
        if (laser) setPointer({ x: e.clientX, y: e.clientY });
      }}
      onClick={(e) => {
        if ((e.target as HTMLElement).closest("a, button, video")) return;
        if (e.clientX < size.w * 0.15 && !touch.current) back();
        else forward();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        back();
      }}
      onTouchStart={(e) => {
        const t = e.touches[0];
        touch.current = { x: t.clientX, y: t.clientY, t: Date.now() };
      }}
      onTouchEnd={(e) => {
        const s = touch.current;
        const t = e.changedTouches[0];
        if (s && t) {
          const dx = t.clientX - s.x;
          if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(t.clientY - s.y)) {
            e.preventDefault();
            if (dx < 0) forward();
            else back();
          }
        }
        window.setTimeout(() => (touch.current = null), 400);
      }}
    >
      <div className="sl-present-stage" style={{ width, height: (width * H) / SLIDE_W }}>
        {ended ? (
          <div className="sl-present-end">{tr("present.endClick")}</div>
        ) : (
          <Stage deck={deck} slide={slide} step={pos.step} width={width} dir={dir} />
        )}
      </div>
      {screen !== "normal" && <div className={`sl-present-screen ${screen}`} onClick={(e) => (e.stopPropagation(), setScreen("normal"))} />}
      {laser && pointer && <div className="sl-laser" style={{ left: pointer.x, top: pointer.y }} />}
      <div className="sl-present-bar" onClick={(e) => e.stopPropagation()}>
        <button type="button" aria-label={tr("present.prev")} onClick={back}>
          <ChevronLeft size={20} />
        </button>
        <span className="sl-show-count">
          {num} / {visible.length}
        </span>
        <button type="button" aria-label={tr("action.next")} onClick={forward}>
          <ChevronRight size={20} />
        </button>
        <button type="button" className={laser ? "on" : ""} aria-pressed={laser} onClick={() => setLaser((l) => !l)} title={tr("present.laserTitle")}>
          {tr("present.laser")}
        </button>
        <button
          type="button"
          onClick={() => window.open(`/slides/${encodeURIComponent(id)}/present?view=presenter&start=${pos.index}`, `rustmail-presenter-${id}`, "width=1200,height=760")}
          title={tr("present.presenterTitle")}
        >
          {tr("present.presenterView")}
        </button>
        <button type="button" aria-label={tr("present.exit")} onClick={exit}>
          <X size={20} />
        </button>
      </div>
      {typed && <div className="sl-present-typed">{tr("present.goTo", { n: typed })}</div>}
    </div>
  );
}

function fmtTime(ms: number) {
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = s % 60;
  return `${h ? `${h}:` : ""}${String(m).padStart(2, "0")}:${String(ss).padStart(2, "0")}`;
}

function PresenterView({ id, deck, start }: { id: string; deck: Deck; start: number }) {
  const tr = useT();
  const [pos, setPos] = useState<Pos>(() => ({ index: firstVisibleFrom(deck, start), step: 0 }));
  const [now, setNow] = useState(Date.now());
  const [elapsed, setElapsed] = useState(0);
  const [running, setRunning] = useState(true);
  const [fontSize, setFontSize] = useState(18);
  const [screen, setScreen] = useState<Screen>("normal");
  const [ended, setEnded] = useState(false);
  const size = useWindowSize();
  const send = useChannel(id, (m) => {
    if (m.t === "pos") setPos({ index: m.index, step: m.step });
    else if (m.t === "end") setEnded(true);
    else if (m.t === "screen") setScreen(m.mode);
  });
  useEffect(() => {
    send({ t: "hello" });
    document.title = tr("present.presenterDocTitle");
  }, [send, tr]);
  useEffect(() => {
    const t = window.setInterval(() => {
      setNow(Date.now());
      if (running) setElapsed((e) => e + 1000);
    }, 1000);
    return () => window.clearInterval(t);
  }, [running]);

  const go = (p: Pos | null) => {
    if (!p) return;
    setPos(p);
    send({ t: "pos", ...p });
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).closest("textarea, input")) return;
      if (["ArrowRight", "ArrowDown", "PageDown", " "].includes(e.key)) {
        e.preventDefault();
        go(next(deck, pos));
      } else if (["ArrowLeft", "ArrowUp", "PageUp"].includes(e.key)) {
        e.preventDefault();
        go(prev(deck, pos));
      } else if (e.key === "b" || e.key === "B") {
        const m = screen === "black" ? "normal" : "black";
        setScreen(m);
        send({ t: "screen", mode: m });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const slide = deck.slides[pos.index];
  const nxt = next(deck, pos);
  const nextSlide = nxt ? deck.slides[nxt.index] : null;
  const steps = slide ? slideSteps(slide).count : 0;
  const visible = visibleSlides(deck);
  const narrow = size.w < 760;
  const mainW = narrow ? size.w - 32 : Math.min(size.w * 0.58, ((size.h - 190) * SLIDE_W) / slideHeight(deck.size));
  const sideW = narrow ? Math.min(size.w - 32, 280) : Math.min(size.w * 0.34, 360);

  return (
    <div className="sl-presenter">
      <header className="sl-presenter-top">
        <div className="sl-presenter-timer">
          <span aria-label={tr("present.elapsed")}>{fmtTime(elapsed)}</span>
          <button type="button" className="icon-btn" aria-label={running ? tr("present.pauseTimer") : tr("present.resumeTimer")} onClick={() => setRunning((r) => !r)}>
            {running ? <Pause size={18} /> : <Play size={18} />}
          </button>
          <button type="button" className="icon-btn" aria-label={tr("present.resetTimer")} onClick={() => setElapsed(0)}>
            <RotateCcw size={18} />
          </button>
        </div>
        <div className="sl-presenter-clock" aria-label={tr("present.clock")}>
          {formatTime(new Date(now))}
        </div>
        <div className="sl-presenter-count">
          {steps > 0
            ? tr("present.countAnim", { n: visible.indexOf(pos.index) + 1, total: visible.length, step: pos.step, steps })
            : tr("present.count", { n: visible.indexOf(pos.index) + 1, total: visible.length })}
        </div>
      </header>
      {ended && <div className="sl-presenter-ended">{tr("present.ended")}</div>}
      <div className={`sl-presenter-main${narrow ? " narrow" : ""}`}>
        <section className="sl-presenter-current" aria-label={tr("present.current")}>
          {slide && <Stage deck={deck} slide={slide} step={pos.step} width={mainW} dir={1} animate={false} />}
          <div className="sl-presenter-nav">
            <button type="button" className="btn outline" onClick={() => go(prev(deck, pos))} disabled={!prev(deck, pos)}>
              <ChevronLeft size={18} /> {tr("present.prev")}
            </button>
            <button type="button" className="btn" onClick={() => go(nxt)} disabled={!nxt}>
              {tr("action.next")} <ChevronRight size={18} />
            </button>
            <button
              type="button"
              className={`btn outline${screen === "black" ? " on" : ""}`}
              onClick={() => {
                const m = screen === "black" ? "normal" : "black";
                setScreen(m);
                send({ t: "screen", mode: m });
              }}
            >
              {screen === "black" ? tr("action.show") : tr("present.black")}
            </button>
            <button type="button" className="btn text" onClick={() => send({ t: "end" })}>
              {tr("present.end")}
            </button>
          </div>
        </section>
        <aside className="sl-presenter-side">
          <div className="sl-presenter-next">
            <h2>{tr("action.next")}</h2>
            {nextSlide && nxt ? (
              <Stage deck={deck} slide={nextSlide} step={nxt.index === pos.index ? nxt.step : 0} width={sideW} dir={1} animate={false} />
            ) : (
              <div className="sl-presenter-none" style={{ width: sideW, height: (sideW * slideHeight(deck.size)) / SLIDE_W }}>
                {tr("present.endOfPresentation")}
              </div>
            )}
          </div>
          <div className="sl-presenter-notes">
            <div className="sl-presenter-notes-head">
              <h2>{tr("present.notes")}</h2>
              <button type="button" className="icon-btn" aria-label={tr("present.smaller")} onClick={() => setFontSize((f) => Math.max(12, f - 2))}>
                <Minus size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label={tr("present.larger")} onClick={() => setFontSize((f) => Math.min(40, f + 2))}>
                <Plus size={16} />
              </button>
            </div>
            <div className="sl-presenter-notes-body" style={{ fontSize }}>
              {slide?.notes.trim() ? slide.notes : <span className="muted">{tr("present.noNotes")}</span>}
            </div>
          </div>
        </aside>
      </div>
    </div>
  );
}
