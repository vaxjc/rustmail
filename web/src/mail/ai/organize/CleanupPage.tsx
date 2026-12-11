// Vista «Limpieza»: remitentes de boletines y correo masivo que se acumulan en Recibidos, con archivar todo,
// crear filtro (por fila o en bloque) y «Deshacer».
import { useCallback, useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Archive, Check, Filter, RotateCw, Search } from "lucide-react";
import { api } from "../../../api";
import { Avatar } from "../../../lib/ui";
import { useToast } from "../../../lib/toast";
import { useRealtime } from "../../../lib/realtime";
import { listDate } from "../../../lib/format";
import { organize, type CleanupSender } from "./organizeApi";
import { PageHead, RowMenu, SkeletonRows } from "./AiUi";

/** Conversaciones de Recibidos de un remitente (para poder deshacer). Como mucho 500. */
async function inboxThreadsFrom(address: string): Promise<string[]> {
  const ids: string[] = [];
  let cursor: number | null = null;
  for (let page = 0; page < 5; page++) {
    const r = await api.threads({ folder: "inbox", q: `from:${address}`, cursor, limit: 100 });
    ids.push(...r.threads.map((t) => t.id));
    if (r.next_cursor === null) break;
    cursor = r.next_cursor;
  }
  return ids;
}

const plural = (n: number, one: string, many: string) => (n === 1 ? `1 ${one}` : `${n} ${many}`);

