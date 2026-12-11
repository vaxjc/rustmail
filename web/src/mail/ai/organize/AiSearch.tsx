// Mail search box (top bar) with built-in AI search: while typing, the dropdown offers
// "Search with AI: "text"" (Ctrl/⌘ + Enter), which turns the request into operators and runs the normal
// search. A notice with the generated search stays above the results.
import { useEffect, useRef, useState, type FormEvent } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { Search, X } from "lucide-react";
import { AiIcon } from "../../../lib/AiIcon";
import { MOBILE, useMedia } from "../../../lib/useMedia";
import { useToast } from "../../../lib/toast";
import { organize } from "./organizeApi";
import { useAiStatus } from "./hooks";
import { useT } from "../ai.i18n";
import "./organize.css";

/** URL parameter with the original request of an AI search. */
export const AI_QUERY_PARAM = "ia";

/** Explanation of the last AI search (for the notice above the results). */
let lastExplanation: { query: string; text: string } | null = null;

/** Does it look like natural language? No operators (word:) and 3 words or more. */
export function looksNatural(text: string) {
  const t = text.trim();
  return !/(^|\s)-?[a-z_]+:\S/i.test(t) && t.split(/\s+/).filter(Boolean).length >= 3;
}

export function MailSearch() {
  const navigate = useNavigate();
  const toast = useToast();
  const t = useT();
  const mobile = useMedia(MOBILE);
  const [params] = useSearchParams();
  const [q, setQ] = useState(params.get("q") ?? "");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const { status } = useAiStatus();
  const ai = !!status?.available && !!status.features.triage;

  useEffect(() => setQ(params.get("q") ?? ""), [params]);

  const text = q.trim();
  const natural = ai && looksNatural(text);
  // Dropdown rows: AI first (if available) and the normal search.
  const rows: ("ai" | "plain")[] = ai && text ? ["ai", "plain"] : [];
  const showMenu = open && rows.length > 0;
  useEffect(() => setActive(natural ? 0 : rows.length - 1), [natural, rows.length]);

  const plain = (v = text) => {
    setOpen(false);
    navigate(v ? `/mail/all?q=${encodeURIComponent(v)}` : "/mail/inbox");
  };

  const aiSearch = async () => {
    if (!text || busy) return;
    setBusy(true);
    try {
      const r = await organize.search(text);
      lastExplanation = { query: r.query, text: r.explanation };
      setOpen(false);
      input.current?.blur();
      navigate(`/mail/all?q=${encodeURIComponent(r.query)}&${AI_QUERY_PARAM}=${encodeURIComponent(text)}`);
    } catch (e) {
      toast(e instanceof Error ? e.message : t("search.convertFailed"));
    } finally {
      setBusy(false);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (showMenu && rows[active] === "ai") void aiSearch();
    else plain();
  };

  return (
    <form className={`search aio-search${showMenu ? " open" : ""}`} role="search" onSubmit={submit}>
      <button type="submit" className="icon-btn" aria-label={t("search.submit")}>
        <Search size={20} />
      </button>
      <input
        ref={input}
        id="mail-search"
        placeholder={mobile ? t("search.placeholderMobile") : ai ? t("search.placeholderAi") : t("search.placeholder")}
        value={q}
        autoComplete="off"
        onChange={(e) => {
          setQ(e.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => window.setTimeout(() => setOpen(false), 120)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            if (showMenu) setOpen(false);
            else (e.target as HTMLInputElement).blur();
          } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && ai) {
            e.preventDefault();
            void aiSearch();
          } else if (showMenu && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
            e.preventDefault();
            setActive((a) => (a + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length);
          }
        }}
        aria-label={t("search.aria")}
        role={ai ? "combobox" : undefined}
        aria-expanded={ai ? showMenu : undefined}
        aria-controls={ai ? "aio-search-menu" : undefined}
        aria-activedescendant={showMenu ? `aio-search-opt-${rows[active]}` : undefined}
        aria-autocomplete={ai ? "list" : undefined}
      />
      {q && (
        <button
          type="button"
          className="icon-btn"
          aria-label={t("search.clear")}
          onClick={() => {
            setQ("");
            navigate("/mail/inbox");
          }}
        >
          <X size={18} />
        </button>
      )}
      {showMenu && (
        <ul className="aio-search-menu" id="aio-search-menu" role="listbox" aria-label={t("search.suggestions")} onMouseDown={(e) => e.preventDefault()}>
          {rows.map((r, i) =>
            r === "ai" ? (
              <li
                key="ai"
                id="aio-search-opt-ai"
                role="option"
                aria-selected={active === i}
                className={`aio-search-opt ai${active === i ? " on" : ""}`}
                onMouseEnter={() => setActive(i)}
                onClick={() => void aiSearch()}
              >
                <AiIcon size={18} className={`aio-spark${busy ? " aio-pulse" : ""}`} aria-hidden="true" />
                <span className="aio-search-opt-text">
                  {busy ? t("search.thinking") : t("search.withAi")} <b>{t("search.quoted", { text })}</b>
                </span>
                <kbd className="aio-kbd desktop-only">{/Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl"} ↵</kbd>
              </li>
            ) : (
              <li
                key="plain"
                id="aio-search-opt-plain"
                role="option"
                aria-selected={active === i}
                className={`aio-search-opt${active === i ? " on" : ""}`}
                onMouseEnter={() => setActive(i)}
                onClick={() => plain()}
              >
                <Search size={18} aria-hidden="true" />
                <span className="aio-search-opt-text">
                  {t.rich("search.plain", { text, b: (c) => <b>{c}</b> })}
                </span>
                <kbd className="aio-kbd desktop-only">↵</kbd>
              </li>
            ),
          )}
          <li className="aio-search-note" role="presentation">
            {t("search.note")}
          </li>
        </ul>
      )}
    </form>
  );
}

/** Notice above the results of an AI search: "AI search: from:marta invoice · Edit". */
export function AiSearchChip({ query, asked, onDismiss }: { query: string; asked: string; onDismiss: () => void }) {
  const t = useT();
  const expl = lastExplanation?.query === query ? lastExplanation.text : "";
  const edit = () => {
    const el = document.getElementById("mail-search") as HTMLInputElement | null;
    if (!el) return;
    el.focus();
    el.select();
  };
  return (
    <div className="aio-chipbar" role="status">
      <span className="aio-qchip" title={expl ? `${expl}\n${t("search.asked", { asked })}` : t("search.asked", { asked })}>
        <AiIcon size={14} className="aio-spark" aria-hidden="true" />
        <span className="aio-qchip-label">{t("search.chipLabel")}</span>
        <code className="aio-qchip-q">{query}</code>
        <span className="aio-qchip-sep" aria-hidden="true">·</span>
        <button type="button" className="aio-qchip-edit" onClick={edit}>
          {t("search.edit")}
        </button>
        <button type="button" className="aio-qchip-x" aria-label={t("search.dismiss")} onClick={onDismiss}>
          <X size={14} />
        </button>
      </span>
    </div>
  );
}
