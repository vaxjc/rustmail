// Selector de modelo de IA: la lista se pide al proveedor en cuanto hay clave (y URL, si hace falta),
// con espera de ~600 ms mientras se escribe. Con pocas opciones es un <select>; con muchas, un combobox
// con búsqueda. Un modelo guardado que ya no está en la lista se conserva como «(no disponible)», y
// siempre se puede escribir el nombre a mano (servidores cuyo /models falla).
import "./modelPicker.css";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";

export type ModelInfo = { id: string; name?: string };
export type ModelsStatus = "idle" | "loading" | "ready" | "error";
export type ModelsState = { status: ModelsStatus; models: ModelInfo[]; error: string | null; reload: () => void };

/** A partir de cuántos modelos se usa el combobox con búsqueda. */
export const SEARCH_THRESHOLD = 15;
export const NO_KEY_HINT = "Pon tu clave para ver los modelos";
const MANUAL = "\u0000manual";

/** ¿Hay lo necesario para pedir la lista? Clave (escrita o guardada y aún válida) si el proveedor la pide, y URL. */
export function modelsReady(o: { needsKey: boolean; keyTyped: boolean; savedKeyUsable: boolean; baseUrl: string }): boolean {
  return (!o.needsKey || o.keyTyped || o.savedKeyUsable) && o.baseUrl.trim() !== "";
}

/** Modelo que se preselecciona si no hay ninguno: el preferido si está en la lista; si no, `fallback`. */
export function pickDefault(models: ModelInfo[], preferred: string | undefined, fallback: "first" | "none"): string {
  if (preferred && models.some((m) => m.id === preferred)) return preferred;
  return fallback === "first" ? (models[0]?.id ?? "") : "";
}

export type ModelOption = { id: string; label: string; secondary: string | null; unavailable: boolean };

/** Opciones del selector: las del proveedor y, si el valor guardado no está, ese valor como «(no disponible)». */
export function modelOptions(models: ModelInfo[], value: string, loaded: boolean): ModelOption[] {
  const opts: ModelOption[] = models.map((m) => ({ id: m.id, label: m.name || m.id, secondary: m.name ? m.id : null, unavailable: false }));
  const v = value.trim();
  if (v && !models.some((m) => m.id === v)) opts.unshift({ id: v, label: loaded ? `${v} (no disponible)` : v, secondary: null, unavailable: loaded });
  return opts;
}

/** Pide la lista al proveedor cuando cambia `key` (con espera) y si `ready`; descarta respuestas viejas. */
export function useProviderModels(ready: boolean, key: string, fetcher: () => Promise<{ models: ModelInfo[] }>, delay = 600): ModelsState {
  const [st, setSt] = useState<Omit<ModelsState, "reload">>({ status: "idle", models: [], error: null });
  const seq = useRef(0);
  const fetchRef = useRef(fetcher);
  fetchRef.current = fetcher;

  const run = useCallback(() => {
    const n = ++seq.current;
    setSt((s) => ({ ...s, status: "loading", error: null }));
    fetchRef.current().then(
      (r) => n === seq.current && setSt({ status: "ready", models: r.models ?? [], error: null }),
      (e: unknown) => n === seq.current && setSt({ status: "error", models: [], error: e instanceof Error ? e.message : "No se pudieron cargar los modelos" }),
    );
  }, []);

  useEffect(() => {
    seq.current++;
    if (!ready) {
      setSt({ status: "idle", models: [], error: null });
      return;
    }
    setSt({ status: "loading", models: [], error: null });
    const t = setTimeout(run, delay);
    return () => clearTimeout(t);
  }, [ready, key, delay, run]);

  return { ...st, reload: run };
}

/**
 * Al llegar la lista, rellena los modelos vacíos: el principal con el predeterminado del proveedor (si
 * está) o el primero; el rápido solo con su predeterminado (si no, se queda «el mismo que el principal»).
 * Nunca cambia un modelo ya elegido.
 */
