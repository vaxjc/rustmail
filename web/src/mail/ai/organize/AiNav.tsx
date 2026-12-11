// Sección «RustMail IA» de la barra lateral del correo: Resumen de hoy, Seguimiento y Limpieza.
import { useState } from "react";
import { NavLink } from "react-router-dom";
import { ChevronDown, ChevronRight, Eraser, Hourglass, Newspaper } from "lucide-react";
import { AiIcon } from "../../../lib/AiIcon";
import type { AiStatus } from "./organizeApi";
import { useFollowupCount } from "./hooks";
import { AI_BASE, type AiView } from "./AiUi";

const COLLAPSE_KEY = "rustmail.ai.nav.collapsed";

export function AiNav({ status, active }: { status: AiStatus | null; active: AiView | null }) {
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
        /* sin almacenamiento local */
      }
      return !c;
    });
  };
  const items: { id: AiView; name: string; icon: JSX.Element; count?: number; show: boolean }[] = [
    { id: "resumen", name: "Resumen de hoy", icon: <Newspaper size={18} />, show: digest },
    { id: "seguimiento", name: "Seguimiento", icon: <Hourglass size={18} />, count: followups, show: triage },
    { id: "limpieza", name: "Limpieza", icon: <Eraser size={18} />, show: true },
  ];
  return (
    <div className="aio-nav">
      <button type="button" className="nav-section aio-nav-head" aria-expanded={!collapsed} aria-controls="aio-nav-list" onClick={toggle} title="RustMail IA">
        <AiIcon size={16} className="aio-spark" aria-hidden="true" />
        <span className="label-text">RustMail IA</span>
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
                    <span className="nav-count aio-nav-badge" aria-label={`${i.count} pendientes`}>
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
