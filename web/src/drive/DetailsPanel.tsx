// Panel lateral de detalles y actividad del elemento seleccionado.
import { useEffect, useState } from "react";
import { Users, X } from "lucide-react";
import { Avatar, IconButton, Spinner } from "../lib/ui";
import { fullDate, relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { driveApi, errText, type Activity, type Crumb, type Item, type Share, type Version } from "./driveApi";
import { FileIcon, humanSize, previewMode, ROLE_LABEL, typeLabel } from "./fileTypes";

/** Frase de actividad: «creó», «compartió con x (Editor)», «cambió el nombre: a → b»… */
function describe(a: Activity, itemName: string): string {
  switch (a.action) {
    case "created":
      return a.detail.startsWith("Copia de") ? `creó una copia (${a.detail})` : `creó «${a.detail || itemName}»`;
    case "uploaded":
      return `subió «${a.detail || itemName}»`;
    case "version":
      return `subió una versión nueva (${a.detail})`;
    case "renamed":
      return `cambió el nombre: ${a.detail}`;
    case "moved":
      return `lo movió a «${a.detail}»`;
    case "trashed":
      return "lo movió a la papelera";
    case "restored":
      return "lo restauró de la papelera";
    case "shared":
      return `lo compartió con ${a.detail}`;
    case "unshared":
      return "quitó el acceso a alguien";
    case "link":
      return a.detail.toLowerCase();
    default:
      return a.detail || a.action;
  }
}

export function DetailsPanel({ item, onClose, onShare, onChanged }: { item: Item | null; onClose: () => void; onShare: (it: Item) => void; onChanged: () => void }) {
  const [tab, setTab] = useState<"details" | "activity">("details");
  return (
    <aside className="drv-details" aria-label="Detalles">
      <header className="drv-details-head">
        {item ? <FileIcon item={item} size={22} /> : null}
        <h2 title={item?.name}>{item ? item.name : "Detalles"}</h2>
        <IconButton label="Cerrar detalles" onClick={onClose}>
          <X size={18} />
        </IconButton>
      </header>
      <div className="drv-details-tabs" role="tablist">
        <button type="button" role="tab" aria-selected={tab === "details"} className={tab === "details" ? "on" : ""} onClick={() => setTab("details")}>
          Detalles
        </button>
        <button type="button" role="tab" aria-selected={tab === "activity"} className={tab === "activity" ? "on" : ""} onClick={() => setTab("activity")}>
          Actividad
        </button>
      </div>
      <div className="drv-details-body">
        {!item ? (
          <p className="muted drv-details-empty">Selecciona un archivo o carpeta para ver sus detalles.</p>
        ) : tab === "details" ? (
          <Details key={item.id + item.updated_at} item={item} onShare={onShare} onChanged={onChanged} />
        ) : (
          <ActivityList key={item.id + item.updated_at} item={item} />
        )}
      </div>
    </aside>
  );
}

function Details({ item, onShare, onChanged }: { item: Item; onShare: (it: Item) => void; onChanged: () => void }) {
  const toast = useToast();
  const [path, setPath] = useState<Crumb[] | null>(null);
  const [shares, setShares] = useState<{ shares: Share[]; link: string | null } | null>(null);
  const [versions, setVersions] = useState<Version[] | null>(null);
  const [desc, setDesc] = useState(item.description);
  const canEdit = item.role === "owner" || item.role === "editor";
  const isImage = previewMode(item) === "image";

  useEffect(() => {
    if (item.trashed_at) return;
    driveApi.get(item.id).then((r) => setPath(r.path)).catch(() => setPath([]));
    if (canEdit)
      driveApi
        .shares(item.id)
        .then((r) => setShares({ shares: r.shares, link: r.link && r.link.audience !== "off" ? r.link.audience : null }))
        .catch(() => undefined);
    if (item.kind !== "folder")
      driveApi
        .versions(item.id)
        .then((r) => setVersions(r.versions))
        .catch(() => undefined);
  }, [item.id, item.kind, item.trashed_at, canEdit]);

  return (
    <div className="drv-props">
      {isImage && !item.trashed_at && (
        <div className="drv-details-thumb">
          <img src={driveApi.contentUrl(item.id)} alt="" loading="lazy" />
        </div>
      )}
      {canEdit && !item.trashed_at && (
        <section>
          <h3>Quién tiene acceso</h3>
          {shares === null ? (
            <Spinner />
          ) : (
            <div className="drv-access">
              <span className="drv-access-avatars">
                <Avatar name={item.owner_name || item.owner_email} email={item.owner_email} size={28} />
                {shares.shares.slice(0, 4).map((s) =>
                  s.kind === "group" ? (
                    <span key={s.id} className="drv-group-avatar small" title={s.email}>
                      <Users size={14} />
                    </span>
                  ) : (
                    <Avatar key={s.id} name={s.name || s.email} src={s.avatar_url} email={s.email} size={28} />
                  ),
                )}
              </span>
              <span className="muted small">
                {shares.shares.length === 0 && !shares.link
                  ? "Privado: solo tú"
                  : [shares.shares.length ? `${shares.shares.length} ${shares.shares.length === 1 ? "persona o grupo" : "personas o grupos"}` : "", shares.link === "anyone" ? "cualquiera con el enlace" : shares.link === "org" ? "la organización con el enlace" : ""]
                      .filter(Boolean)
                      .join(" · ")}
              </span>
              <button type="button" className="btn outline small" onClick={() => onShare(item)}>
                Gestionar acceso
              </button>
            </div>
          )}
        </section>
      )}
      <section>
        <h3>{item.kind === "folder" ? "Detalles de la carpeta" : "Detalles del archivo"}</h3>
        <dl className="drv-dl">
          <dt>Tipo</dt>
          <dd>{typeLabel(item)}</dd>
          {item.kind !== "folder" && (
            <>
              <dt>Tamaño</dt>
              <dd>{humanSize(item.size)}</dd>
            </>
          )}
          {path && (
            <>
              <dt>Ubicación</dt>
              <dd>{path.length > 1 ? path.slice(0, -1).map((c) => c.name).join(" › ") : item.role === "owner" ? "Mi unidad" : "Compartido conmigo"}</dd>
            </>
          )}
          <dt>Propietario</dt>
          <dd>{item.role === "owner" ? "yo" : item.owner_name || item.owner_email}</dd>
          <dt>Tu acceso</dt>
          <dd>{ROLE_LABEL[item.role ?? "viewer"]}</dd>
          <dt>Modificado</dt>
          <dd title={fullDate(item.updated_at)}>
            {relative(item.updated_at)}
            {item.modified_by_name ? ` · ${item.modified_by === item.owner_id && item.role === "owner" ? "yo" : item.modified_by_name}` : ""}
          </dd>
          <dt>Creado</dt>
          <dd title={fullDate(item.created_at)}>{new Date(item.created_at * 1000).toLocaleDateString("es", { day: "numeric", month: "long", year: "numeric" })}</dd>
          {item.trashed_at && (
            <>
              <dt>En la papelera</dt>
              <dd>Se borrará para siempre {relative(item.trashed_at + 30 * 86400)}</dd>
            </>
          )}
        </dl>
      </section>
      {versions && versions.length > 1 && (
        <section>
          <h3>Versiones</h3>
          <ul className="drv-versions">
            {versions.map((v) => (
              <li key={v.version}>
                <span>
                  <strong>v{v.version}</strong> · {humanSize(v.size)}
                  <span className="muted small"> · {v.created_by_name} · {relative(v.created_at)}</span>
                </span>
                <a className="btn text small" href={`${driveApi.contentUrl(item.id, true)}&version=${v.version}`} download>
                  Descargar
                </a>
              </li>
            ))}
          </ul>
        </section>
      )}
      <section>
        <h3>Descripción</h3>
        {canEdit && !item.trashed_at ? (
          <textarea
            className="drv-desc"
            value={desc}
            maxLength={2000}
            placeholder="Añade una descripción"
            onChange={(e) => setDesc(e.target.value)}
            onBlur={async () => {
              if (desc === item.description) return;
              try {
                await driveApi.patch(item.id, { description: desc });
                onChanged();
              } catch (e) {
                toast(errText(e));
              }
            }}
          />
        ) : (
          <p className="muted">{item.description || "Sin descripción"}</p>
        )}
      </section>
    </div>
  );
}

function ActivityList({ item }: { item: Item }) {
  const [list, setList] = useState<Activity[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    driveApi
      .activity(item.id)
      .then((r) => setList(r.activity))
      .catch((e) => setErr(errText(e)));
  }, [item.id]);
  if (err) return <p className="drv-error">{err}</p>;
  if (!list) return <Spinner />;
  if (!list.length) return <p className="muted">Sin actividad todavía.</p>;
  return (
    <ol className="drv-activity">
      {list.map((a, i) => (
        <li key={i}>
          <Avatar name={a.user_name || a.user_email} email={a.user_email} size={28} />
          <div>
            <p>
              <strong>{a.user_name || a.user_email}</strong> {describe(a, item.name)}
            </p>
            <span className="muted small" title={fullDate(a.at)}>
              {relative(a.at)}
            </span>
          </div>
        </li>
      ))}
    </ol>
  );
}
