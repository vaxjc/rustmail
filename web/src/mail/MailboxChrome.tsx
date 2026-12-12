// Mail frame pieces: nested labels in the sidebar, settings button with the
// quick settings panel and active auto-reply notice.
import { useCallback, useEffect, useRef, useState, type JSX } from "react";
import { Link, NavLink } from "react-router-dom";
import { ChevronDown, ChevronRight, Pencil, Palmtree, Settings, Tag, X } from "lucide-react";
import type { Label } from "../api";
import { useToast } from "../lib/toast";
import { IconButton } from "../lib/ui";
import { labelTree, mbox, type InboxType, type LabelNode, type MailPrefs, type ReadingPane, type Vacation } from "./settings/mailboxApi";
import { useMailPrefs } from "./settings/prefs";
import { AiQuickSettings } from "./ai/organize/AiQuickSettings";
import { intlLocale } from "../lib/i18n";
import { t as tGlobal, useT, type MailKey } from "./i18n";

// ---------- Labels in the sidebar ----------

const COLLAPSE_KEY = "rustmail.labels.collapsed";

/** Is it shown in the sidebar? Respects "hide" and "only if unread" (also if a child matches). */
function visible(n: LabelNode, activeId: string | null): boolean {
  const v = n.label.visibility ?? "show";
  const self = n.label.id === activeId || v === "show" || (v === "unread" && (n.label.unread ?? 0) > 0);
  return self || n.children.some((c) => visible(c, activeId));
}

export function LabelNav({ labels, activeId, onEdit }: { labels: Label[]; activeId: string | null; onEdit: (l: Label) => void }) {
  const t = useT();
  const [collapsed, setCollapsed] = useState<Set<string>>(() => {
    try {
      return new Set(JSON.parse(localStorage.getItem(COLLAPSE_KEY) ?? "[]") as string[]);
    } catch {
      return new Set();
    }
  });
  const toggle = (id: string) =>
    setCollapsed((c) => {
      const n = new Set(c);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      localStorage.setItem(COLLAPSE_KEY, JSON.stringify([...n]));
      return n;
    });
  const tree = labelTree(labels);
  const hidden = labels.length - countVisible(tree, activeId);

  const render = (nodes: LabelNode[]): JSX.Element[] =>
    nodes
      .filter((n) => visible(n, activeId))
      .map((n) => {
        const kids = n.children.filter((c) => visible(c, activeId));
        const open = !collapsed.has(n.label.id);
        return (
          <li key={n.label.id} className="label-row">
            <NavLink
              to={`/mail/label/${n.label.id}`}
              className={({ isActive }) => `nav-item mset-label-item${isActive ? " active" : ""}${n.label.unread ? " mset-has-unread" : ""}`}
              style={{ paddingLeft: 20 + n.depth * 14 }}
              title={n.label.name}
            >
              <Tag size={18} color={n.label.color ?? undefined} aria-hidden="true" />
              <span className="label-text mset-ellipsis">{n.leaf}</span>
              {!!n.label.unread && (
                <span className="nav-count" aria-label={t("labels.unread", { count: n.label.unread })}>
                  {n.label.unread}
                </span>
              )}
            </NavLink>
            {kids.length > 0 && (
              <button
                type="button"
                className="icon-btn small mset-label-toggle"
                style={{ left: 2 + n.depth * 14 }}
                aria-label={open ? t("labels.collapse", { name: n.label.name }) : t("labels.expand", { name: n.label.name })}
                aria-expanded={open}
                onClick={() => toggle(n.label.id)}
              >
                {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
              </button>
            )}
            <button type="button" className="icon-btn small label-del" aria-label={t("labels.editNamed", { name: n.label.name })} title={t("labels.edit")} onClick={() => onEdit(n.label)}>
              <Pencil size={14} />
            </button>
            {kids.length > 0 && open && <ul className="nav-list">{render(kids)}</ul>}
          </li>
        );
      });

  return (
    <>
      <ul className="nav-list">{render(tree)}</ul>
      {hidden > 0 && (
        <Link to="/mail/settings/etiquetas" className="nav-item mset-manage-labels">
          <span className="label-text muted small">{t("labels.manageHidden", { count: hidden })}</span>
        </Link>
      )}
    </>
  );
}

function countVisible(nodes: LabelNode[], activeId: string | null): number {
  return nodes.reduce((acc, n) => acc + (visible(n, activeId) ? 1 + countVisible(n.children, activeId) : 0), 0);
}

// ---------- Settings button and quick settings ----------

export function MailSettingsButton() {
  const t = useT();
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => {
    setOpen(false);
    btn.current?.focus();
  }, []);
  return (
    <>
      <button
        ref={btn}
        type="button"
        className={`icon-btn${open ? " active" : ""}`}
        aria-label={t("word.settings")}
        title={t("word.settings")}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        <Settings size={22} />
      </button>
      {open && <QuickSettings onClose={close} />}
    </>
  );
}

