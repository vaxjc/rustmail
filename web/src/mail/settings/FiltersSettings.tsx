// Pestaña «Filtros y direcciones bloqueadas».
import { useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { Ban, Filter, Pencil, Plus, Trash2 } from "lucide-react";
import type { Label } from "../../api";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton } from "../../lib/ui";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { LabelDialog } from "./LabelDialog";
import {
  criteriaFromSearch, flattenTree, labelTree, mbox,
  type Blocked, type FilterActions, type FilterCriteria, type Forwarding, type MailFilter,
} from "./mailboxApi";

const MB = 1024 * 1024;

export function describeCriteria(c: FilterCriteria): string {
  const parts: string[] = [];
  if (c.from) parts.push(`De: ${c.from}`);
  if (c.to) parts.push(`Para: ${c.to}`);
  if (c.subject) parts.push(`Asunto: ${c.subject}`);
  if (c.has_words) parts.push(`Contiene: ${c.has_words}`);
  if (c.not_words) parts.push(`No contiene: ${c.not_words}`);
  if (c.has_attachment) parts.push("Con archivos adjuntos");
  if (c.size_op && c.size_bytes) parts.push(`Tamaño ${c.size_op === "larger" ? "mayor" : "menor"} que ${fmtSize(c.size_bytes)}`);
  return parts.join(" · ");
}

export function describeActions(a: FilterActions, labels: Label[]): string {
  const parts: string[] = [];
  if (a.archive) parts.push("Saltar Recibidos (archivar)");
  if (a.mark_read) parts.push("Marcar como leído");
  if (a.star) parts.push("Destacar");
  if (a.label_id) parts.push(`Etiquetar «${labels.find((l) => l.id === a.label_id)?.name ?? "etiqueta eliminada"}»`);
  if (a.forward_to) parts.push(`Reenviar a ${a.forward_to}`);
  if (a.delete) parts.push("Eliminar");
  if (a.never_spam) parts.push("No enviar nunca a Spam");
  if (a.important) parts.push("Marcar como importante");
  return parts.join(" · ");
}

function fmtSize(b: number) {
  return b >= MB ? `${+(b / MB).toFixed(1)} MB` : `${Math.round(b / 1024)} KB`;
}

