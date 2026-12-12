// Meet home → the user's call recordings: saved to Drive, being saved, or failed (retry / discard).
import "./live.css";
import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { FolderOpen } from "lucide-react";
import { useToast } from "../lib/toast";
import { formatDateTime } from "../lib/i18n";
import { meetLive, type MeetRecording } from "./liveApi";
import { useT } from "./live.i18n";

function size(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(n / 1e3))} KB`;
}

export function Recordings() {
  const lt = useT();
  const toast = useToast();
  const [list, setList] = useState<MeetRecording[]>([]);
  const load = useCallback(() => {
    meetLive
      .recordings()
      .then((r) => setList(r.recordings.filter((x) => x.status !== "discarded")))
      .catch(() => {});
  }, []);
  useEffect(() => {
    load();
    const t = window.setInterval(load, 15000);
    return () => window.clearInterval(t);
  }, [load]);

  const act = (f: () => Promise<unknown>) =>
    void f()
      .catch((e) => toast(e instanceof Error ? e.message : String(e)))
      .finally(load);

  if (list.length === 0) return null;
  return (
    <section className="meet-recordings">
      <h2>{lt("recs.title")}</h2>
      <ul>
        {list.map((r) => (
          <li key={r.id}>
            <div className="meet-rec-info">
              <strong>{r.title}</strong>
              <span className="muted small">
                {formatDateTime(r.started_at * 1000)} · {size(r.size)}
                {r.error && ` · ${r.error}`}
              </span>
            </div>
            <span className={`meet-rec-status ${r.status}`}>{lt(`recs.${r.status}`)}</span>
            <span className="meet-rec-actions">
              {r.status === "saved" && r.drive_item_id && (
                <>
                  <a className="btn outline small" href={`/api/drive/items/${encodeURIComponent(r.drive_item_id)}/content`} target="_blank" rel="noreferrer">
                    {lt("recs.open")}
                  </a>
                  <Link className="btn text small" to="/drive" aria-label="Drive">
                    <FolderOpen size={16} />
                  </Link>
                </>
              )}
              {r.status === "failed" && (
                <button type="button" className="btn outline small" onClick={() => act(() => meetLive.retry(r.id))}>
                  {lt("recs.retry")}
                </button>
              )}
              {(r.status === "failed" || r.status === "recording") && (
                <button type="button" className="btn text small danger-text" onClick={() => confirm(lt("recs.discardConfirm")) && act(() => meetLive.discard(r.id))}>
                  {lt("recs.discard")}
                </button>
              )}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