function QuickSettings({ onClose }: { onClose: () => void }) {
  const { prefs, update } = useMailPrefs();
  const toast = useToast();
  const t = useT();
  const panel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    panel.current?.querySelector<HTMLElement>("a, button, input")?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const set = (patch: Partial<MailPrefs>) => void update(patch).catch((e) => toast(e instanceof Error ? e.message : tGlobal("qs.saveFailed")));

  const group = <T extends string>(name: string, legend: MailKey, value: T, options: { value: T; label: MailKey | "word.none" }[], key: keyof MailPrefs) => (
    <fieldset className="mset-qs-group">
      <legend>{t(legend)}</legend>
      {options.map((o) => (
        <label key={o.value} className="mset-radio">
          <input type="radio" name={name} checked={value === o.value} onChange={() => set({ [key]: o.value } as Partial<MailPrefs>)} />
          <span>{t(o.label)}</span>
        </label>
      ))}
    </fieldset>
  );

  return (
    <>
      <div className="mset-qs-backdrop" onClick={onClose} aria-hidden="true" />
      <div className="mset-qs" role="dialog" aria-modal="false" aria-labelledby="mset-qs-title" ref={panel}>
        <div className="mset-qs-head">
          <h2 id="mset-qs-title">{t("qs.title")}</h2>
          <IconButton label={t("action.close")} onClick={onClose}>
            <X size={20} />
          </IconButton>
        </div>
        <Link to="/mail/settings/general" className="btn outline mset-qs-all" onClick={onClose}>
          {t("qs.all")}
        </Link>
        {group("qs_density", "qs.density", prefs.density, [
          { value: "default", label: "qs.density.default" },
          { value: "comfortable", label: "qs.density.comfortable" },
          { value: "compact", label: "qs.density.compact" },
        ], "density")}
        {group<InboxType>("qs_inbox", "qs.inboxType", prefs.inbox_type, [
          { value: "default", label: "qs.inbox.default" },
          { value: "important_first", label: "qs.inbox.importantFirst" },
          { value: "unread_first", label: "qs.inbox.unreadFirst" },
          { value: "starred_first", label: "qs.inbox.starredFirst" },
        ], "inbox_type")}
        {group<ReadingPane>("qs_pane", "qs.pane", prefs.reading_pane, [
          { value: "none", label: "qs.pane.none" },
          { value: "right", label: "qs.pane.right" },
          { value: "below", label: "qs.pane.below" },
        ], "reading_pane")}
        <p className="muted small mset-qs-hint">{t("qs.paneHint")}</p>
        <fieldset className="mset-qs-group">
          <legend>{t("qs.conversations")}</legend>
          <label className="mset-check">
            <input type="checkbox" checked={prefs.conversation_view} onChange={(e) => set({ conversation_view: e.target.checked })} />
            <span>{t("qs.conversationView")}</span>
          </label>
        </fieldset>
        <AiQuickSettings />
      </div>
    </>
  );
}

// ---------- Auto-reply notice ----------

export function VacationBanner() {
  const [state, setState] = useState<{ vacation: Vacation; active: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const t = useT();
  const load = useCallback(() => {
    mbox.vacation().then(setState).catch(() => {});
  }, []);
  useEffect(load, [load]);
  if (!state?.active) return null;
  const v = state.vacation;
  const end = async () => {
    setBusy(true);
    try {
      setState(await mbox.saveVacation({ ...v, enabled: false }));
      toast(tGlobal("vacation.ended"));
    } catch (e) {
      toast(e instanceof Error ? e.message : tGlobal("vacation.endFailed"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="mset-banner" role="status">
      <Palmtree size={18} aria-hidden="true" />
      <span className="mset-banner-text">
        {v.ends_at
          ? t("vacation.onUntil", { date: new Date((v.ends_at - 1) * 1000).toLocaleDateString(intlLocale(), { day: "numeric", month: "long" }) })
          : t("vacation.on")}
        {v.subject ? t("vacation.subject", { subject: v.subject }) : null}
      </span>
      <span className="mset-banner-actions">
        <Link to="/mail/settings/respuesta-automatica" className="btn text small">
          {t("word.settings")}
        </Link>
        <button type="button" className="btn text small" disabled={busy} onClick={() => void end()}>
          {t("vacation.endNow")}
        </button>
      </span>
    </div>
  );
}
