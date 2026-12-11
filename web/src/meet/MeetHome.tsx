import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { Copy, Keyboard, Link2, Trash2, Video } from "lucide-react";
import { api, type Room } from "../api";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { AppShell } from "../shell/AppShell";

/** Acepta un código (abc-defg-hij) o un enlace completo. */
function parseCode(input: string): string | null {
  const s = input.trim();
  const m = s.match(/([a-z]{3}-[a-z]{4}-[a-z]{3})/i) ?? s.match(/\/meet\/([\w-]+)/);
  if (m) return m[1].toLowerCase();
  return /^[\w-]{3,}$/.test(s) ? s.toLowerCase() : null;
}

export function MeetHome() {
  const navigate = useNavigate();
  const toast = useToast();
  const { user } = useAuth();
  const [rooms, setRooms] = useState<Room[]>([]);
  const [joinCode, setJoinCode] = useState("");
  const [creating, setCreating] = useState(false);

  const load = useCallback(() => {
    api.rooms().then((r) => setRooms(r.rooms)).catch(() => {});
  }, []);
  useEffect(() => {
    load();
    document.title = "Reuniones · RustMail";
    const t = window.setInterval(load, 10000);
    return () => window.clearInterval(t);
  }, [load]);

  const join = (e: FormEvent) => {
    e.preventDefault();
    const c = parseCode(joinCode);
    if (!c) return toast("Introduce un código o enlace válido.");
    navigate(`/meet/${c}`);
  };
  const copy = (code: string) => void navigator.clipboard.writeText(`${location.origin}/meet/${code}`).then(() => toast("Enlace copiado."));
  const mine = rooms.filter((r) => r.owner.email === user?.email);
  const others = rooms.filter((r) => r.owner.email !== user?.email);

  return (
    <AppShell app="meet">
      <div className="meet-home">
        <section className="meet-hero">
          <h1>Videollamadas para tu equipo y tus clientes</h1>
          <p className="muted">Salas con sala de espera: tú decides quién entra y puedes derivar a cada persona a la sala adecuada.</p>
          <div className="meet-actions">
            <button type="button" className="btn primary big" onClick={() => setCreating(true)}>
              <Video size={20} /> Nueva reunión
            </button>
            <form className="join-form" onSubmit={join}>
              <Keyboard size={20} className="muted" />
              <input placeholder="Introduce un código o enlace" value={joinCode} onChange={(e) => setJoinCode(e.target.value)} aria-label="Código de la reunión" />
              <button className="btn text" disabled={!joinCode.trim()}>
                Unirse
              </button>
            </form>
          </div>
        </section>

        <RoomList title="Mis salas" rooms={mine} onCopy={copy} canDelete onDeleted={load} empty="Aún no tienes salas. Crea una con «Nueva reunión»." />
        {others.length > 0 && <RoomList title="Salas del equipo" rooms={others} onCopy={copy} onDeleted={load} />}
      </div>
      {creating && (
        <NewRoomDialog
          onClose={() => setCreating(false)}
          onCreated={(r) => {
            setCreating(false);
            navigate(`/meet/${r.code}`);
          }}
        />
      )}
    </AppShell>
  );
}

function RoomList({ title, rooms, onCopy, canDelete, onDeleted, empty }: { title: string; rooms: Room[]; onCopy: (c: string) => void; canDelete?: boolean; onDeleted: () => void; empty?: string }) {
  const toast = useToast();
  return (
    <section className="room-list">
      <h2>{title}</h2>
      {rooms.length === 0 && empty && <p className="muted">{empty}</p>}
      <ul>
        {rooms.map((r) => (
          <li key={r.code} className="room-card">
            <div className="room-main">
              <Link to={`/meet/${r.code}`} className="room-name">
                {r.name}
              </Link>
              <span className="muted small">
                <Link2 size={12} /> {r.code} · {r.lobby_enabled ? "con sala de espera" : "acceso directo"}
                {!canDelete && ` · ${r.owner.name || r.owner.email}`}
              </span>
            </div>
            <span className={`room-stat${r.live_count ? " live" : ""}`}>{r.live_count} en llamada</span>
            <span className={`room-stat${r.waiting_count ? " waiting" : ""}`}>{r.waiting_count} esperando</span>
            <IconButton label="Copiar enlace" onClick={() => onCopy(r.code)}>
              <Copy size={18} />
            </IconButton>
            {canDelete && (
              <IconButton
                label="Eliminar sala"
                onClick={async () => {
                  if (!confirm(`¿Eliminar la sala «${r.name}»?`)) return;
                  await api.deleteRoom(r.code).catch((e) => toast(e instanceof Error ? e.message : "No se pudo eliminar"));
                  onDeleted();
                }}
              >
                <Trash2 size={18} />
              </IconButton>
            )}
            <Link to={`/meet/${r.code}`} className="btn primary small">
              Entrar
            </Link>
          </li>
        ))}
      </ul>
    </section>
  );
}

function NewRoomDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (r: Room) => void }) {
  const toast = useToast();
  const [name, setName] = useState("");
  const [lobby, setLobby] = useState(true);
  const [busy, setBusy] = useState(false);
  const create = async () => {
    setBusy(true);
    try {
      const r = await api.createRoom(name.trim() || "Reunión", lobby);
      onCreated(r.room);
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo crear la sala");
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Nueva reunión"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void create()}>
            Crear y entrar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Nombre de la sala</span>
        <input value={name} placeholder="p. ej. Demo de producto – Ventas" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void create()} />
      </label>
      <label className="ef-check">
        <input type="checkbox" checked={lobby} onChange={(e) => setLobby(e.target.checked)} /> Sala de espera: los invitados sin cuenta esperan a que un anfitrión los admita
      </label>
    </Dialog>
  );
}
