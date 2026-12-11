// Datos «Acerca de» de la instalación, de GET /api/setup (público). Sirve para el enlace «Código
// fuente» que exige la AGPL (§13) a quien ofrece RustMail por la red: la URL se cambia en el
// servidor con RUSTMAIL_SOURCE_URL si se ejecuta una versión modificada.
import { useEffect, useState } from "react";
import { api } from "../api";

export const DEFAULT_SOURCE_URL = "https://github.com/vaxjc/rustmail";
export const LICENSE_NAME = "AGPL-3.0-or-later";

export type About = { version: string | null; license: string; sourceUrl: string };

let cached: Promise<About> | null = null;

export function loadAbout(): Promise<About> {
  cached ??= api
    .setupStatus()
    .then((s) => ({ version: s.version ?? null, license: s.license || LICENSE_NAME, sourceUrl: s.source_url || DEFAULT_SOURCE_URL }))
    .catch(() => {
      cached = null;
      return { version: null, license: LICENSE_NAME, sourceUrl: DEFAULT_SOURCE_URL };
    });
  return cached;
}

export function useAbout(): About {
  const [about, setAbout] = useState<About>({ version: null, license: LICENSE_NAME, sourceUrl: DEFAULT_SOURCE_URL });
  useEffect(() => {
    let live = true;
    void loadAbout().then((a) => live && setAbout(a));
    return () => {
      live = false;
    };
  }, []);
  return about;
}

/** Enlace «Código fuente» (AGPL §13). */
export function SourceLink({ className }: { className?: string }) {
  const { sourceUrl, license } = useAbout();
  return (
    <a className={className} href={sourceUrl} target="_blank" rel="noopener noreferrer" title={`RustMail es software libre (${license})`}>
      Código fuente
    </a>
  );
}
