// Meet → Transcripts: the calls the user can read, and the analysis templates (built-in, the
// organization's and their own).
import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { ArrowLeft, Building2, Loader2, Pencil, Plus, Trash2, User, X } from "lucide-react";
import { AppShell } from "../shell/AppShell";
import { usePageTitle } from "../admin/common";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { Dialog, IconButton, Spinner } from "../lib/ui";
import { formatDateTime } from "../lib/i18n";
import { clock, transcriptsApi, type Template, type TemplateInput, type TranscriptSummary } from "./transcriptsApi";
import { sectionTitle, templateName } from "./templates";
import { useT, t } from "./transcripts.i18n";
import "./transcripts.css";

export function TranscriptsPage() {
  const tr = useT();
  usePageTitle(tr("list.title"), tr("app.meet"));
  const [items, setItems] = useState<TranscriptSummary[] | null>(null);
  const [templates, setTemplates] = useState<Template[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    transcriptsApi
      .list()
      .then((r) => setItems(r.transcripts))
      .catch((e) => setError(e instanceof Error ? e.message : String(e)));
    transcriptsApi
      .templates()
      .then((r) => setTemplates(r.templates))
      .catch(() => {});
  }, []);
  useEffect(load, [load]);
  // While something is still being processed, refresh now and then.
  const busy = items?.some((i) => i.status !== "ready" || i.analysis_status === "pending");
  useEffect(() => {
    if (!busy) return;
    const id = window.setInterval(load, 5000);
    return () => window.clearInterval(id);
  }, [busy, load]);

  const byId = new Map(templates.map((x) => [x.id, x]));
  return (
    <AppShell app="meet">
      <div className="tx-page">
        <div className="tx-head">
          <Link to="/meet" className="btn text small">
            <ArrowLeft size={16} /> {tr("app.meet")}
          </Link>
          <h1>{tr("list.title")}</h1>
          <p className="muted">{tr("list.subtitle")}</p>
        </div>
        {error && <p className="tx-error">{error}</p>}
        {!items && !error && <Spinner />}
        {items && items.length === 0 && <p className="muted tx-empty">{tr("list.empty")}</p>}
        {items && items.length > 0 && (
          <ul className="tx-list">
            {items.map((i) => (
              <li key={i.id}>
                <Link to={`/meet/transcripts/${i.id}`} className="tx-item">
                  <div className="tx-item-main">
                    <strong>{i.title}</strong>
                    <span className="muted small">
                      {formatDateTime(new Date(i.started_at))} · {clock(i.duration_ms)} · {templateName(tr, byId.get(i.template_id), i.template_id)}
                      {i.speakers?.length ? ` · ${i.speakers.join(", ")}` : ""}
                    </span>
                    {i.summary && <span className="tx-item-summary">{i.summary}</span>}
                  </div>
                  <StatusChip item={i} />
                </Link>
              </li>
            ))}
          </ul>
        )}
        <Templates templates={templates} onChange={load} />
      </div>
    </AppShell>
  );
}

export function StatusChip({ item }: { item: Pick<TranscriptSummary, "status" | "analysis_status"> }) {
  const tr = useT();
  if (item.status === "live")
    return (
      <span className="tx-chip live">
        <span className="rec-dot" aria-hidden /> {tr("status.live")}
      </span>
    );
  if (item.status === "processing" || item.analysis_status === "pending")
    return (
      <span className="tx-chip">
        <Loader2 size={14} className="spin" /> {tr("status.processing")}
      </span>
    );
  if (item.analysis_status === "error") return <span className="tx-chip warn">{tr("status.analysisFailed")}</span>;
  return null;
}

// ---------- Templates ----------

