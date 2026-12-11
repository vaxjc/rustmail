// AI model picker: the list is requested from the provider as soon as there's a key (and URL, if needed),
// with a ~600 ms debounce while typing. With few options it's a <select>; with many, a combobox
// with search. A saved model that's no longer in the list is kept as "(unavailable)", and
// the name can always be typed by hand (servers whose /models fails).
import "./modelPicker.css";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { t as tr, useT } from "./modelPicker.i18n";

export type ModelInfo = { id: string; name?: string };
export type ModelsStatus = "idle" | "loading" | "ready" | "error";
export type ModelsState = { status: ModelsStatus; models: ModelInfo[]; error: string | null; reload: () => void };

/** From how many models the searchable combobox is used. */
export const SEARCH_THRESHOLD = 15;
/** Marker for the default idle hint («enter your key…»): pass it as `idleHint` and it is shown translated. */
export const NO_KEY_HINT = "\u0000noKeyHint";
/** The default idle hint, translated to the active language. */
export const noKeyHint = () => tr("hint.noKey");
const hintText = (h: string) => (h === NO_KEY_HINT ? noKeyHint() : h);
const MANUAL = "\u0000manual";

/** Is there what's needed to request the list? Key (typed, or saved and still valid) if the provider needs one, and URL. */
export function modelsReady(o: { needsKey: boolean; keyTyped: boolean; savedKeyUsable: boolean; baseUrl: string }): boolean {
  return (!o.needsKey || o.keyTyped || o.savedKeyUsable) && o.baseUrl.trim() !== "";
}

/** Model preselected if there's none: the preferred one if it's in the list; otherwise, `fallback`. */
export function pickDefault(models: ModelInfo[], preferred: string | undefined, fallback: "first" | "none"): string {
  if (preferred && models.some((m) => m.id === preferred)) return preferred;
  return fallback === "first" ? (models[0]?.id ?? "") : "";
}

export type ModelOption = { id: string; label: string; secondary: string | null; unavailable: boolean };

/** Picker options: the provider's and, if the saved value isn't among them, that value as "(unavailable)". */
export function modelOptions(models: ModelInfo[], value: string, loaded: boolean): ModelOption[] {
  const opts: ModelOption[] = models.map((m) => ({ id: m.id, label: m.name || m.id, secondary: m.name ? m.id : null, unavailable: false }));
  const v = value.trim();
  if (v && !models.some((m) => m.id === v)) opts.unshift({ id: v, label: loaded ? tr("option.unavailable", { id: v }) : v, secondary: null, unavailable: loaded });
  return opts;
}

/** Requests the list from the provider when `key` changes (debounced) and if `ready`; discards stale responses. */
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
      (e: unknown) => n === seq.current && setSt({ status: "error", models: [], error: e instanceof Error ? e.message : tr("error.load") }),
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
 * When the list arrives, fills in empty models: the main one with the provider's default (if
 * present) or the first; the fast one only with its default (otherwise it stays "same as main").
 * Never changes a model that's already chosen.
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

/** List status line (loading, error, how many) with the "Reload" button. */
export function ModelsBar({ state, idleHint = NO_KEY_HINT }: { state: ModelsState; idleHint?: string }) {
  const t = useT();
  const { status, models, error, reload } = state;
  return (
    <div className="mp-bar" role="status" aria-live="polite">
      <span className={`mp-bar-text${status === "error" ? " mp-error" : ""}`}>
        {status === "idle" && hintText(idleHint)}
        {status === "loading" && t("status.loading")}
        {status === "ready" && (models.length ? t("status.count", { count: models.length }) : t("status.none"))}
        {status === "error" && error}
      </span>
      {status !== "idle" && (
        <button type="button" className="icon-btn small" onClick={reload} disabled={status === "loading"} aria-label={t("reload.label")} title={t("reload.title")}>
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
  /** Empty option (e.g. "Same as main"), for the fast model. */
  emptyLabel?: string;
  /** Text of the disabled picker before the list is available. */
  idleHint?: string;
  placeholder?: string;
};

/** Picker for a model (main or fast). */
export function ModelPicker({ label, value, onChange, state, emptyLabel, idleHint = NO_KEY_HINT, placeholder }: PickerProps) {
  const t = useT();
  const id = useId();
  const [manual, setManual] = useState(false);
  const loaded = state.status === "ready";
  const options = useMemo(() => modelOptions(state.models, value, loaded), [state.models, value, loaded]);
  // No list (or an error) and a value that isn't in it: shown as is.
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
            placeholder={placeholder ?? t("manual.placeholder")}
            autoFocus
          />
          {loaded && state.models.length > 0 && (
            <button type="button" className="btn text small" onClick={() => setManual(false)}>
              {t("manual.fromList")}
            </button>
          )}
        </div>
      </div>
    );
  }

  const manualLink = (
    <button type="button" className="mp-link" onClick={() => setManual(true)}>
      {t("manual.link")}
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
              {state.status === "loading" ? t("status.loading") : value ? value : state.status === "error" ? t("select.listFailed") : hintText(idleHint)}
            </option>
          ) : (
            <>
              {(emptyLabel !== undefined || value.trim() === "") && <option value="">{emptyLabel ?? t("select.choose")}</option>}
              {options.map((o) => (
                <option key={o.id} value={o.id}>
                  {o.secondary ? `${o.label} · ${o.secondary}` : o.label}
                </option>
              ))}
              <option value={MANUAL}>{t("manual.option")}</option>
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

/** Searchable combobox (ARIA "combobox" pattern with "listbox"): arrows, Enter, Escape; touch. */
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
  const t = useT();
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
    base.push({ id: MANUAL, label: t("manual.option"), secondary: null, unavailable: false, manual: true });
    return base;
  }, [options, query, emptyLabel, t]);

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
        placeholder={open ? t("search.placeholder") : t("select.choose")}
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
        <ul id={listId} role="listbox" className="mp-list" ref={listRef} aria-label={t("search.label")}>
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
          {items.length === 1 && <li className="mp-empty muted small">{t("search.noMatch")}</li>}
        </ul>
      )}
    </div>
  );
}
