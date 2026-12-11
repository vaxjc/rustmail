import { useEffect, useRef } from "react";
import { MicOff, MonitorUp } from "lucide-react";
import { Avatar } from "../lib/ui";
import { useT } from "./i18n";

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
  /** Profile photo (if any) when the camera is off. */
  avatarUrl?: string | null;
  muted?: boolean;
  mirror?: boolean;
  camOff?: boolean;
  micOff?: boolean;
  screen?: boolean;
  big?: boolean;
}) {
  const tr = useT();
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
      {/* The video is always mounted: it also plays remote audio even when the camera is off. */}
      <video ref={ref} autoPlay playsInline muted={muted} className={mirror && !screen ? "mirror" : ""} style={{ visibility: showVideo ? "visible" : "hidden" }} />
      {!showVideo && (
        <div className="tile-avatar">
          <Avatar name={name} src={avatarUrl ?? null} size={big ? 120 : 72} />
        </div>
      )}
      <div className="tile-name">
        {micOff && <MicOff size={14} aria-label={tr("tile.micOff")} />}
        {screen && <MonitorUp size={14} aria-label={tr("tile.presenting")} />}
        <span>{name}</span>
      </div>
    </div>
  );
}
