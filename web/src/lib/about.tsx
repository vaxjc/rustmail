// "About" data for the installation, from GET /api/setup (public). Used for the "Source
// code" link the AGPL (§13) requires of anyone offering RustMail over a network: the URL is changed on the
// server with RUSTMAIL_SOURCE_URL if a modified version is running.
import { useEffect, useState } from "react";
import { api } from "../api";
import { useT } from "./lib.i18n";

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

/** "Source code" link (AGPL §13). */
export function SourceLink({ className }: { className?: string }) {
  const t = useT();
  const { sourceUrl, license } = useAbout();
  return (
    <a className={className} href={sourceUrl} target="_blank" rel="noopener noreferrer" title={t("about.freeSoftware", { license })}>
      {t("about.source")}
    </a>
  );
}
