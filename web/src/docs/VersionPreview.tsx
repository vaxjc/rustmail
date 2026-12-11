// Vista de solo lectura de una versión anterior (historial de versiones).
import { useMemo } from "react";
import type * as Y from "yjs";
import { EditorContent, useEditor } from "@tiptap/react";
import { baseExtensions } from "./extensions";
import { docJSON } from "./formats";

export function VersionPreview({ doc }: { doc: Y.Doc }) {
  const content = useMemo(() => docJSON(doc), [doc]);
  const editor = useEditor({ extensions: baseExtensions({ placeholder: "" }), content, editable: false, editorProps: { attributes: { class: "doc-prose", "aria-label": "Versión anterior (solo lectura)" } } }, [content]);
  return (
    <div className="doc-canvas pageless doc-version-preview">
      <div className="doc-page">
        <EditorContent editor={editor} />
      </div>
    </div>
  );
}
