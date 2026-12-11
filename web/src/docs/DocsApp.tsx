// RustMail Documentos: /docs (inicio con plantillas y recientes) y /docs/:id (editor). Se carga bajo demanda.
import { lazy, Suspense } from "react";
import { Route, Routes } from "react-router-dom";
import { OfficeHome } from "../office/OfficeHome";
import { Spinner } from "../lib/ui";
import { DOC_TEMPLATES } from "./templates";
import "./docs.css";

const DocsEditorPage = lazy(() => import("./DocsEditor"));

export default function DocsApp() {
  return (
    <Routes>
      <Route index element={<OfficeHome kind="doc" app="docs" templates={DOC_TEMPLATES} accept=".docx,.html,.htm,.md,.markdown,.txt" />} />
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
