// Frame of the public calendar pages (no account): booking, managing a booking, answering an invitation.
import type { ReactNode } from "react";
import { Wordmark } from "../lib/ui";
import { formatDate, formatTime } from "../lib/i18n";
import { useT } from "./i18n";
import "./booking.css";

export function PublicLayout({ children, wide = false }: { children: ReactNode; wide?: boolean }) {
  const tr = useT();
  return (
    <div className="bk-page">
      <header className="bk-page-head">
        <Wordmark size={26} />
      </header>
      <main className={`bk-page-main${wide ? " wide" : ""}`}>{children}</main>
      <footer className="bk-page-foot muted small">{tr("page.footer")}</footer>
    </div>
  );
}

export function Notice({ icon, title, text, children }: { icon: ReactNode; title: string; text?: string; children?: ReactNode }) {
  return (
    <section className="bk-card bk-notice">
      <div className="bk-notice-icon">{icon}</div>
      <h1>{title}</h1>
      {text && <p className="muted">{text}</p>}
      {children}
    </section>
  );
}

/** "Tuesday, 15 December · 10:00 – 10:30" in the visitor's own time. */
export function whenText(start: number, end: number, allDay = false): string {
  const s = new Date(start * 1000);
  const e = new Date(end * 1000);
  const day = formatDate(s, { weekday: "long", day: "numeric", month: "long", year: s.getFullYear() !== new Date().getFullYear() ? "numeric" : undefined });
  if (allDay) return day;
  return `${day} · ${formatTime(s)} – ${formatTime(e)}`;
}

export function localZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}