export function CleanupPage({ onChanged }: { onChanged: () => void }) {
  const toast = useToast();
  const navigate = useNavigate();
  const [senders, setSenders] = useState<CleanupSender[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const load = useCallback(
    () =>
      organize
        .cleanup()
        .then((r) => {
          setSenders(r.senders);
          setError(null);
          setSelected((s) => new Set([...s].filter((a) => r.senders.some((x) => x.address === a))));
        })
        .catch((e) => setError(e instanceof Error ? e.message : "No se pudo cargar")),
    [],
  );
  useEffect(() => {
    void load();
  }, [load]);
  useRealtime("mail_changed", () => void load());

  const max = useMemo(() => Math.max(1, ...(senders ?? []).map((s) => s.count)), [senders]);
  const total = (senders ?? []).reduce((a, s) => a + s.count, 0);
  const unread = (senders ?? []).reduce((a, s) => a + s.unread, 0);

  const markBusy = (addrs: string[], on: boolean) =>
    setBusy((b) => {
      const n = new Set(b);
      addrs.forEach((a) => (on ? n.add(a) : n.delete(a)));
      return n;
    });
  const hide = (addrs: string[]) => {
    setSenders((l) => l?.filter((s) => !addrs.includes(s.address)) ?? null);
    setSelected((s) => new Set([...s].filter((a) => !addrs.includes(a))));
  };

  const restore = async (ids: string[], filters: string[] = []) => {
    try {
      await Promise.all(filters.map((f) => organize.deleteFilter(f)));
      if (ids.length) await api.threadActions(ids, "inbox");
      toast("Deshecho");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo deshacer");
    } finally {
      onChanged();
      void load();
    }
  };

  const archive = async (list: CleanupSender[]) => {
    const addrs = list.map((s) => s.address);
    markBusy(addrs, true);
    try {
      const ids = (await Promise.all(addrs.map(inboxThreadsFrom))).flat();
      let threads = 0;
      for (const a of addrs) threads += (await organize.archiveSender(a)).threads;
      hide(addrs);
      toast(
        list.length === 1 ? `${plural(threads, "conversación archivada", "conversaciones archivadas")} de ${list[0].name || list[0].address}` : `${plural(threads, "conversación archivada", "conversaciones archivadas")} de ${list.length} remitentes`,
        ids.length ? { label: "Deshacer", run: () => void restore([...new Set(ids)]) } : undefined,
        { duration: 8000 },
      );
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo archivar");
      void load();
    } finally {
      markBusy(addrs, false);
    }
  };

  const filter = async (list: CleanupSender[]) => {
    const addrs = list.map((s) => s.address);
    markBusy(addrs, true);
    const made: string[] = [];
    try {
      const ids = (await Promise.all(addrs.map(inboxThreadsFrom))).flat();
      for (const a of addrs) made.push((await organize.createArchiveFilter(a)).filter.id);
      hide(addrs);
      toast(
        list.length === 1 ? `Filtro creado: lo nuevo de ${list[0].address} se archivará solo` : `${list.length} filtros creados: lo nuevo de esos remitentes se archivará solo`,
        { label: "Deshacer", run: () => void restore([...new Set(ids)], made) },
        { duration: 8000 },
      );
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo crear el filtro");
      void load();
    } finally {
      markBusy(addrs, false);
    }
  };

  const toggle = (a: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(a)) n.delete(a);
      else n.add(a);
      return n;
    });
  const allOn = !!senders?.length && selected.size === senders.length;
  const chosen = (senders ?? []).filter((s) => selected.has(s.address));

  return (
    <div className="aio-page">
      <div className="aio-scroll">
        <PageHead
          title="Limpieza"
          subtitle={
            senders && senders.length > 0 ? (
              <>
                <b>{plural(senders.length, "remitente masivo", "remitentes masivos")}</b> · {plural(total, "correo", "correos")} en Recibidos
                {unread ? ` · ${unread} sin leer` : ""}
              </>
            ) : (
              "Boletines y correo masivo que se acumulan en Recibidos."
            )
          }
          actions={
            <button type="button" className="btn outline small" onClick={() => void load()}>
              <RotateCw size={15} aria-hidden="true" /> Actualizar
            </button>
          }
        />

        {error ? (
          <div className="aio-callout warn" role="alert">
            {error}{" "}
            <button type="button" className="btn text small" onClick={() => void load()}>
              Reintentar
            </button>
          </div>
        ) : senders === null ? (
          <div className="aio-panel">
            <SkeletonRows n={5} />
          </div>
        ) : senders.length === 0 ? (
          <div className="aio-empty">
            <span className="aio-empty-icon" aria-hidden="true">
              <Check size={26} />
            </span>
            <strong>Todo limpio</strong>
            <span className="muted">No hay boletines acumulados en Recibidos.</span>
          </div>
        ) : (
          <div className="aio-panel">
            <div className={`aio-bulk${selected.size ? " on" : ""}`}>
              <label className="aio-check" title={allOn ? "Quitar la selección" : "Seleccionar todos"}>
                <input
                  type="checkbox"
                  checked={allOn}
                  ref={(el) => {
                    if (el) el.indeterminate = selected.size > 0 && !allOn;
                  }}
                  onChange={() => setSelected(allOn ? new Set() : new Set(senders.map((s) => s.address)))}
                  aria-label="Seleccionar todos los remitentes"
                />
              </label>
              {selected.size ? (
                <>
                  <span className="aio-bulk-n">{selected.size} seleccionados</span>
                  <span className="aio-bulk-actions">
                    <button type="button" className="btn outline small" disabled={busy.size > 0} onClick={() => void archive(chosen)}>
                      <Archive size={15} aria-hidden="true" /> Archivar todo
                    </button>
                    <button type="button" className="btn text small" disabled={busy.size > 0} onClick={() => void filter(chosen)}>
                      <Filter size={15} aria-hidden="true" /> Crear filtros
                    </button>
                  </span>
                </>
              ) : (
                <span className="muted small aio-bulk-hint">Detectados por sus cabeceras de lista y de baja. Más mensajes primero.</span>
              )}
            </div>
            <ul className="aio-rows" aria-label="Remitentes masivos">
              {senders.map((s) => {
                const name = s.name || s.address.split("@")[0];
                const isBusy = busy.has(s.address);
                const actions = [
                  { label: "Archivar todo", icon: <Archive size={16} />, run: () => void archive([s]), disabled: isBusy },
                  { label: "Crear filtro", icon: <Filter size={16} />, run: () => void filter([s]), disabled: isBusy },
                  { label: "Ver correos", icon: <Search size={16} />, run: () => navigate(`/mail/inbox?q=${encodeURIComponent(`from:${s.address}`)}`) },
                ];
                return (
                  <li key={s.address} className={`aio-row aio-sender${selected.has(s.address) ? " sel" : ""}${isBusy ? " busy" : ""}`} onClick={() => toggle(s.address)}>
                    <label className="aio-check" onClick={(e) => e.stopPropagation()}>
                      <input type="checkbox" checked={selected.has(s.address)} onChange={() => toggle(s.address)} aria-label={`Seleccionar ${name}`} />
                    </label>
                    <Avatar name={name} size={36} />
                    <div className="aio-row-main">
                      <span className="aio-row-top">
                        <span className="aio-row-name">{name}</span>
                        <span className="aio-row-date">{listDate(s.last_at)}</span>
                      </span>
                      <span className="aio-row-sub">{s.address}</span>
                      <span className="aio-volume">
                        <span className="aio-vbar" aria-hidden="true">
                          <span style={{ width: `${Math.max(6, (s.count / max) * 100)}%` }} />
                        </span>
                        <span className="aio-volume-text">
                          {plural(s.count, "correo", "correos")}
                          {s.unread ? <span className="aio-unread"> · {s.unread} sin leer</span> : null}
                        </span>
                      </span>
                    </div>
                    <div className="aio-row-actions" onClick={(e) => e.stopPropagation()}>
                      <button type="button" className="btn outline small" disabled={isBusy} onClick={() => void archive([s])}>
                        <Archive size={15} aria-hidden="true" /> Archivar todo
                      </button>
                      <button type="button" className="btn text small" disabled={isBusy} onClick={() => void filter([s])}>
                        <Filter size={15} aria-hidden="true" /> Crear filtro
                      </button>
                    </div>
                    <RowMenu label={`Acciones para ${name}`} actions={actions} />
                  </li>
                );
              })}
            </ul>
          </div>
        )}
        <p className="muted small aio-foot">«Crear filtro» archiva lo que ya hay y hace que lo nuevo de ese remitente se salte Recibidos. Puedes revisarlo en Configuración → Filtros.</p>
      </div>
    </div>
  );
}
