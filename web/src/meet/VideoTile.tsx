import { useEffect, useRef } from "react";
import { MicOff, MonitorUp } from "lucide-react";
import { Avatar } from "../lib/ui";

export function VideoTile({
  stream,
  name,
  muted,
  mirror,
  camOff,
  micOff,
  screen,
  big,
  avatarUrl,
}: {
  stream: MediaStream | null;
  name: string;
  /** Foto de perfil (si la hay) cuando la cámara está apagada. */
  avatarUrl?: string | null;
  muted?: boolean;
  mirror?: boolean;
  camOff?: boolean;
  micOff?: boolean;
  screen?: boolean;
  big?: boolean;
}) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const v = ref.current;
    if (!v) return;
    if (v.srcObject !== stream) v.srcObject = stream;
    if (stream) void v.play().catch(() => {});
  }, [stream]);
  const showVideo = !!stream && !camOff;
  return (
    <div className={`tile${big ? " big" : ""}${screen ? " screen" : ""}`}>
      {/* El vídeo siempre montado: también reproduce el audio remoto aunque la cámara esté apagada. */}
      <video ref={ref} autoPlay playsInline muted={muted} className={mirror && !screen ? "mirror" : ""} style={{ visibility: showVideo ? "visible" : "hidden" }} />
      {!showVideo && (
        <div className="tile-avatar">
          <Avatar name={name} src={avatarUrl ?? null} size={big ? 120 : 72} />
        </div>
      )}
      <div className="tile-name">
        {micOff && <MicOff size={14} aria-label="Micrófono desactivado" />}
        {screen && <MonitorUp size={14} aria-label="Presentando" />}
        <span>{name}</span>
      </div>
    </div>
  );
}
