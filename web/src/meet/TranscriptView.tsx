// Meet → Transcripts → one call: the AI summary by template, the text with who said what, talk-time
// analytics, and turning it into tasks or an email.
import { useCallback, useEffect, useMemo, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { ArrowLeft, ChartColumn, Download, FileText, ListChecks, LoaderCircle, Mail, Pencil, Plus, RefreshCw, Search, Sparkles, Trash2 } from "lucide-react";
import { AppShell } from "../shell/AppShell";
import { usePageTitle } from "../admin/common";
import { useToast } from "../lib/toast";
import { Dialog, IconButton, Spinner } from "../lib/ui";
import { formatDateTime } from "../lib/i18n";
import { tasksApi, type TaskList } from "../tasks/tasksApi";
import { clock, transcriptsApi, type Analysis, type SavedAnalysis, type Template, type Transcript } from "./transcriptsApi";
import { Kpis, people, ShareDonut, SpeakerTable, TalkBars, TalkOverTime, Timeline, type Person } from "./charts";
import { sectionTitle, templateName } from "./templates";
import { StatusChip } from "./TranscriptsPage";
import { t, useT } from "./transcripts.i18n";
import "./transcripts.css";

type Tab = "summary" | "text" | "analytics";
type TR = ReturnType<typeof useT>;

export function TranscriptView() {
  const { id = "" } = useParams<{ id: string }>();
  const tr = useT();
  const toast = useToast();
  const navigate = useNavigate();
  const [doc, setDoc] = useState<Transcript | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("summary");
  const [templates, setTemplates] = useState<Template[]>([]);
  // The analysis on screen: null = the latest one.
  const [pick, setPick] = useState<string | null>(null);
  usePageTitle(doc?.title ?? tr("list.title"), tr("app.meet"));

  const load = useCallback(() => {
    transcriptsApi
      .get(id)
      .then(setDoc)
      .catch((e) => setError(e instanceof Error ? e.message : String(e)));
  }, [id]);
  useEffect(load, [load]);
  useEffect(() => {
    transcriptsApi
      .templates()
      .then((r) => setTemplates(r.templates))
      .catch(() => {});
  }, []);
  const busy = !!doc && (doc.status !== "ready" || doc.analysis_status === "pending");
  useEffect(() => {
    if (!busy) return;
    const h = window.setInterval(load, 4000);
    return () => window.clearInterval(h);
  }, [busy, load]);

  const ppl = useMemo(() => (doc ? people(doc.speakers, doc.stats) : []), [doc]);
  const view = useMemo(() => (doc ? viewOf(doc, templates, pick) : null), [doc, templates, pick]);

  if (error)
    return (
      <AppShell app="meet">
        <div className="tx-page">
          <Link to="/meet/transcripts" className="btn text small">
            <ArrowLeft size={16} /> {tr("list.title")}
          </Link>
          <p className="tx-error">{error}</p>
        </div>
      </AppShell>
    );
  if (!doc || !view)
    return (
      <AppShell app="meet">
        <div className="tx-page">
          <Spinner />
        </div>
      </AppShell>
    );

  const rename = async () => {
    const title = prompt(t("view.renamePrompt"), doc.title)?.trim();
    if (!title || title === doc.title) return;
    try {
      await transcriptsApi.rename(doc.id, title);
      load();
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e));
    }
  };
  const remove = async () => {
    if (!confirm(t("view.deleteConfirm", { title: doc.title }))) return;
    try {
      await transcriptsApi.remove(doc.id);
      navigate("/meet/transcripts");
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e));
    }
  };
  const email = () => {
    const to = doc.speakers.map((s) => s.email).filter((e): e is string => !!e);
    navigate("/mail/inbox", { state: { compose: { to, subject: tr("email.subject", { title: doc.title }), html: summaryHtml(tr, view, ppl) } } });
  };

  return (
    <AppShell app="meet">
      <div className="tx-page">
        <div className="tx-head">
          <Link to="/meet/transcripts" className="btn text small">
            <ArrowLeft size={16} /> {tr("list.title")}
          </Link>
          <div className="tx-title-row">
            <h1>{doc.title}</h1>
            <IconButton label={tr("view.rename")} onClick={() => void rename()}>
              <Pencil size={18} />
            </IconButton>
            <StatusChip item={doc} />
          </div>
          <p className="muted small">
            {formatDateTime(new Date(doc.started_at))} · {clock(doc.duration_ms)} · {tr("view.startedBy", { name: doc.started_by.name })} ·{" "}
            {templateName(tr, view.template, view.template_id)}
          </p>
          <div className="tx-actions">
            <button type="button" className="btn outline small" onClick={email} disabled={!view.analysis}>
              <Mail size={16} /> {tr("view.email")}
            </button>
            <button type="button" className="btn outline small" onClick={() => download(`${slug(doc.title)}.md`, markdown(tr, view, ppl), "text/markdown")}>
              <Download size={16} /> {tr("view.downloadMd")}
            </button>
            <button type="button" className="btn outline small" onClick={() => download(`${slug(doc.title)}.txt`, plainText(doc, ppl), "text/plain")}>
              <Download size={16} /> {tr("view.downloadTxt")}
            </button>
            {doc.can_delete && (
              <button type="button" className="btn outline small danger" onClick={() => void remove()} disabled={doc.status === "live"}>
                <Trash2 size={16} /> {tr("view.delete")}
              </button>
            )}
          </div>
        </div>

        {doc.status === "processing" && <p className="tx-note">{tr("view.processing", { count: doc.chunks.pending })}</p>}
        {doc.chunks.failed > 0 && <p className="tx-note warn">{tr("view.failedChunks", { count: doc.chunks.failed })}</p>}

        <div className="tx-tabs" role="tablist">
          {(
            [
              ["summary", <Sparkles key="i" size={16} />, tr("tab.summary")],
              ["text", <FileText key="i" size={16} />, tr("tab.text")],
              ["analytics", <ChartColumn key="i" size={16} />, tr("tab.analytics")],
            ] as const
          ).map(([k, icon, label]) => (
            <button key={k} type="button" role="tab" aria-selected={tab === k} className={tab === k ? "active" : ""} onClick={() => setTab(k)}>
              {icon} {label}
            </button>
          ))}
        </div>

        {tab === "summary" && (
          <SummaryTab
            doc={view}
            latest={doc}
            templates={templates}
            onPick={setPick}
            onChanged={() => {
              setPick(null);
              load();
            }}
          />
        )}
        {tab === "text" && <TextTab doc={doc} ppl={ppl} />}
        {tab === "analytics" && <AnalyticsTab doc={view} ppl={ppl} />}
      </div>
    </AppShell>
  );
}

