// RustMail Spreadsheets: home (/sheets) and editor (/sheets/:id). Lazy-loaded from App.tsx.
import { useMemo } from "react";
import { Route, Routes, useParams } from "react-router-dom";
import { OfficeHome, type OfficeTemplate } from "../office";
import { SheetEditor } from "./SheetEditor";
import { previewOf } from "./formats";
import { workbookUpdate, type WorkbookData } from "./io/build";
import { TEMPLATES } from "./model/templates";
import { useT } from "./i18n";
import "./sheets.css";

/** Thumbnail: the template's first cells. */
function Thumb({ data }: { data: WorkbookData }) {
  const sh = data.sheets[0];
  const rows: string[][] = Array.from({ length: 7 }, () => Array(4).fill(""));
  const head = new Set<number>();
  for (const c of sh?.cells ?? []) {
    if (c.r < 7 && c.c < 4) {
      rows[c.r][c.c] = typeof c.raw === "string" && c.raw.startsWith("=") ? "123" : c.raw === undefined || typeof c.raw === "boolean" ? "" : typeof c.raw === "number" ? "123" : String(c.raw);
      if (c.style?.bg && c.style.fc === "#ffffff") head.add(c.r);
    }
  }
  return (
    <span className="sh-tpl-thumb" aria-hidden="true">
      {rows.map((r, i) => (
        <span key={i} className={"sh-tpl-row" + (head.has(i) ? " head" : "")}>
          {r.map((x, j) => (
            <span key={j}>{x}</span>
          ))}
        </span>
      ))}
    </span>
  );
}

function Home() {
  const t = useT();
  const templates: OfficeTemplate[] = useMemo(
    () =>
      TEMPLATES.map((tpl) => {
        const data = tpl.build();
        return {
          id: tpl.id,
          name: tpl.name,
          title: tpl.id === "blank" ? t("home.untitled") : tpl.name,
          thumb: <Thumb data={data} />,
          build: tpl.id === "blank" ? undefined : async () => ({ update: workbookUpdate(tpl.build()), preview: previewOf(data) }),
        };
      }),
    [t],
  );
  return <OfficeHome kind="sheet" app="sheets" templates={templates} accept=".xlsx,.xlsm,.csv,.tsv" />;
}

function EditorRoute() {
  const { id = "" } = useParams();
  return <SheetEditor key={id} id={id} />;
}

export default function SheetsApp() {
  return (
    <Routes>
      <Route index element={<Home />} />
      <Route path=":id" element={<EditorRoute />} />
    </Routes>
  );
}
