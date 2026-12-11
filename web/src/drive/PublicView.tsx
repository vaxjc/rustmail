// Public page for a Drive link (/d/:token): no session for "anyone" links, session
// for "organization", password if it has one. File: preview and download (unless view only).
// Folder: browsing inside it.
import { useCallback, useEffect, useState } from "react";
import { Link, useLocation, useParams, useSearchParams } from "react-router-dom";
import { ChevronRight, Download, Lock, LogIn } from "lucide-react";
import { Logo, Spinner } from "../lib/ui";
import { driveApi, errText, PublicError, type PublicView as PV } from "./driveApi";
import { FileIcon, humanSize, previewMode, shortDate, typeLabel } from "./fileTypes";
import { Preview } from "./Preview";
import { t as tx, useT } from "./i18n";
import "./drive.css";

type State = { kind: "loading" } | { kind: "ok"; data: PV } | { kind: "password" } | { kind: "login" } | { kind: "error"; text: string };

export function PublicView() {
  const t = useT();
  const { token = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const itemId = params.get("item") ?? undefined;
  const [state, setState] = useState<State>({ kind: "loading" });
  const [preview, setPreview] = useState<string | null>(null);
  const loc = useLocation();

  const load = useCallback(() => {
    driveApi
      .publicGet(token, itemId)
      .then((data) => {
        setState({ kind: "ok", data });
        document.title = `${data.item.name} · Drive · RustMail`;
      })
      .catch((e: unknown) => {
        if (e instanceof PublicError && e.code === "need_login") setState({ kind: "login" });
        else if (e instanceof PublicError && e.code === "need_password") setState({ kind: "password" });
        else setState({ kind: "error", text: e instanceof PublicError && e.code === "not_found" ? tx("public.notFound") : errText(e) });
      });
  }, [token, itemId]);
  useEffect(load, [load]);

  const open = (id: string) => setParams(id ? { item: id } : {});

  let body;
  if (state.kind === "loading")
    body = (
      <div className="drv-center">
        <Spinner />
      </div>
    );
  else if (state.kind === "error")
    body = (
      <div className="drv-public-msg">
        <h1>{t("public.cantOpen")}</h1>
        <p className="muted">{state.text}</p>
      </div>
    );
  else if (state.kind === "login")
    body = (
      <div className="drv-public-msg">
        <Lock size={36} className="muted" />
        <h1>{t("public.signIn")}</h1>
        <p className="muted">{t("public.orgOnly")}</p>
        <Link className="btn primary" to={`/login?next=${encodeURIComponent(loc.pathname + loc.search)}`}>
          <LogIn size={16} /> {t("action.signIn")}
        </Link>
      </div>
    );
  else if (state.kind === "password") body = <Unlock token={token} onDone={load} />;
  else {
    const d = state.data;
    const folder = d.item.kind === "folder";
    const pItem = preview ? d.children.find((c) => c.id === preview) : null;
    const files = d.children.filter((c) => c.kind !== "folder");
    const pIdx = pItem ? files.findIndex((c) => c.id === pItem.id) : -1;
    body = (
      <div className="drv-public-card">
        <header className="drv-public-head">
          <FileIcon item={d.item} size={28} />
          <div className="drv-public-title">
            {d.path.length > 1 ? (
              <nav className="drv-public-crumbs" aria-label={t("nav.path")}>
                {d.path.map((c, i) => (
                  <span key={c.id}>
                    {i > 0 && <ChevronRight size={14} aria-hidden="true" />}
                    {i < d.path.length - 1 ? (
                      <button type="button" onClick={() => open(i === 0 ? "" : c.id)}>
                        {c.name}
                      </button>
                    ) : (
                      <strong>{c.name}</strong>
                    )}
                  </span>
                ))}
              </nav>
            ) : (
              <h1>{d.item.name}</h1>
            )}
            <span className="muted small">
              {t("public.sharedBy", { name: d.owner.name })} · {folder ? t("main.itemCount", { count: d.children.length }) : `${typeLabel(d.item)} · ${humanSize(d.item.size)}`}
            </span>
          </div>
          {!folder && d.allow_download && (
            <a className="btn primary" href={driveApi.publicContentUrl(token, itemId, true)} download>
              <Download size={16} /> {t("action.download")}
            </a>
          )}
        </header>
        {folder ? (
          d.children.length ? (
            <ul className="drv-public-list">
              {d.children.map((c) => (
                <li key={c.id}>
                  <button type="button" onClick={() => (c.kind === "folder" ? open(c.id) : setPreview(c.id))}>
                    <FileIcon item={c} size={20} />
                    <span className="drv-row-name">{c.name}</span>
                    <span className="muted small">{c.kind === "folder" ? "" : humanSize(c.size)}</span>
                    <span className="muted small drv-public-date">{shortDate(c.updated_at)}</span>
                  </button>
                  {c.kind !== "folder" && d.allow_download && (
                    <a className="icon-btn" href={driveApi.publicContentUrl(token, c.id, true)} aria-label={t("public.downloadName", { name: c.name })} title={t("action.download")} download>
                      <Download size={18} />
                    </a>
                  )}
                </li>
              ))}
            </ul>
          ) : (
            <p className="muted drv-public-empty">{t("public.emptyFolder")}</p>
          )
        ) : (
          <InlinePreview token={token} item={d.item} itemId={itemId} allowDownload={d.allow_download} />
        )}
        {!d.allow_download && <p className="drv-public-note muted small">{t("public.noDownload")}</p>}
        {pItem && (
          <Preview
            item={pItem}
            url={driveApi.publicContentUrl(token, pItem.id)}
            downloadUrl={d.allow_download ? driveApi.publicContentUrl(token, pItem.id, true) : null}
            onClose={() => setPreview(null)}
            onPrev={pIdx > 0 ? () => setPreview(files[pIdx - 1].id) : undefined}
            onNext={pIdx >= 0 && pIdx < files.length - 1 ? () => setPreview(files[pIdx + 1].id) : undefined}
          />
        )}
      </div>
    );
  }

  return (
    <div className="drv-public">
      <header className="drv-public-bar">
        <Logo size={28} />
        <span className="brand-name">{t("app.drive")}</span>
      </header>
      <main className="drv-public-main">{body}</main>
    </div>
  );
}

function InlinePreview({ token, item, itemId, allowDownload }: { token: string; item: PV["item"]; itemId?: string; allowDownload: boolean }) {
  const t = useT();
  const mode = previewMode(item);
  const url = driveApi.publicContentUrl(token, itemId);
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    if (mode !== "text") return;
    fetch(url, { credentials: "same-origin", headers: item.size > 512 * 1024 ? { Range: "bytes=0-524287" } : {} })
      .then((r) => r.text())
      .then(setText)
      .catch(() => setText(""));
  }, [mode, url, item.size]);
  return (
    <div className="drv-public-preview">
      {mode === "image" && <img src={url} alt={item.name} />}
      {mode === "pdf" && <iframe src={url} title={item.name} />}
      {mode === "video" && <video src={url} controls preload="metadata" />}
      {mode === "audio" && <audio src={url} controls preload="metadata" />}
      {mode === "text" && (text === null ? <Spinner /> : <pre>{text}</pre>)}
      {!mode && (
        <div className="drv-preview-none light">
          <FileIcon item={item} size={64} />
          <p>{t("public.noPreview")}</p>
          {allowDownload && (
            <a className="btn primary" href={driveApi.publicContentUrl(token, itemId, true)} download>
              <Download size={16} /> {t("action.download")}
            </a>
          )}
        </div>
      )}
    </div>
  );
}

function Unlock({ token, onDone }: { token: string; onDone: () => void }) {
  const t = useT();
  const [pw, setPw] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <form
      className="drv-public-msg"
      onSubmit={async (e) => {
        e.preventDefault();
        setBusy(true);
        setErr(null);
        try {
          await driveApi.publicUnlock(token, pw);
          onDone();
        } catch (x) {
          setErr(x instanceof PublicError && x.status === 403 ? t("public.wrongPassword") : errText(x));
        } finally {
          setBusy(false);
        }
      }}
    >
      <Lock size={36} className="muted" />
      <h1>{t("public.protected")}</h1>
      <p className="muted">{t("public.enterPassword")}</p>
      <label className="field drv-public-pw">
        <span>{t("word.password")}</span>
        <input type="password" value={pw} onChange={(e) => setPw(e.target.value)} autoFocus autoComplete="off" />
      </label>
      {err && <p className="drv-error">{err}</p>}
      <button type="submit" className="btn primary" disabled={busy || !pw}>
        {busy ? t("public.checking") : t("public.open")}
      </button>
    </form>
  );
}
