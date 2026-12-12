import { useState, type KeyboardEvent } from "react";
import { X } from "lucide-react";
import { isEmail } from "./format";
import { useT } from "./lib.i18n";

/** Recipient field with chips. Enter, comma, Tab or space confirm an address. */
export function ChipsInput({
  value,
  onChange,
  placeholder,
  label,
  autoFocus,
  validate = isEmail,
}: {
  value: string[];
  onChange: (v: string[]) => void;
  placeholder?: string;
  label: string;
  autoFocus?: boolean;
  /** Whether a chip is valid (invalid ones are shown in red). Default: an email address. */
  validate?: (v: string) => boolean;
}) {
  const tr = useT();
  const [text, setText] = useState("");
  const commit = (raw: string) => {
    const parts = raw.split(/[,;\s]+/).map((s) => s.trim()).filter(Boolean);
    if (!parts.length) return;
    const next = [...value];
    for (const p of parts) if (!next.includes(p.toLowerCase())) next.push(p.toLowerCase());
    onChange(next);
    setText("");
  };
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (["Enter", ",", ";", "Tab", " "].includes(e.key) && text.trim()) {
      if (e.key !== "Tab") e.preventDefault();
      commit(text);
    } else if (e.key === "Backspace" && !text && value.length) {
      onChange(value.slice(0, -1));
    }
  };
  return (
    <div className="chips">
      {value.map((v) => (
        <span key={v} className={`chip${validate(v) ? "" : " invalid"}`} title={validate(v) ? v : tr("chips.invalid")}>
          {v}
          <button type="button" aria-label={tr("chips.remove", { value: v })} onClick={() => onChange(value.filter((x) => x !== v))}>
            <X size={12} />
          </button>
        </span>
      ))}
      <input
        aria-label={label}
        value={text}
        placeholder={value.length ? "" : placeholder}
        autoFocus={autoFocus}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={onKey}
        onBlur={() => text.trim() && commit(text)}
        onPaste={(e) => {
          const t = e.clipboardData.getData("text");
          if (/[,;\s]/.test(t)) {
            e.preventDefault();
            commit(text + t);
          }
        }}
      />
    </div>
  );
}

/** For sending: includes whatever is left typed but not confirmed. */
export function pendingEmails(list: string[]): string[] {
  return list.map((s) => s.trim()).filter(Boolean);
}
