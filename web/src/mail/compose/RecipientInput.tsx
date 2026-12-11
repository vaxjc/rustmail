import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { X } from "lucide-react";
import { composeApi, type Contact } from "../../api";
import { isEmail } from "../../lib/format";
import { Avatar } from "../../lib/ui";
import { useAvatarLookup } from "../../lib/avatars";
import { parseAddresses } from "./html";

/** Foto pequeña en el chip, solo si el destinatario es alguien de la organización con foto. */
function ChipPhoto({ email, name }: { email: string; name: string }) {
  const url = useAvatarLookup(email);
  return url ? <Avatar name={name} src={url} size={18} /> : null;
}

/** Nombres conocidos de direcciones (para mostrar «Ana Ruiz» en el chip en vez de la dirección). */
const names = new Map<string, string>();
export function rememberName(email: string, name: string | null | undefined) {
  if (name) names.set(email.toLowerCase(), name);
}

/**
 * Destinatarios en chips con autocompletado (personas de la organización y con quién te escribes).
 * Coma, punto y coma, Intro o Tab confirman; ↑/↓ eligen sugerencia; Retroceso borra el último chip.
 */
export function RecipientInput({
  label,
  value,
  onChange,
  autoFocus,
}: {
  label: string;
  value: string[];
  onChange: (v: string[]) => void;
  autoFocus?: boolean;
}) {
  const [text, setText] = useState("");
  const [suggestions, setSuggestions] = useState<Contact[]>([]);
  const [open, setOpen] = useState(false);
  const [hi, setHi] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listId = useId();
  const seq = useRef(0);

  useEffect(() => {
    const q = text.trim();
    if (!q || q.length < 1) {
      setSuggestions([]);
      return;
    }
    const n = ++seq.current;
    const t = window.setTimeout(() => {
      composeApi
        .contacts(q, 8)
        .then((r) => {
          if (n !== seq.current) return;
          const list = r.contacts.filter((c) => !value.includes(c.email));
          list.forEach((c) => rememberName(c.email, c.name));
          setSuggestions(list);
          setHi(0);
          setOpen(list.length > 0);
        })
        .catch(() => {});
    }, 120);
    return () => window.clearTimeout(t);
  }, [text, value]);

  const add = (items: { email: string; name: string | null }[]) => {
    const next = [...value];
    for (const it of items) {
      rememberName(it.email, it.name);
      if (it.email && !next.includes(it.email)) next.push(it.email);
    }
    onChange(next);
    setText("");
    setOpen(false);
    setSuggestions([]);
  };

  const commitText = () => {
    if (text.trim()) add(parseAddresses(text));
  };

  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (open && suggestions.length) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setHi((h) => (h + 1) % suggestions.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setHi((h) => (h - 1 + suggestions.length) % suggestions.length);
        return;
      }
      if (e.key === "Escape") {
        // Cierra la lista sin cerrar la ventana de redacción.
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
        return;
      }
      if ((e.key === "Enter" || e.key === "Tab") && !(e.ctrlKey || e.metaKey)) {
        const s = suggestions[hi];
        if (s) {
          e.preventDefault();
          add([s]);
          return;
        }
      }
    }
    if ((e.key === "Enter" || e.key === "," || e.key === ";" || e.key === "Tab") && text.trim() && !(e.ctrlKey || e.metaKey)) {
      if (e.key !== "Tab") e.preventDefault();
      commitText();
    } else if (e.key === " " && isEmail(text)) {
      e.preventDefault();
      commitText();
    } else if (e.key === "Backspace" && !text && value.length) {
      onChange(value.slice(0, -1));
    }
  };

  const activeId = open && suggestions[hi] ? `${listId}-${hi}` : undefined;

  return (
    <div className="cmp-rcpt" onClick={() => inputRef.current?.focus()}>
      {value.map((v) => {
        const ok = isEmail(v);
        const name = names.get(v);
        return (
          <span key={v} className={`cmp-chip${ok ? "" : " invalid"}`} title={ok ? v : `«${v}» no es una dirección válida`}>
            {ok && <ChipPhoto email={v} name={name ?? v} />}
            <span className="cmp-chip-text">{name ?? v}</span>
            <button type="button" aria-label={`Quitar ${name ?? v}`} onClick={(e) => (e.stopPropagation(), onChange(value.filter((x) => x !== v)))}>
              <X size={12} />
            </button>
          </span>
        );
      })}
      <input
        ref={inputRef}
        aria-label={label}
        role="combobox"
        aria-expanded={open}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={activeId}
        autoComplete="off"
        autoCapitalize="off"
        spellCheck={false}
        type="text"
        inputMode="email"
        value={text}
        autoFocus={autoFocus}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={onKey}
        onBlur={() => {
          // Deja tiempo a un clic en una sugerencia.
          window.setTimeout(() => {
            setOpen(false);
            if (inputRef.current && document.activeElement !== inputRef.current) commitText();
          }, 150);
        }}
        onPaste={(e) => {
          const t = e.clipboardData.getData("text");
          if (/[,;\n]/.test(t) || parseAddresses(t).length > 1) {
            e.preventDefault();
            add(parseAddresses(text + t));
          }
        }}
      />
      {open && suggestions.length > 0 && (
        <ul className="cmp-suggest" role="listbox" id={listId} aria-label="Sugerencias">
          {suggestions.map((s, i) => (
            <li
              key={s.email}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={i === hi}
              className={i === hi ? "on" : ""}
              onMouseDown={(e) => {
                e.preventDefault();
                add([s]);
                inputRef.current?.focus();
              }}
              onMouseEnter={() => setHi(i)}
            >
              <Avatar name={s.name || s.email} src={s.avatar_url ?? null} size={28} />
              <span className="cmp-suggest-text">
                <span className="cmp-suggest-name">{s.name || s.email}</span>
                {s.name && <span className="cmp-suggest-mail">{s.email}</span>}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
