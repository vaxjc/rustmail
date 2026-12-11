# RustMail editor internals (shared "office" layer)

A guide for anyone building an editor on the shared layer (Documents, Spreadsheets, Presentations).
The layer provides: real-time collaboration with Yjs, saving with Drive versions, anchored comments,
version history, the interface shell (top bar, menus, panels), the home page with templates and an
import/export registry. **This API is stable**: if you need something more, ask for it; don't edit
`src/office/` or `web/src/office/` (they're maintained by Documents).

## Components

| File | What's there |
|---|---|
| `migrations/` | `office_updates` (uncompacted Yjs log), `office_comments`, `office_version_names` |
| `src/office/mod.rs` | `Hub` (in-memory rooms), `Room`, `Snapshot`, `new_doc`, `encode_state`, `apply_update` |
| `src/office/sync.rs` | y-sync + awareness protocol (lib0 binary) and control messages |
| `src/office/http.rs` | Routes `/api/office/...` and the `/api/office/{id}/ws` WebSocket |
| `src/office/comments.rs` | Comments: CRUD, permissions, mentions |
| `src/office/docmd.rs` | Documents only: Markdown ↔ TipTap Yjs tree (MCP `docs_*`) |
| `web/src/office/` | Client: `officeApi`, `OfficeProvider`/`useCollab`, `EditorShell`, `CommentsPanel`, `VersionHistory`, `OfficeHome`, `convert`, `kinds`. Import from `web/src/office` (the `index.ts` barrel) |

## Model

- A document is a **native Drive document** (`Kind::Doc|Sheet|Slides`, see `drive-internals.md`). Its
  JSON is a *snapshot*:
  ```json
  {"format": "rustmail.office/1", "kind": "sheet", "epoch": "ep_…", "ydoc": "<Yjs v1 state in base64>", "text": "preview"}
  ```
  All content lives in the `Y.Doc`; **each editor decides its structure** (root types, names). Documents uses the
  `Y.XmlFragment` `"default"` (TipTap) and the `Y.Map` `"settings"`. Pick your own names (e.g. `"sheets"`, `"slides"`).
- While someone has it open, the server keeps a `yrs::Doc` in memory (a *room*), applies and relays changes and
  records them in `office_updates`. After ~8 s without changes (or every 90 s with continuous changes, and when the
  last connection closes) it **compacts**: `write_document` in Drive (new version, author = whoever made the last change) and
  clears the log. After a restart, the pending log is replayed when the document is opened.
- **Epoch** (`epoch`): restoring a version creates a new epoch; open connections receive `reset` and the client
  discards its `Y.Doc` and resyncs (changes from another epoch are never merged). `OfficeProvider` does this on its own:
  your editor must remount when `state.generation` changes (use `key={state.generation}`).
- **Permissions** (Drive's): viewer = view + presence; commenter = also comment; editor/owner = change.
  The server discards Yjs changes from non-editors and rewrites presence with the real name/email.
  If sharing is removed while it's open, the connection is cut (checked every 20 s).

## Server (Rust)

```rust
use rustmail::office::{self, Hub};
// In handlers: st.office is Arc<Hub>; Drive::new(st.db.clone(), st.ing.blobs.clone()).

// Create (optional initial state: a Yjs v1 update, or a closure that writes into the Doc).
let item = Hub::create(&drive, &user, parent, Kind::Sheet, "Budget", Some(&update), Some("preview")).await?;
let item = Hub::create_with(&drive, &user, parent, Kind::Sheet, "Budget", |doc| { /* transact_mut… */ Ok(()) }, None).await?;

// Read (viewer): from memory if open; otherwise Drive + log.
let (item, csv) = st.office.read(&drive, &user, &id, |doc: &yrs::Doc| to_csv(doc)).await?;

// Change (editor): live for whoever has it open, with a log entry and a new Drive version when done.
let n = st.office.edit(&drive, &user, &id, |doc| { let mut t = doc.transact_mut(); /* … */ 3 }).await?;

st.office.flush(&id).await?;                       // save pending changes now
st.office.restore(&drive, &user, &id, version).await?;
st.office.notify(&id, &json!({"t": "whatever"})).await;   // control message to connected clients
```

- Use `office::new_doc()` (UTF-16 positions, like JavaScript) if you create a `yrs::Doc` by hand.
- There must be no other open transaction inside `get_or_insert_*` (a yrs rule).
- The preview (the snapshot's `text`, Drive thumbnails) is computed by the server for Documents; for spreadsheets and
  presentations the editor sends it with `provider.sendControl({t: "preview", text})` (max. 1200 characters) and it's saved
  at the next compaction. Pass `preview` when creating.
- MCP: your tools can call your HTTP routes like `src/api/mcp/docs.rs` does (`docs_*`).
  In the Assistant, write tools ask for confirmation by default; read-only ones are added to `READ_ONLY` in
  `src/api/ai_agent.rs`.

## HTTP API (`/api/office`)

| Route | Who | What |
|---|---|---|
| `POST /office/items` `{kind, name?, parent_id?, ydoc?, preview?, markdown?, text?}` | editor of the folder | Creates; `ydoc` = base64 initial state; `markdown`/`text` only for `doc`. Returns `{item, url}` |
| `GET /office/items/{id}/info` | viewer | `{item, path, present, url}` (marks as viewed) |
| `GET /office/previews?ids=a,b` | viewer | `{previews: {id: text}}` (thumbnails) |
| `POST /office/items/{id}/flush` | editor | Saves pending changes → `{version, item}` |
| `GET /office/items/{id}/versions` | viewer | Drive versions with `name` and `current` |
| `POST /office/items/{id}/versions/name` `{version?, name}` | editor | Names a version (without `version`: saves and names the current one; an empty `name` removes it) |
| `POST /office/items/{id}/restore` `{version}` | editor | Restores as a new version (new epoch) |
| `GET/POST /office/items/{id}/comments` | viewer / commenter | Lists / creates `{body, anchor?, quote?, parent_id?}` → `{comment, notified, mentioned_without_access}` |
| `PATCH/DELETE /office/items/{id}/comments/{cid}` | see below | `{body?, resolved?, anchor?}` |
| `GET /office/items/{id}/doc?format=markdown\|text`, `POST …/doc/append`, `POST …/doc/replace` | Documents | Only `kind = doc` |
| `GET /office/{id}/ws?epoch=…` | viewer, web session only | Collaboration WebSocket |

The Drive version of a snapshot is read with `GET /api/drive/items/{id}/content?version=N` (the JSON above).

**Comments**: commenting, replying and resolving/reopening = commenter or above; editing the text = its author; deleting = its
author or an editor (deletes the whole thread if it's the root). Replying to a resolved thread reopens it. `anchor` is **opaque**
(≤ 8 KB): each editor stores whatever it needs (Documents: Yjs relative positions; spreadsheets: e.g. `{"sheet":…,"cell":"B4"}`
as JSON). `@user@domain` mentions notify by email (with a `/{docs|sheets|slides}/{id}?comment={cid}` link) those
who have access; the rest come back in `mentioned_without_access`. After each change the room is notified with `{t: "comments"}`.

## WebSocket

lib0 binary, compatible with `y-protocols`: `0` sync (`0` step 1, `1` step 2, `2` update), `1` awareness,
`2` permission denied, `3` query awareness, `100` JSON control. Server control messages: `hello {role, epoch, version, user}`,
`saved {at}` (after one of your changes is saved to the log), `version {version}` (after compaction), `reset {epoch, version}`,
`comments`, `meta` (name/star changed), `role {role}`, `pong`. From the client: `preview {text}`, `meta`, `ping`.

## Client (`web/src/office`)

```tsx
import { useCollab, EditorShell, OfficeHome, registerExport, registerLazyImport, type MenuDef } from "../office";

// Route /sheets/:id (load the editor with React.lazy in App.tsx).
function SheetEditor({ id }: { id: string }) {
  const { user } = useAuth();
  const { provider, state } = useCollab(id, user && { name: user.name, email: user.email });
  const menus: MenuDef[] = [{ id: "edit", label: "Edit", items: [{ label: "Undo", shortcut: "Ctrl+Z", onClick: undo }] } /* View, Insert, Format, Tools… */];
  return (
    <EditorShell kind="sheet" itemId={id} provider={provider} state={state} menus={menus}
      toolbar={<MyToolbar />} comments={adapter} renderPreview={(doc) => <ReadOnlyView doc={doc} />}
      exportApp={() => myModel}>
      {provider && state?.synced !== undefined && <Grid key={state.generation} doc={provider.doc} awareness={provider.awareness} readOnly={!provider.canEdit} />}
    </EditorShell>
  );
}
```

- `useCollab(id, user)` → `{provider, state}`. `provider.doc` (`Y.Doc`) and `provider.awareness` (y-protocols) **change
  after a `reset`**: mount the editor with `key={state.generation}`. `state`: `status` (`connecting|online|offline`),
  `synced`, `role`, `saving`, `savedAt`, `version`, `denied`. `provider.canEdit`, `provider.canComment`,
  `provider.onControl(fn)`, `provider.sendControl(msg)`. Changes made offline stay in the `Y.Doc` and are sent
  on reconnect (retry with increasing backoff and when the network comes back).
- Presence: put whatever you like in `provider.awareness` (`setLocalStateField("cursor", …)`); the `user` field
  (`{name, email, color}`) is already set by the provider. `usePeers(provider, state.generation)` gives the list of people.
- `EditorShell` provides the top bar (icon → home, editable title that renames in Drive, star, folder, status
  "Saved · N s ago" / "Saving…" / "Offline", avatars, history, comments, "Share" with the Drive
  dialog), the full **File** menu (new, from template, open with the Drive picker, make a copy,
  share, download as (registered formats), print, history, name version, move, trash; plus
  `fileExtra`) and your `menus`. On mobile the menus go under "≡". Shortcuts: Ctrl+Alt+M comment, Ctrl+P print
  (`onPrint`), Ctrl+S save now. Inside it, `useOfficeShell()` gives `{item, canEdit, canComment, startComment, openPanel,
  activeComment, setActiveComment, exportAs}`.
- Comments: `CommentAnchorAdapter { capture(): {anchor, quote} | null; exists?(anchor); focus?(anchor); highlight?(threads, active) }`.
- History: the panel lists versions, saves pending changes when opened, previews with `renderPreview(doc)` and restores.
- Home: `<OfficeHome kind="sheet" app="sheets" templates={[…]} accept=".xlsx,.csv" />` (gallery, import, recent files
  with thumbnails). Template: `{id, name, thumb: ReactNode, title?, build?: async () => ({update, preview})}` (without `build`
  = blank).
- Conversion: `registerExport({kind, id: "xlsx", label: "Spreadsheet (.xlsx)", ext: "xlsx", export: async ({doc, title, app}) => blob})`
  (return `null` if you handle it yourself, e.g. PDF through printing) and `registerImport({kind, id, label, exts, mimes,
  import: async (file, name) => ({update, preview})})`. Register them in the editor's module (lazy-loaded). For
  Drive to offer "Open with…" without loading the editor, register in a small module imported by `App.tsx`:
  `registerLazyImport("sheet", [".xlsx", ".csv"], [mimes…], () => import("./sheets/formats"))`.
- `KINDS` (`web/src/office/kinds.tsx`): name, route, color and icon of each type; `editorPath(item)`.
- Toolbar: shared classes in `office.css` — `.ofc-tb` (icon button; `.on` active, `:disabled`),
  `.ofc-tb-sep` (vertical separator) and `.ofc-tb-grow` (flexible filler). Pass the toolbar to `EditorShell` in `toolbar`.
- Thumbnails in Drive: `OfficeThumb` (`web/src/office/DriveThumb.tsx`) batches requests to `officeApi.previews` (the
  `preview` field you save in the snapshot) and caches it by `id:version`; Drive already uses it for all three types.
- Menus: entries with `sub` open a submenu on hover or click (on touch devices, clicking toggles it).
- CSP: the app serves `connect-src 'self'`, so don't `fetch()` foreign `blob:`/`data:` URLs; decode
  `data:` by hand (see `docs/formats.ts`).

## Integration (what to touch when publishing an editor)

1. `web/src/App.tsx`: routes `/sheets` (home) and `/sheets/:id` with `React.lazy` (like the `/docs` ones).
2. `web/src/shell/AppShell.tsx`: add your entry to `APPS` (the `AppId` type already includes `sheets` and `slides`;
   the `.app-sheets`/`.app-slides` colors are already in `styles.css`).
3. `web/src/drive/DriveApp.tsx`: in `NEW_OFFICE`, mark your type as available (`ready: true`). Double-click and
   "Open" already go to `editorPath(item)` for all three types.
4. Import from Drive: `registerLazyImport` (see above) in `web/src/office/lazyFormats.ts`… or in your own
   module imported from `App.tsx`.

## Known limits

- The `office_updates` log keeps recent changes in PostgreSQL until compaction (seconds); the final
  content always goes through the Drive API (encryption included).
- Versions are trimmed to Drive's `max_versions`, named ones included.
- Restoring discards offline changes from anyone who was disconnected at that moment.
