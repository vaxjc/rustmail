// API pública de la capa común de los editores (ver docs/office-internals.md).
export { officeApi, toB64, fromB64, type OfficeKind, type OfficeComment, type OfficeVersion, type Snapshot } from "./officeApi";
export { OfficeProvider, useCollab, usePeers, userColor, type CollabState, type CollabRole, type CollabUser, type ControlMessage, type Peer } from "./collab";
export { EditorShell, useOfficeShell, type EditorShellProps, type OfficeShellApi, type ShellPanel } from "./EditorShell";
export { Menubar, DropMenu, type MenuDef, type MenuEntry } from "./Menubar";
export { CommentsPanel, useComments, groupThreads, type CommentAnchorAdapter, type Thread } from "./CommentsPanel";
export { VersionHistory } from "./VersionHistory";
export { OfficeHome, type OfficeTemplate } from "./OfficeHome";
export {
  registerExport,
  registerImport,
  registerLazyImport,
  exportsFor,
  importerFor,
  convertibleKind,
  loadImporter,
  downloadBlob,
  fileName,
  type ExportFormat,
  type ImportFormat,
  type ExportContext,
} from "./convert";
export { KINDS, editorPath, isOfficeKind, type KindInfo } from "./kinds";
