// "RustMail AI" section of the mail sidebar: Today's summary, Follow-ups and Cleanup.
import { useState, type JSX } from "react";
import { NavLink } from "react-router-dom";
import { ChevronDown, ChevronRight, Eraser, Hourglass, Newspaper } from "lucide-react";
import { AiIcon } from "../../../lib/AiIcon";
import type { AiStatus } from "./organizeApi";
import { useFollowupCount } from "./hooks";
import { AI_BASE, type AiView } from "./AiUi";
import { useT } from "../ai.i18n";

const COLLAPSE_KEY = "rustmail.ai.nav.collapsed";

export function AiNav({ status, active }: { status: AiStatus | null; active: AiView | null }) {
  const t = useT();
  const on = !!status?.available;
  const triage = on && !!status?.features.triage;
  const digest = on && !!status?.features.digest;
  const followups = useFollowupCount(triage);
  const [collapsed, setCollapsed] = useState(() => {
    try {
      return localStorage.getItem(COLLAPSE_KEY) === "1";
    } catch {
      return false;
    }
  });
  if (!on) return null;
  const toggle = () => {
    setCollapsed((c) => {
      try {
        localStorage.setItem(COLLAPSE_KEY, c ? "0" : "1");
      } catch {
        /* no local storage */
      }
      return !c;
    });
  };
  const items: { id: AiView; name: string; icon: JSX.Element; count?: number; show: boolean }[] = [
    { id: "resumen", name: t("nav.digest"), icon: <Newspaper size={18} />, show: digest },
    { id: "seguimiento", name: t("nav.followups"), icon: <Hourglass size={18} />, count: followups, show: triage },
    { id: "limpieza", name: t("nav.cleanup"), icon: <Eraser size={18} />, show: true },
  ];
  return (
    <div className="aio-nav">
      <button type="button" className="nav-section aio-nav-head" aria-expanded={!collapsed} aria-controls="aio-nav-list" onClick={toggle} title={t("brand")}>
        <AiIcon size={16} className="aio-spark" aria-hidden="true" />
        <span className="label-text">{t("brand")}</span>
        <span className="label-text aio-nav-chev" aria-hidden="true">
          {collapsed ? <ChevronRight size={16} /> : <ChevronDown size={16} />}
        </span>
      </button>
      {!collapsed && (
        <ul className="nav-list" id="aio-nav-list">
          {items
            .filter((i) => i.show)
            .map((i) => (
              <li key={i.id}>
                <NavLink to={`${AI_BASE}/${i.id}`} className={() => `nav-item${active === i.id ? " active" : ""}`} title={i.name}>
                  {i.icon}
                  <span className="label-text">{i.name}</span>
                  {!!i.count && (
                    <span className="nav-count aio-nav-badge" aria-label={t("nav.pending", { count: i.count })}>
                      {i.count}
                    </span>
                  )}
                </NavLink>
              </li>
            ))}
        </ul>
      )}
    </div>
  );
}