export function useModelDefaults(
  state: ModelsState,
  main: { value: string; set: (v: string) => void; preferred?: string },
  fast: { value: string; set: (v: string) => void; preferred?: string },
) {
  const cur = useRef({ main, fast });
  cur.current = { main, fast };
  useEffect(() => {
    if (state.status !== "ready" || !state.models.length) return;
    const { main: m, fast: f } = cur.current;
    if (!m.value.trim()) {
      const v = pickDefault(state.models, m.preferred, "first");
      if (v) m.set(v);
    }
    if (!f.value.trim()) {
      const v = pickDefault(state.models, f.preferred, "none");
      if (v) f.set(v);
    }
  }, [state.status, state.models]);
}

/** Línea de estado de la lista (cargando, error, cuántos) con el botón «Recargar». */
export function ModelsBar({ state, idleHint = NO_KEY_HINT }: { state: ModelsState; idleHint?: string }) {
  const { status, models, error, reload } = state;
  return (
    <div className="mp-bar" role="status" aria-live="polite">
      <span className={`mp-bar-text${status === "error" ? " mp-error" : ""}`}>
        {status === "idle" && idleHint}
        {status === "loading" && "Cargando modelos…"}
        {status === "ready" && (models.length ? `${models.length} modelos disponibles` : "El proveedor no devolvió ningún modelo")}
        {status === "error" && error}
      </span>
      {status !== "idle" && (
        <button type="button" className="icon-btn small" onClick={reload} disabled={status === "loading"} aria-label="Recargar modelos" title="Recargar">
          <RefreshCw size={15} className={status === "loading" ? "mp-spin" : undefined} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

type PickerProps = {
  label: string;
  value: string;
  onChange: (v: string) => void;
  state: ModelsState;
  /** Opción vacía (p. ej. «El mismo que el principal»), para el modelo rápido. */
  emptyLabel?: string;
  /** Texto del selector desactivado antes de tener la lista. */
  idleHint?: string;
  placeholder?: string;
};

/** Selector de un modelo (principal o rápido). */
export function ModelPicker({ label, value, onChange, state, emptyLabel, idleHint = NO_KEY_HINT, placeholder }: PickerProps) {
  const id = useId();
  const [manual, setManual] = useState(false);
  const loaded = state.status === "ready";
  const options = useMemo(() => modelOptions(state.models, value, loaded), [state.models, value, loaded]);
  // Sin lista (o con error) y con un valor que no está: se ve tal cual.
  const disabled = !loaded;

  if (manual) {
    return (
      <div className="field mp-field">
        <label htmlFor={id}>{label}</label>
        <div className="mp-row">
          <input
            id={id}
            className="mp-input"
            value={value}
            onChange={(e) => onChange(e.target.value)}
            autoCapitalize="none"
            autoComplete="off"
            spellCheck={false}
            placeholder={placeholder ?? "Nombre exacto del modelo"}
            autoFocus
          />
          {loaded && state.models.length > 0 && (
            <button type="button" className="btn text small" onClick={() => setManual(false)}>
              Elegir de la lista
            </button>
          )}
        </div>
      </div>
    );
  }

  const manualLink = (
    <button type="button" className="mp-link" onClick={() => setManual(true)}>
      Escribir el nombre a mano
    </button>
  );

  return (
    <div className="field mp-field">
      <label htmlFor={id}>{label}</label>
      {loaded && options.length > SEARCH_THRESHOLD ? (
        <ModelCombobox id={id} value={value} options={options} emptyLabel={emptyLabel} onChange={onChange} onManual={() => setManual(true)} />
      ) : (
        <select
          id={id}
          className="mp-select"
          value={disabled ? value : value.trim()}
          disabled={disabled}
          aria-describedby={disabled ? `${id}-hint` : undefined}
          onChange={(e) => (e.target.value === MANUAL ? setManual(true) : onChange(e.target.value))}
        >
          {disabled ? (
            <option value={value}>
              {state.status === "loading" ? "Cargando modelos…" : value ? value : state.status === "error" ? "No se pudo cargar la lista" : idleHint}
            </option>
          ) : (
            <>
              {(emptyLabel !== undefined || value.trim() === "") && <option value="">{emptyLabel ?? "Elige un modelo"}</option>}
              {options.map((o) => (
                <option key={o.id} value={o.id}>
                  {o.secondary ? `${o.label} · ${o.secondary}` : o.label}
                </option>
              ))}
              <option value={MANUAL}>Escribir el nombre a mano…</option>
            </>
          )}
        </select>
      )}
      {disabled && (
        <span id={`${id}-hint`} className="mp-hint muted small">
          {state.status !== "loading" && manualLink}
        </span>
      )}
    </div>
  );
}

type ComboItem = { id: string; label: string; secondary: string | null; unavailable: boolean; manual?: boolean };

/** Combobox con búsqueda (patrón ARIA «combobox» con «listbox»): flechas, Intro, Escape; táctil. */
function ModelCombobox({
  id,
  value,
  options,
  emptyLabel,
  onChange,
  onManual,
}: {
  id: string;
  value: string;
  options: ModelOption[];
  emptyLabel?: string;
  onChange: (v: string) => void;
  onManual: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);
  const listId = `${id}-list`;

  const selected = options.find((o) => o.id === value.trim());
  const shown = selected ? (selected.secondary ? `${selected.label} · ${selected.secondary}` : selected.label) : value.trim() ? value : (emptyLabel ?? "");

  const items: ComboItem[] = useMemo(() => {
    const q = query.trim().toLowerCase();
    const base: ComboItem[] = [];
    if (emptyLabel !== undefined && !q) base.push({ id: "", label: emptyLabel, secondary: null, unavailable: false });
    for (const o of options) if (!q || o.id.toLowerCase().includes(q) || o.label.toLowerCase().includes(q)) base.push(o);
    base.push({ id: MANUAL, label: "Escribir el nombre a mano…", secondary: null, unavailable: false, manual: true });
    return base;
  }, [options, query, emptyLabel]);

  useEffect(() => {
    if (!open) return;
    const el = listRef.current?.querySelector<HTMLElement>(`[data-i="${active}"]`);
    el?.scrollIntoView?.({ block: "nearest" });
  }, [active, open]);

  const openList = () => {
    setQuery("");
    const i = items.findIndex((x) => x.id === value.trim());
    setActive(i >= 0 ? i : 0);
    setOpen(true);
  };
  const choose = (it: ComboItem | undefined) => {
    if (!it) return;
    setOpen(false);
    setQuery("");
    if (it.manual) onManual();
    else onChange(it.id);
  };

  return (
    <div className="mp-combo">
      <input
        id={id}
        className="mp-input"
        role="combobox"
        aria-expanded={open}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={open && items[active] ? `${id}-o${active}` : undefined}
        autoCapitalize="none"
        autoComplete="off"
        spellCheck={false}
        placeholder={open ? "Buscar modelo…" : "Elige un modelo"}
        value={open ? query : shown}
        onFocus={openList}
        onClick={() => !open && openList()}
        onBlur={() => setOpen(false)}
        onChange={(e) => {
          if (!open) setOpen(true);
          setQuery(e.target.value);
          setActive(0);
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            if (!open) return openList();
            const d = e.key === "ArrowDown" ? 1 : -1;
            setActive((a) => (a + d + items.length) % items.length);
          } else if (e.key === "Enter") {
            if (open) {
              e.preventDefault();
              choose(items[active]);
            }
          } else if (e.key === "Escape") {
            if (open) {
              e.preventDefault();
              setOpen(false);
            }
          } else if (e.key === "Home" && open) {
            e.preventDefault();
            setActive(0);
          } else if (e.key === "End" && open) {
            e.preventDefault();
            setActive(items.length - 1);
          }
        }}
      />
      {open && (
        <ul id={listId} role="listbox" className="mp-list" ref={listRef} aria-label="Modelos">
          {items.map((it, i) => (
            <li
              key={it.manual ? MANUAL : it.id || "\u0000empty"}
              id={`${id}-o${i}`}
              data-i={i}
              role="option"
              aria-selected={i === active}
              className={`mp-opt${i === active ? " active" : ""}${it.id === value.trim() && !it.manual ? " current" : ""}${it.manual ? " manual" : ""}${it.unavailable ? " unavailable" : ""}`}
              onMouseDown={(e) => e.preventDefault()}
              onMouseEnter={() => setActive(i)}
              onClick={() => choose(it)}
            >
              <span className="mp-opt-label">{it.label}</span>
              {it.secondary && <span className="mp-opt-id">{it.secondary}</span>}
            </li>
          ))}
          {items.length === 1 && <li className="mp-empty muted small">Ningún modelo coincide.</li>}
        </ul>
      )}
    </div>
  );
}