function Templates({ templates, onChange }: { templates: Template[]; onChange: () => void }) {
  const tr = useT();
  const toast = useToast();
  const [editing, setEditing] = useState<Template | "new" | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const del = async (x: Template) => {
    if (!confirm(t("tpl.deleteConfirm", { name: x.name }))) return;
    try {
      await transcriptsApi.deleteTemplate(x.id);
      onChange();
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e));
    }
  };
  const { user } = useAuth();
  return (
    <section className="tx-templates">
      <div className="tx-section-head">
        <h2>{tr("tpl.title")}</h2>
        <button type="button" className="btn outline small" onClick={() => setEditing("new")}>
          <Plus size={16} /> {tr("tpl.new")}
        </button>
      </div>
      <p className="muted small">{tr("tpl.subtitle")}</p>
      <ul className="tx-tpl-list">
        {templates.map((x) => (
          <li key={x.id} className="tx-tpl">
            <button type="button" className="tx-tpl-main" onClick={() => setOpen(open === x.id ? null : x.id)} aria-expanded={open === x.id}>
              <strong>{templateName(tr, x)}</strong>
              <span className="tx-tpl-kind">
                {x.builtin ? tr("tpl.groupBuiltin") : x.org ? (
                  <>
                    <Building2 size={12} /> {tr("tpl.groupOrg")}
                  </>
                ) : (
                  <>
                    <User size={12} /> {tr("tpl.groupMine")}
                  </>
                )}
              </span>
            </button>
            {(x.mine || (x.org && user?.is_admin)) && (
              <span className="tx-tpl-actions">
                <IconButton label={tr("tpl.edit")} onClick={() => setEditing(x)}>
                  <Pencil size={16} />
                </IconButton>
                <IconButton label={tr("tpl.delete")} onClick={() => void del(x)}>
                  <Trash2 size={16} />
                </IconButton>
              </span>
            )}
            {open === x.id && (
              <div className="tx-tpl-body">
                {!x.builtin && x.instructions && <p className="small">{x.instructions}</p>}
                <ul>
                  {x.sections.map((s) => (
                    <li key={s.key} className="small">
                      {sectionTitle(tr, x, s.key)}
                      {!x.builtin && s.hint && <span className="muted"> — {s.hint}</span>}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </li>
        ))}
      </ul>
      {editing && (
        <TemplateDialog
          initial={editing === "new" ? null : editing}
          canShare={!!user?.is_admin}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            onChange();
          }}
        />
      )}
    </section>
  );
}

function TemplateDialog({ initial, canShare, onClose, onSaved }: { initial: Template | null; canShare: boolean; onClose: () => void; onSaved: () => void }) {
  const tr = useT();
  const toast = useToast();
  const [name, setName] = useState(initial?.name ?? "");
  const [instructions, setInstructions] = useState(initial?.instructions ?? "");
  const [sections, setSections] = useState<{ title: string; hint: string }[]>(
    initial?.sections.map((s) => ({ title: s.title, hint: s.hint })) ?? [{ title: "", hint: "" }],
  );
  const [org, setOrg] = useState(initial?.org ?? false);
  const [busy, setBusy] = useState(false);
  const set = (i: number, p: Partial<{ title: string; hint: string }>) => setSections((l) => l.map((s, j) => (j === i ? { ...s, ...p } : s)));
  const valid = name.trim() && sections.some((s) => s.title.trim());
  const save = async () => {
    const body: TemplateInput = {
      name: name.trim(),
      instructions: instructions.trim(),
      sections: sections.filter((s) => s.title.trim()).map((s) => ({ title: s.title.trim(), hint: s.hint.trim() })),
      org: initial ? undefined : org,
    };
    setBusy(true);
    try {
      if (initial) await transcriptsApi.updateTemplate(initial.id, body);
      else await transcriptsApi.createTemplate(body);
      onSaved();
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={initial ? tr("tpl.editTitle") : tr("tpl.newTitle")}
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {tr("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={!valid || busy} onClick={() => void save()}>
            {tr("action.save")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{tr("tpl.name")}</span>
        <input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} placeholder={tr("tpl.namePlaceholder")} autoFocus />
      </label>
      <label className="field">
        <span>{tr("tpl.instructions")}</span>
        <textarea rows={3} maxLength={2000} value={instructions} onChange={(e) => setInstructions(e.target.value)} placeholder={tr("tpl.instructionsPlaceholder")} />
      </label>
      <div className="field">
        <span>{tr("tpl.sections")}</span>
        <div className="tx-sec-rows">
          {sections.map((s, i) => (
            <div key={i} className="tx-sec-row">
              <input value={s.title} maxLength={80} onChange={(e) => set(i, { title: e.target.value })} placeholder={tr("tpl.sectionTitle")} aria-label={tr("tpl.sectionTitle")} />
              <input value={s.hint} maxLength={300} onChange={(e) => set(i, { hint: e.target.value })} placeholder={tr("tpl.sectionHint")} aria-label={tr("tpl.sectionHint")} />
              <IconButton label={tr("tpl.removeSection")} onClick={() => setSections((l) => l.filter((_, j) => j !== i))}>
                <X size={16} />
              </IconButton>
            </div>
          ))}
          {sections.length < 12 && (
            <button type="button" className="btn text small" onClick={() => setSections((l) => [...l, { title: "", hint: "" }])}>
              <Plus size={14} /> {tr("tpl.addSection")}
            </button>
          )}
        </div>
      </div>
      <p className="muted small">{tr("tpl.always")}</p>
      {canShare && !initial && (
        <label className="ef-check">
          <input type="checkbox" checked={org} onChange={(e) => setOrg(e.target.checked)} /> {tr("tpl.shareOrg")}
        </label>
      )}
    </Dialog>
  );
}