// ---------- Summary ----------

/** The transcript as shown: with the analysis of the chosen template (or the latest one). */
function viewOf(doc: Transcript, templates: Template[], pick: string | null): Transcript {
  const want = pick ?? doc.template_id;
  // If the latest attempt failed, the last analysis that worked is still shown.
  const saved = doc.analyses.find((x) => x.template_id === want) ?? (pick ? undefined : doc.analyses[doc.analyses.length - 1]);
  if (!saved) return pick && pick !== doc.template_id ? { ...doc, analysis: null } : doc;
  const tpl = templates.find((x) => x.id === saved.template_id) ?? {
    id: saved.template_id,
    name: saved.template_name,
    instructions: "",
    sections: [],
    builtin: saved.builtin,
    org: false,
    mine: false,
  };
  return { ...doc, template_id: saved.template_id, template: tpl, analysis: saved.analysis, analysis_model: saved.model };
}

function savedName(tr: TR, x: SavedAnalysis): string {
  return templateName(tr, { id: x.template_id, name: x.template_name, builtin: x.builtin });
}

function SummaryTab({
  doc,
  latest,
  templates,
  onPick,
  onChanged,
}: {
  doc: Transcript;
  latest: Transcript;
  templates: Template[];
  onPick: (template: string | null) => void;
  onChanged: () => void;
}) {
  const tr = useT();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState(false);
  const a = doc.analysis;
  const pending = latest.analysis_status === "pending";
  const ready = latest.status === "ready";
  const analyze = async (template: string) => {
    setBusy(true);
    try {
      await transcriptsApi.analyze(doc.id, template);
      setAsking(false);
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const pendingName = templateName(tr, latest.template ?? templates.find((x) => x.id === latest.template_id), latest.template_id);
  const bar = ready && (
    <div className="tx-analyses" role="group" aria-label={tr("an.label")}>
      <span className="muted small">{tr("an.label")}</span>
      {latest.analyses.map((x) => {
        const on = !(pending && x.template_id === latest.template_id) && x.template_id === doc.template_id && !!a;
        return (
          <button key={x.template_id} type="button" className={`tx-chip${on ? " active" : ""}`} aria-pressed={on} onClick={() => onPick(x.template_id)}>
            {savedName(tr, x)}
          </button>
        );
      })}
      {pending && (
        <span className="tx-chip pending" role="status">
          <LoaderCircle size={14} className="tx-spin" /> {tr("an.running", { name: pendingName })}
        </span>
      )}
      <button type="button" className="btn outline small" onClick={() => setAsking(true)} disabled={pending}>
        <Plus size={16} /> {latest.analyses.length ? tr("an.other") : tr("view.analyze")}
      </button>
      {asking && (
        <AnalyzeDialog
          templates={templates}
          done={latest.analyses}
          initial={latest.analyses.length ? (templates.find((x) => !latest.analyses.some((d) => d.template_id === x.id))?.id ?? doc.template_id) : doc.template_id}
          busy={busy}
          onClose={() => setAsking(false)}
          onView={(id) => {
            setAsking(false);
            onPick(id);
          }}
          onAnalyze={(id) => void analyze(id)}
        />
      )}
    </div>
  );
  const redo = a && ready && (
    <div className="tx-reanalyze">
      <button type="button" className="btn text small" onClick={() => void analyze(doc.template_id)} disabled={busy || pending}>
        <RefreshCw size={16} /> {tr("an.redo")}
      </button>
    </div>
  );
  const showPending = pending && (doc.template_id === latest.template_id || !a);

  if (!ready)
    return (
      <div className="tx-panel">
        <p className="muted">{tr("view.analyzing")}</p>
      </div>
    );
  const failed = latest.analysis_status === "error" && <p className="tx-error">{tr("view.analysisError", { error: latest.analysis_error ?? "" })}</p>;
  if (showPending || !a)
    return (
      <div className="tx-panel">
        {bar}
        {failed}
        {showPending ? <p className="muted">{tr("view.analyzing")}</p> : !failed && <p className="muted">{tr("view.noAnalysis")}</p>}
      </div>
    );

  return (
    <div className="tx-panel tx-summary">
      {bar}
      {failed}
      <section>
        <h2>{tr("sum.summary")}</h2>
        <p>{a.summary}</p>
      </section>
      {a.sections
        .filter((s) => s.items.length)
        .map((s) => (
          <section key={s.key}>
            <h2>{sectionTitle(tr, doc.template, s.key, s.title)}</h2>
            <ul>
              {s.items.map((x, i) => (
                <li key={i}>{x}</li>
              ))}
            </ul>
          </section>
        ))}
      {a.decisions.length > 0 && (
        <section>
          <h2>{tr("sum.decisions")}</h2>
          <ul>
            {a.decisions.map((x, i) => (
              <li key={i}>{x}</li>
            ))}
          </ul>
        </section>
      )}
      <ActionItems doc={doc} items={a.action_items} />
      {a.highlights.length > 0 && (
        <section>
          <h2>{tr("sum.highlights")}</h2>
          {a.highlights.map((h, i) => (
            <blockquote key={i} className="tx-quote">
              “{h.quote}”
              <cite>
                {h.speaker}
                {h.at_ms != null && ` · ${clock(h.at_ms)}`}
              </cite>
            </blockquote>
          ))}
        </section>
      )}
      {a.sentiment.length > 0 && (
        <section>
          <h2>{tr("sum.sentiment")}</h2>
          <ul>
            {a.sentiment.map((s, i) => (
              <li key={i}>
                <strong>{s.speaker}</strong> — {toneLabel(tr, s.tone)}
                {s.note && `: ${s.note}`}
              </li>
            ))}
          </ul>
        </section>
      )}
      <p className="muted small tx-ai-note">{tr("sum.aiNote", { model: doc.analysis_model ?? "" })}</p>
      {redo}
    </div>
  );
}

function toneLabel(tr: TR, tone: string): string {
  switch (tone) {
    case "positive":
      return tr("tone.positive");
    case "negative":
      return tr("tone.negative");
    case "mixed":
      return tr("tone.mixed");
    default:
      return tr("tone.neutral");
  }
}

/** Action items → tasks: pick which ones and the list they go to. */
function AnalyzeDialog({
  templates,
  done,
  initial,
  busy,
  onClose,
  onView,
  onAnalyze,
}: {
  templates: Template[];
  done: SavedAnalysis[];
  initial: string;
  busy: boolean;
  onClose: () => void;
  onView: (template: string) => void;
  onAnalyze: (template: string) => void;
}) {
  const tr = useT();
  const [tpl, setTpl] = useState(initial);
  const groups = [
    { label: tr("tpl.groupBuiltin"), items: templates.filter((x) => x.builtin) },
    { label: tr("tpl.groupOrg"), items: templates.filter((x) => x.org) },
    { label: tr("tpl.groupMine"), items: templates.filter((x) => x.mine) },
  ].filter((g) => g.items.length);
  const chosen = templates.find((x) => x.id === tpl);
  const already = done.find((x) => x.template_id === tpl);
  return (
    <Dialog
      title={tr("an.dialogTitle")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {tr("an.cancel")}
          </button>
          {already && (
            <button type="button" className="btn outline" onClick={() => onView(tpl)}>
              {tr("an.view")}
            </button>
          )}
          <button type="button" className="btn primary" disabled={busy || !chosen} onClick={() => onAnalyze(tpl)}>
            {already ? tr("an.redo") : tr("view.analyze")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{tr("view.template")}</span>
        <select value={tpl} onChange={(e) => setTpl(e.target.value)}>
          {groups.map((g) => (
            <optgroup key={g.label} label={g.label}>
              {g.items.map((x) => (
                <option key={x.id} value={x.id}>
                  {templateName(tr, x)}
                  {done.some((d) => d.template_id === x.id) ? ` ✓` : ""}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
      </label>
      {chosen && !chosen.builtin && chosen.instructions && <p className="muted small">{chosen.instructions}</p>}
      {chosen && (
        <p className="muted small">
          {tr("an.looksFor")} {chosen.sections.map((x) => sectionTitle(tr, chosen, x.key)).join(" · ")}
        </p>
      )}
      <p className="muted small">{already ? tr("an.replaceNote") : tr("an.keepNote")}</p>
      <p className="small">
        <Link to="/meet/transcripts">{tr("an.manage")}</Link>
      </p>
    </Dialog>
  );
}

function ActionItems({ doc, items }: { doc: Transcript; items: Analysis["action_items"] }) {
  const tr = useT();
  const navigate = useNavigate();
  const toast = useToast();
  const [picked, setPicked] = useState<Set<number>>(() => new Set(items.map((_, i) => i)));
  const [lists, setLists] = useState<TaskList[]>([]);
  const [list, setList] = useState("");
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  useEffect(() => {
    tasksApi
      .lists()
      .then((r) => {
        setLists(r.lists);
        setList((l) => l || r.lists[0]?.id || "");
      })
      .catch(() => {});
  }, []);
  if (!items.length) return null;
  const create = async () => {
    setBusy(true);
    let n = 0;
    try {
      for (const i of [...picked].sort((a, b) => a - b)) {
        const it = items[i];
        const notes = [it.owner ? tr("tasks.owner", { name: it.owner }) : "", tr("tasks.from", { title: doc.title, link: `${location.origin}/meet/transcripts/${doc.id}` })]
          .filter(Boolean)
          .join("\n");
        await tasksApi.create({ title: it.text, notes, list_id: list || undefined, due_date: it.due ?? null });
        n++;
      }
      setDone(true);
      toast(tr("tasks.created", { count: n }), { label: tr("tasks.open"), run: () => navigate("/tasks") });
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section>
      <h2>{tr("sum.actionItems")}</h2>
      <ul className="tx-actions-list">
        {items.map((it, i) => (
          <li key={i}>
            <label>
              <input
                type="checkbox"
                checked={picked.has(i)}
                onChange={(e) =>
                  setPicked((s) => {
                    const n = new Set(s);
                    if (e.target.checked) n.add(i);
                    else n.delete(i);
                    return n;
                  })
                }
              />
              <span>
                {it.text}
                {(it.owner || it.due) && (
                  <span className="muted small">
                    {" "}
                    — {[it.owner, it.due && formatDateTime(new Date(`${it.due}T12:00:00`), { day: "numeric", month: "short" })].filter(Boolean).join(" · ")}
                  </span>
                )}
              </span>
            </label>
          </li>
        ))}
      </ul>
      <div className="tx-reanalyze">
        {lists.length > 1 && (
          <select value={list} onChange={(e) => setList(e.target.value)} aria-label={tr("tasks.list")}>
            {lists.map((l) => (
              <option key={l.id} value={l.id}>
                {l.name}
              </option>
            ))}
          </select>
        )}
        <button type="button" className="btn primary small" disabled={busy || done || picked.size === 0} onClick={() => void create()}>
          <ListChecks size={16} /> {done ? tr("tasks.done") : tr("tasks.create", { count: picked.size })}
        </button>
      </div>
    </section>
  );
}

// ---------- Text ----------

type Block = { speaker: string; start: number; text: string };

/** Consecutive pieces of the same person within a few seconds go together. */
function blocks(doc: Transcript): Block[] {
  const out: Block[] = [];
  for (const s of doc.segments) {
    const last = out[out.length - 1];
    if (last && last.speaker === s.speaker && s.start_ms - last.start < 60_000) last.text += ` ${s.text}`;
    else out.push({ speaker: s.speaker, start: s.start_ms, text: s.text });
  }
  return out;
}

function TextTab({ doc, ppl }: { doc: Transcript; ppl: Person[] }) {
  const tr = useT();
  const [q, setQ] = useState("");
  const all = useMemo(() => blocks(doc), [doc]);
  const by = new Map(ppl.map((p) => [p.key, p]));
  const needle = q.trim().toLowerCase();
  const shown = needle ? all.filter((b) => b.text.toLowerCase().includes(needle) || (by.get(b.speaker)?.name ?? "").toLowerCase().includes(needle)) : all;
  if (!all.length) return <div className="tx-panel muted">{doc.status === "ready" ? tr("text.empty") : tr("view.analyzing")}</div>;
  return (
    <div className="tx-panel">
      <label className="tx-search">
        <Search size={16} />
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={tr("text.search")} aria-label={tr("text.search")} />
      </label>
      {needle && <p className="muted small">{tr("text.matches", { count: shown.length })}</p>}
      <div className="tx-lines">
        {shown.map((b, i) => {
          const p = by.get(b.speaker);
          return (
            <div key={i} className="tx-line">
              <span className="tx-time">{clock(b.start)}</span>
              <div>
                <span className="tx-who">
                  <i className="viz-swatch" style={{ background: p?.color }} />
                  {p?.name ?? b.speaker}
                </span>
                <p>{b.text}</p>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

// ---------- Analytics ----------

function AnalyticsTab({ doc, ppl }: { doc: Transcript; ppl: Person[] }) {
  const tr = useT();
  if (!doc.stats.speakers.length) return <div className="tx-panel muted">{tr("viz.empty")}</div>;
  return (
    <div className="tx-viz">
      <Kpis stats={doc.stats} />
      <div className="tx-viz-row">
        <TalkBars stats={doc.stats} ppl={ppl} />
        <ShareDonut stats={doc.stats} ppl={ppl} />
      </div>
      <Timeline stats={doc.stats} ppl={ppl} talk={doc.talk} topics={doc.analysis?.topics ?? []} />
      <TalkOverTime stats={doc.stats} ppl={ppl} />
      <SpeakerTable stats={doc.stats} ppl={ppl} />
      <p className="viz-note">{tr("viz.method")}</p>
    </div>
  );
}

// ---------- Exports ----------

function slug(s: string): string {
  return (
    s
      .normalize("NFKD")
      .replace(/[̀-ͯ]/g, "")
      .replace(/[^\w\- ]+/g, "")
      .trim()
      .replace(/\s+/g, "-")
      .slice(0, 60) || "transcript"
  );
}

function download(name: string, text: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type: `${type};charset=utf-8` }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function plainText(doc: Transcript, ppl: Person[]): string {
  const by = new Map(ppl.map((p) => [p.key, p.name]));
  return blocks(doc)
    .map((b) => `[${clock(b.start)}] ${by.get(b.speaker) ?? b.speaker}: ${b.text}`)
    .join("\n\n");
}

function markdown(tr: TR, doc: Transcript, ppl: Person[]): string {
  const a = doc.analysis;
  const out: string[] = [`# ${doc.title}`, "", `${formatDateTime(new Date(doc.started_at))} · ${clock(doc.duration_ms)} · ${ppl.map((p) => p.name).join(", ")}`, ""];
  if (a) {
    out.push(`## ${tr("sum.summary")}`, "", a.summary, "");
    for (const s of a.sections.filter((x) => x.items.length)) out.push(`## ${sectionTitle(tr, doc.template, s.key)}`, "", ...s.items.map((x) => `- ${x}`), "");
    if (a.decisions.length) out.push(`## ${tr("sum.decisions")}`, "", ...a.decisions.map((x) => `- ${x}`), "");
    if (a.action_items.length)
      out.push(`## ${tr("sum.actionItems")}`, "", ...a.action_items.map((x) => `- [ ] ${x.text}${x.owner ? ` — ${x.owner}` : ""}${x.due ? ` (${x.due})` : ""}`), "");
  }
  out.push(`## ${tr("viz.tableTitle")}`, "", `| ${tr("viz.person")} | ${tr("viz.talk")} | ${tr("viz.share")} | ${tr("viz.turns")} |`, "|---|---|---|---|");
  for (const [i, s] of doc.stats.speakers.entries()) out.push(`| ${ppl[i].name} | ${clock(s.talk_ms)} | ${Math.round(s.share * 100)}% | ${s.turns} |`);
  out.push("", `## ${tr("tab.text")}`, "", plainText(doc, ppl), "");
  return out.join("\n");
}

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** The summary as the body of an email (the transcript itself stays in RustMail, with a link). */
function summaryHtml(tr: TR, doc: Transcript, ppl: Person[]): string {
  const a = doc.analysis;
  const list = (xs: string[]) => `<ul>${xs.map((x) => `<li>${esc(x)}</li>`).join("")}</ul>`;
  const parts: string[] = [
    `<p><strong>${esc(doc.title)}</strong><br>${esc(formatDateTime(new Date(doc.started_at)))} · ${esc(clock(doc.duration_ms))} · ${esc(ppl.map((p) => p.name).join(", "))}</p>`,
  ];
  if (a) {
    parts.push(`<p>${esc(a.summary)}</p>`);
    for (const s of a.sections.filter((x) => x.items.length)) parts.push(`<p><strong>${esc(sectionTitle(tr, doc.template, s.key))}</strong></p>${list(s.items)}`);
    if (a.decisions.length) parts.push(`<p><strong>${esc(tr("sum.decisions"))}</strong></p>${list(a.decisions)}`);
    if (a.action_items.length)
      parts.push(
        `<p><strong>${esc(tr("sum.actionItems"))}</strong></p>${list(a.action_items.map((x) => `${x.text}${x.owner ? ` — ${x.owner}` : ""}${x.due ? ` (${x.due})` : ""}`))}`,
      );
  }
  const link = `${location.origin}/meet/transcripts/${doc.id}`;
  parts.push(`<p>${esc(tr("email.full"))} <a href="${esc(link)}">${esc(link)}</a></p>`);
  return parts.join("");
}
