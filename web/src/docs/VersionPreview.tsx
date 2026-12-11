// Read-only view of an earlier version (version history).
import { useMemo } from "react";
import type * as Y from "yjs";
import { EditorContent, useEditor } from "@tiptap/react";
import { baseExtensions } from "./extensions";
import { docJSON } from "./formats";
import { useT } from "./i18n";

export function VersionPreview({ doc }: { doc: Y.Doc }) {
  const t = useT();
  const content = useMemo(() => docJSON(doc), [doc]);
  const editor = useEditor({ extensions: baseExtensions({ placeholder: "" }), content, editable: false, editorProps: { attributes: { class: "doc-prose", "aria-label": t("editor.versionPreview") } } }, [content, t]);
  return (
    <div className="doc-canvas pageless doc-version-preview" style={{ ["--doc-page-break-label" as string]: JSON.stringify(t("menu.pageBreak")) }}>
      <div className="doc-page">
        <EditorContent editor={editor} />
      </div>
    </div>
  );
}