export function FiltersSettings() {
  const filters = useApi(() => mbox.filters(), []);
  const labels = useApi(() => mbox.labels(), []);
  const [params, setParams] = useSearchParams();
  const [editing, setEditing] = useState<MailFilter | { criteria: FilterCriteria } | null>(null);
  const [deleting, setDeleting] = useState<MailFilter | null>(null);
  const toast = useToast();
  const allLabels = labels.data?.labels ?? [];

  // Atajos de entrada: ?q=<búsqueda> («Crear filtro con esta búsqueda») y ?from=<dirección> («Filtrar mensajes como este»).
  useEffect(() => {
    const q = params.get("q");
    const from = params.get("from");
    if (q === null && from === null) return;
    setEditing({ criteria: q !== null ? criteriaFromSearch(q) : { from: from ?? "" } });
    const p = new URLSearchParams(params);
    p.delete("q");
    p.delete("from");
    setParams(p, { replace: true });
  }, [params, setParams]);

  const list = filters.data?.filters ?? [];
  return (
    <div className="mset-section">
      <div className="mset-section-head">
        <div>
          <h2>Filtros</h2>
          <p className="muted small">Se aplican al correo entrante, en el momento en que llega.</p>
        </div>
        <button type="button" className="btn primary" onClick={() => setEditing({ criteria: {} })}>
          <Plus size={16} /> Crear filtro
        </button>
      </div>
      {filters.error && <ErrorBox error={filters.error} onRetry={() => void filters.reload()} />}
      {filters.loading && !filters.data ? (
        <Loading />
      ) : list.length === 0 ? (
        <EmptyState icon={<Filter size={28} />} title="No tienes filtros">
          Crea uno aquí, desde una búsqueda («Crear filtro con esta búsqueda») o desde un mensaje («Filtrar mensajes como este»).
        </EmptyState>
      ) : (
        <ul className="mset-list" aria-label="Filtros">
          {list.map((f) => (
            <li key={f.id} className="mset-list-row">
              <div className="mset-filter-desc">
                <div>
                  <span className="muted small">Si </span>
                  {describeCriteria(f.criteria)}
                </div>
                <div className="muted small">Entonces: {describeActions(f.actions, allLabels)}</div>
              </div>
              <div className="mset-list-actions">
                <IconButton label="Editar filtro" onClick={() => setEditing(f)}>
                  <Pencil size={18} />
                </IconButton>
                <IconButton label="Eliminar filtro" onClick={() => setDeleting(f)}>
                  <Trash2 size={18} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}

      <BlockedSection />

      {editing && (
        <FilterDialog
          initial={editing}
          labels={allLabels}
          onLabelsChanged={() => void labels.reload()}
          onClose={() => setEditing(null)}
          onSaved={(applied, wasNew) => {
            setEditing(null);
            toast(`${wasNew ? "Filtro creado" : "Filtro guardado"}${applied ? `. Aplicado a ${applied === 1 ? "una conversación" : `${applied} conversaciones`}` : ""}`);
            void filters.reload();
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title="Eliminar filtro"
          confirmLabel="Eliminar"
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await mbox.deleteFilter(deleting.id);
            toast("Filtro eliminado");
            void filters.reload();
          }}
        >
          <p>¿Eliminar el filtro «{describeCriteria(deleting.criteria)}»? Los mensajes ya filtrados no cambian.</p>
        </ConfirmDialog>
      )}
    </div>
  );
}

function FilterDialog({
  initial,
  labels,
  onLabelsChanged,
  onClose,
  onSaved,
}: {
  initial: MailFilter | { criteria: FilterCriteria };
  labels: Label[];
  onLabelsChanged: () => void;
  onClose: () => void;
  onSaved: (applied: number, wasNew: boolean) => void;
}) {
  const existing = "id" in initial ? initial : null;
  const [c, setC] = useState<FilterCriteria>(initial.criteria);
  const [a, setA] = useState<FilterActions>(existing?.actions ?? {});
  const [sizeMb, setSizeMb] = useState(initial.criteria.size_bytes ? String(+(initial.criteria.size_bytes / MB).toFixed(2)) : "");
  const [step, setStep] = useState<1 | 2>(1);
  const [applyExisting, setApplyExisting] = useState(false);
  const [preview, setPreview] = useState<{ count: number; threads: { id: string; subject: string | null }[] } | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [newLabel, setNewLabel] = useState(false);
  const fwd = useApi<Forwarding | null>(() => mbox.forwarding().catch(() => null), []);
  const verified = (fwd.data?.addresses ?? []).filter((x) => x.status === "verified");

  const criteria: FilterCriteria = useMemo(() => {
    const mb = parseFloat(sizeMb.replace(",", "."));
    const out: FilterCriteria = {};
    for (const k of ["from", "to", "subject", "has_words", "not_words"] as const) if (c[k]?.trim()) out[k] = c[k]!.trim();
    if (c.has_attachment) out.has_attachment = true;
    if (c.size_op && mb > 0) {
      out.size_op = c.size_op;
      out.size_bytes = Math.round(mb * MB);
    }
    return out;
  }, [c, sizeMb]);
  const hasCriteria = Object.keys(criteria).length > 0;
  const hasActions = Object.values(a).some((v) => v === true || (typeof v === "string" && v));

  const next = async () => {
    if (!hasCriteria) return setErr("Indica al menos un criterio.");
    setErr(null);
    setBusy(true);
    try {
      setPreview(await mbox.previewFilter(criteria));
      setStep(2);
    } catch (e) {
      setErr(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const save = async () => {
    if (!hasActions) return setErr("Elige al menos una acción.");
    setErr(null);
    setBusy(true);
    const body = { criteria, actions: a, apply_existing: applyExisting };
    try {
      const r = existing ? await mbox.updateFilter(existing.id, body) : await mbox.createFilter(body);
      onSaved(r.applied, !existing);
    } catch (e) {
      setErr(errMsg(e, "No se pudo guardar el filtro"));
      setBusy(false);
    }
  };

  const text = (k: "from" | "to" | "subject" | "has_words" | "not_words", label: string, placeholder?: string) => (
    <label className="field">
      <span>{label}</span>
      <input value={c[k] ?? ""} placeholder={placeholder} onChange={(e) => setC({ ...c, [k]: e.target.value })} />
    </label>
  );
  const check = (k: keyof FilterActions, label: string) => (
    <label className="mset-check">
      <input type="checkbox" checked={!!a[k]} onChange={(e) => setA({ ...a, [k]: e.target.checked })} />
      <span>{label}</span>
    </label>
  );

  return (
    <Dialog
      title={existing ? "Editar filtro" : step === 1 ? "Crear filtro" : "Cuando llegue un mensaje que coincida…"}
      onClose={onClose}
      width={540}
      footer={
        step === 1 ? (
          <>
            <button type="button" className="btn text" onClick={onClose}>
              Cancelar
            </button>
            <button type="button" className="btn primary" disabled={busy || !hasCriteria} onClick={() => void next()}>
              {busy ? "Buscando…" : "Continuar"}
            </button>
          </>
        ) : (
          <>
            <button type="button" className="btn text" onClick={() => setStep(1)}>
              Atrás
            </button>
            <button type="button" className="btn primary" disabled={busy || !hasActions} onClick={() => void save()}>
              {busy ? "Guardando…" : existing ? "Guardar filtro" : "Crear filtro"}
            </button>
          </>
        )
      }
    >
      {step === 1 ? (
        <div className="mset-form">
          {text("from", "De", "persona@ejemplo.com, @dominio.com")}
          {text("to", "Para")}
          {text("subject", "Asunto")}
          {text("has_words", "Contiene las palabras", "Usa OR para alternativas y comillas para frases")}
          {text("not_words", "No contiene")}
          <div className="mset-size">
            <span className="mset-size-label">Tamaño</span>
            <select className="mset-select" value={c.size_op ?? ""} onChange={(e) => setC({ ...c, size_op: (e.target.value || null) as FilterCriteria["size_op"] })} aria-label="Condición de tamaño">
              <option value="">Cualquiera</option>
              <option value="larger">mayor que</option>
              <option value="smaller">menor que</option>
            </select>
            <input
              type="number"
              min="0"
              step="0.1"
              inputMode="decimal"
              value={sizeMb}
              disabled={!c.size_op}
              onChange={(e) => setSizeMb(e.target.value)}
              aria-label="Tamaño en MB"
            />
            <span>MB</span>
          </div>
          <label className="mset-check">
            <input type="checkbox" checked={!!c.has_attachment} onChange={(e) => setC({ ...c, has_attachment: e.target.checked })} />
            <span>Con archivos adjuntos</span>
          </label>
        </div>
      ) : (
        <div className="mset-form">
          {preview && (
            <p className="mset-note">
              {preview.count === 0
                ? "Ninguna conversación actual coincide con estos criterios."
                : `${preview.count === 1 ? "Una conversación coincide" : `${preview.count} conversaciones coinciden`} con estos criterios, p. ej. «${preview.threads[0]?.subject || "(sin asunto)"}».`}
            </p>
          )}
          {check("archive", "Saltar Recibidos (archivar)")}
          {check("mark_read", "Marcar como leído")}
          {check("star", "Destacar")}
          <div className="mset-inline">
            <label className="mset-check">
              <input type="checkbox" checked={!!a.label_id} onChange={(e) => setA({ ...a, label_id: e.target.checked ? labels[0]?.id ?? null : null })} disabled={!labels.length && !a.label_id} />
              <span>Aplicar la etiqueta</span>
            </label>
            <select
              className="mset-select"
              value={a.label_id ?? ""}
              onChange={(e) => (e.target.value === "__new" ? setNewLabel(true) : setA({ ...a, label_id: e.target.value || null }))}
              aria-label="Etiqueta que aplicar"
            >
              <option value="">Elegir etiqueta…</option>
              {flattenTree(labelTree(labels)).map((n) => (
                <option key={n.label.id} value={n.label.id}>
                  {"  ".repeat(n.depth)}
                  {n.leaf}
                </option>
              ))}
              <option value="__new">Nueva etiqueta…</option>
            </select>
          </div>
          <div className="mset-inline">
            <label className="mset-check">
              <input type="checkbox" checked={!!a.forward_to} onChange={(e) => setA({ ...a, forward_to: e.target.checked ? verified[0]?.address ?? "" : null })} />
              <span>Reenviar a</span>
            </label>
            {verified.length ? (
              <select className="mset-select" value={a.forward_to ?? ""} onChange={(e) => setA({ ...a, forward_to: e.target.value || null })} aria-label="Dirección de reenvío">
                <option value="">Elegir dirección…</option>
                {verified.map((x) => (
                  <option key={x.id} value={x.address}>
                    {x.address}
                  </option>
                ))}
              </select>
            ) : (
              <input
                type="email"
                value={a.forward_to ?? ""}
                placeholder="compañero@tu-dominio"
                onChange={(e) => setA({ ...a, forward_to: e.target.value })}
                aria-label="Dirección de reenvío"
              />
            )}
          </div>
          {a.forward_to !== undefined && a.forward_to !== null && (
            <p className="muted small mset-indent">Solo direcciones de tu organización o direcciones confirmadas en la pestaña Reenvío.</p>
          )}
          {check("delete", "Eliminar (mover a la papelera)")}
          {check("never_spam", "No enviar nunca a Spam")}
          {check("important", "Marcar siempre como importante")}
          {preview && preview.count > 0 && (
            <label className="mset-check mset-apply">
              <input type="checkbox" checked={applyExisting} onChange={(e) => setApplyExisting(e.target.checked)} />
              <span>
                Aplicar también a {preview.count === 1 ? "la conversación que coincide" : `las ${preview.count} conversaciones que coinciden`}
                {a.forward_to ? " (no se reenvían los mensajes existentes)" : ""}
              </span>
            </label>
          )}
        </div>
      )}
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {newLabel && (
        <LabelDialog
          labels={labels}
          onClose={() => setNewLabel(false)}
          onSaved={(l) => {
            setNewLabel(false);
            setA((x) => ({ ...x, label_id: l.id }));
            onLabelsChanged();
          }}
        />
      )}
    </Dialog>
  );
}

function BlockedSection() {
  const { data, error, loading, reload } = useApi(() => mbox.blocked(), []);
  const [addr, setAddr] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [unblocking, setUnblocking] = useState<Blocked | null>(null);
  const toast = useToast();
  const list = data?.blocked ?? [];

  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!addr.trim()) return;
    setBusy(true);
    setErr(null);
    try {
      const r = await mbox.block(addr.trim(), true);
      toast(r.moved ? `Bloqueado. ${r.moved === 1 ? "Un mensaje movido" : `${r.moved} mensajes movidos`} a Spam.` : "Dirección bloqueada");
      setAddr("");
      void reload();
    } catch (e2) {
      setErr(errMsg(e2, "No se pudo bloquear"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mset-subsection">
      <h2>Direcciones bloqueadas</h2>
      <p className="muted small">Los mensajes de estas direcciones (o de dominios enteros, escritos como @dominio.com) van directamente a Spam.</p>
      <form className="mset-add-row" onSubmit={(e) => void add(e)}>
        <input type="text" value={addr} onChange={(e) => setAddr(e.target.value)} placeholder="persona@ejemplo.com o @ejemplo.com" aria-label="Dirección o dominio que bloquear" />
        <button type="submit" className="btn outline" disabled={busy || !addr.trim()}>
          <Ban size={16} /> Bloquear
        </button>
      </form>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {loading && !data ? (
        <Loading />
      ) : list.length === 0 ? (
        <p className="muted small mset-empty-line">No has bloqueado ninguna dirección.</p>
      ) : (
        <ul className="mset-list" aria-label="Direcciones bloqueadas">
          {list.map((b) => (
            <li key={b.id} className="mset-list-row">
              <span className="mset-ellipsis">{b.address}</span>
              <button type="button" className="btn text small" onClick={() => setUnblocking(b)}>
                Desbloquear
              </button>
            </li>
          ))}
        </ul>
      )}
      {unblocking && (
        <ConfirmDialog
          title="Desbloquear"
          confirmLabel="Desbloquear"
          onClose={() => setUnblocking(null)}
          onConfirm={async () => {
            await mbox.unblock(unblocking.id);
            toast(`${unblocking.address} desbloqueado`);
            void reload();
          }}
        >
          <p>Los mensajes nuevos de {unblocking.address} volverán a llegar a Recibidos. Los que ya están en Spam no se mueven.</p>
        </ConfirmDialog>
      )}
    </div>
  );
}
