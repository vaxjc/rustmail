// RustMail Documents: /docs (home with templates and recent files) and /docs/:id (editor). Lazy-loaded.
import { lazy, Suspense } from "react";
import { Route, Routes } from "react-router-dom";
import { OfficeHome } from "../office/OfficeHome";
import { Spinner } from "../lib/ui";
import { docTemplates } from "./templates";
import { useT } from "./i18n";
import "./docs.css";

const DocsEditorPage = lazy(() => import("./DocsEditor"));

export default function DocsApp() {
  useT(); // re-renders (and re-translates the templates) when the language changes
  return (
    <Routes>
      <Route index element={<OfficeHome kind="doc" app="docs" templates={docTemplates()} accept=".docx,.html,.htm,.md,.markdown,.txt" />} />
      <Route
        path=":id"
        element={
          <Suspense
            fallback={
              <div className="center-screen">
                <Spinner />
              </div>
            }
          >
            <DocsEditorPage />
          </Suspense>
        }
      />
    </Routes>
  );
}
