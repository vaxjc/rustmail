# Editores de RustMail por dentro (capa común «office»)

Guía para quien construya un editor sobre la capa común (Documentos, Hojas de cálculo, Presentaciones).
La capa da: colaboración en tiempo real con Yjs, guardado con versiones de Drive, comentarios anclados,
historial de versiones, el armazón de la interfaz (barra superior, menús, paneles), la página de inicio
con plantillas y un registro de importación/exportación. **Esta API es estable**: si necesitas algo más,
pídelo; no edites `src/office/` ni `web/src/office/` (los mantiene Documentos).

## Piezas

| Archivo | Qué hay |
|---|---|
| `migrations/0018_office.sql` | `office_updates` (diario Yjs sin compactar), `office_comments`, `office_version_names` |
| `src/office/mod.rs` | `Hub` (salas en memoria), `Room`, `Snapshot`, `new_doc`, `encode_state`, `apply_update` |
| `src/office/sync.rs` | Protocolo y-sync + awareness (binario lib0) y mensajes de control |
| `src/office/http.rs` | Rutas `/api/office/...` y el WebSocket `/api/office/{id}/ws` |
| `src/office/comments.rs` | Comentarios: CRUD, permisos, menciones |
| `src/office/docmd.rs` | Solo Documentos: Markdown ↔ árbol Yjs de TipTap (MCP `docs_*`) |
| `web/src/office/` | Cliente: `officeApi`, `OfficeProvider`/`useCollab`, `EditorShell`, `CommentsPanel`, `VersionHistory`, `OfficeHome`, `convert`, `kinds`. Importa desde `web/src/office` (barril `index.ts`) |

## Modelo

- Un documento es un **documento nativo de Drive** (`Kind::Doc|Sheet|Slides`, ver `drive-internals.md`). Su
  JSON es una *instantánea*:
  ```json
  {"format": "rustmail.office/1", "kind": "sheet", "epoch": "ep_…", "ydoc": "<estado Yjs v1 en base64>", "text": "vista previa"}
  ```
  Todo el contenido vive en el `Y.Doc`; **cada editor decide su estructura** (tipos raíz, nombres). Documentos usa el
  `Y.XmlFragment` `"default"` (TipTap) y el `Y.Map` `"settings"`. Elegid nombres propios (p. ej. `"sheets"`, `"slides"`).
- Mientras alguien lo tiene abierto, el servidor mantiene un `yrs::Doc` en memoria (una *sala*), aplica y reenvía los
  cambios y los apunta en `office_updates`. Cada ~8 s sin cambios (o cada 90 s con cambios continuos, y al cerrarse la
  última conexión) **compacta**: `write_document` en Drive (versión nueva, autor = quien hizo el último cambio) y vacía
  el diario. Tras un reinicio, el diario pendiente se reaplica al abrir.
- **Época** (`epoch`): restaurar una versión crea una época nueva; las conexiones abiertas reciben `reset` y el cliente
  descarta su `Y.Doc` y resincroniza (los cambios de otra época nunca se mezclan). `OfficeProvider` lo hace solo:
  vuestro editor debe volver a montarse cuando cambia `state.generation` (usad `key={state.generation}`).
- **Permisos** (los de Drive): lector = ver + presencia; comentarista = además comentar; editor/propietario = cambiar.
  El servidor descarta los cambios Yjs de quien no es editor y reescribe la presencia con el nombre/correo reales.
  Si se deja de compartir mientras está abierto, la conexión se corta (se comprueba cada 20 s).

## Servidor (Rust)

```rust
use rustmail::office::{self, Hub};
// En los manejadores: st.office es Arc<Hub>; Drive::new(st.db.clone(), st.ing.blobs.clone()).

// Crear (estado inicial opcional: actualización Yjs v1, o un cierre que escribe en el Doc).
let item = Hub::create(&drive, &user, parent, Kind::Sheet, "Presupuesto", Some(&update), Some("vista previa")).await?;
let item = Hub::create_with(&drive, &user, parent, Kind::Sheet, "Presupuesto", |doc| { /* transact_mut… */ Ok(()) }, None).await?;

// Leer (lector): en memoria si está abierto; si no, Drive + diario.
let (item, csv) = st.office.read(&drive, &user, &id, |doc: &yrs::Doc| to_csv(doc)).await?;

// Cambiar (editor): en vivo para quien lo tenga abierto, con diario y versión nueva en Drive al terminar.
let n = st.office.edit(&drive, &user, &id, |doc| { let mut t = doc.transact_mut(); /* … */ 3 }).await?;

st.office.flush(&id).await?;                       // guardar ya lo pendiente
st.office.restore(&drive, &user, &id, version).await?;
st.office.notify(&id, &json!({"t": "loquesea"})).await;   // control a los conectados
```

- Usad `office::new_doc()` (posiciones UTF-16, como JavaScript) si creáis `yrs::Doc` a mano.
- Dentro de `get_or_insert_*` no debe haber otra transacción abierta (regla de yrs).
- La vista previa (`text` de la instantánea, miniaturas de Drive) la calcula el servidor para Documentos; para hojas y
  presentaciones la manda el editor con `provider.sendControl({t: "preview", text})` (máx. 1200 caracteres) y se guarda
  en la siguiente compactación. Al crear, pasad `preview`.
- MCP: vuestras herramientas pueden llamar a vuestras rutas HTTP como `src/api/mcp/docs.rs` (`docs_*`).
  En el asistente, las de escritura piden confirmación por defecto; las de solo lectura se añaden a `READ_ONLY` en
  `src/api/ai_agent.rs`.

## API HTTP (`/api/office`)

| Ruta | Quién | Qué |
|---|---|---|
| `POST /office/items` `{kind, name?, parent_id?, ydoc?, preview?, markdown?, text?}` | editor de la carpeta | Crea; `ydoc` = estado inicial base64; `markdown`/`text` solo `doc`. Devuelve `{item, url}` |
| `GET /office/items/{id}/info` | lector | `{item, path, present, url}` (marca como visto) |
| `GET /office/previews?ids=a,b` | lector | `{previews: {id: texto}}` (miniaturas) |
| `POST /office/items/{id}/flush` | editor | Guarda lo pendiente → `{version, item}` |
| `GET /office/items/{id}/versions` | lector | Versiones de Drive con `name` y `current` |
| `POST /office/items/{id}/versions/name` `{version?, name}` | editor | Nombra una versión (sin `version`: guarda y nombra la actual; `name` vacío lo quita) |
| `POST /office/items/{id}/restore` `{version}` | editor | Restaura como versión nueva (época nueva) |
| `GET/POST /office/items/{id}/comments` | lector / comentarista | Lista / crea `{body, anchor?, quote?, parent_id?}` → `{comment, notified, mentioned_without_access}` |
| `PATCH/DELETE /office/items/{id}/comments/{cid}` | ver abajo | `{body?, resolved?, anchor?}` |
| `GET /office/items/{id}/doc?format=markdown\|text`, `POST …/doc/append`, `POST …/doc/replace` | Documentos | Solo `kind = doc` |
| `GET /office/{id}/ws?epoch=…` | lector, solo sesión web | WebSocket de colaboración |

La versión de Drive de una instantánea se lee con `GET /api/drive/items/{id}/content?version=N` (JSON de arriba).

**Comentarios**: comentar, responder y resolver/reabrir = comentarista o más; editar el texto = su autor; borrar = su
autor o un editor (borra el hilo entero si es raíz). Responder a un hilo resuelto lo reabre. `anchor` es **opaco**
(≤ 8 KB): cada editor guarda lo que necesite (Documentos: posiciones relativas Yjs; hojas: p. ej. `{"sheet":…,"cell":"B4"}`
en JSON). Las menciones `@correo@dominio` avisan por correo (con enlace `/{docs|sheets|slides}/{id}?comment={cid}`) a
quien tiene acceso; las demás vuelven en `mentioned_without_access`. Tras cada cambio se avisa a la sala con `{t: "comments"}`.

## WebSocket

Binario lib0, compatible con `y-protocols`: `0` sync (`0` paso 1, `1` paso 2, `2` actualización), `1` awareness,
`2` permiso denegado, `3` pedir awareness, `100` control JSON. Control del servidor: `hello {role, epoch, version, user}`,
`saved {at}` (tras guardar en el diario un cambio tuyo), `version {version}` (tras compactar), `reset {epoch, version}`,
`comments`, `meta` (nombre/estrella cambiados), `role {role}`, `pong`. Del cliente: `preview {text}`, `meta`, `ping`.

## Cliente (`web/src/office`)

```tsx
import { useCollab, EditorShell, OfficeHome, registerExport, registerLazyImport, type MenuDef } from "../office";

// Ruta /sheets/:id (cargad el editor con React.lazy en App.tsx).
function SheetEditor({ id }: { id: string }) {
  const { user } = useAuth();
  const { provider, state } = useCollab(id, user && { name: user.name, email: user.email });
  const menus: MenuDef[] = [{ id: "edit", label: "Editar", items: [{ label: "Deshacer", shortcut: "Ctrl+Z", onClick: undo }] } /* Ver, Insertar, Formato, Herramientas… */];
  return (
    <EditorShell kind="sheet" itemId={id} provider={provider} state={state} menus={menus}
      toolbar={<MiBarra />} comments={adapter} renderPreview={(doc) => <VistaSoloLectura doc={doc} />}
      exportApp={() => miModelo}>
      {provider && state?.synced !== undefined && <Rejilla key={state.generation} doc={provider.doc} awareness={provider.awareness} readOnly={!provider.canEdit} />}
    </EditorShell>
  );
}
```

- `useCollab(id, user)` → `{provider, state}`. `provider.doc` (`Y.Doc`) y `provider.awareness` (y-protocols) **cambian
  tras un `reset`**: montad el editor con `key={state.generation}`. `state`: `status` (`connecting|online|offline`),
  `synced`, `role`, `saving`, `savedAt`, `version`, `denied`. `provider.canEdit`, `provider.canComment`,
  `provider.onControl(fn)`, `provider.sendControl(msg)`. Los cambios hechos sin conexión quedan en el `Y.Doc` y se envían
  al reconectar (reintento con espera creciente y al volver la red).
- Presencia: poned en `provider.awareness` lo que queráis (`setLocalStateField("cursor", …)`); el campo `user`
  (`{name, email, color}`) ya lo pone el proveedor. `usePeers(provider, state.generation)` da la lista de personas.
- `EditorShell` pone la barra superior (icono → inicio, título editable que renombra en Drive, estrella, carpeta, estado
  «Guardado · hace N s» / «Guardando…» / «Sin conexión», avatares, historial, comentarios, «Compartir» con el diálogo de
  Drive), el menú **Archivo** completo (nuevo, desde plantilla, abrir con el selector de Drive, hacer una copia,
  compartir, descargar como (formatos registrados), imprimir, historial, nombrar versión, mover, papelera; más
  `fileExtra`) y vuestros `menus`. En móvil los menús van en «≡». Atajos: Ctrl+Alt+M comentar, Ctrl+P imprimir
  (`onPrint`), Ctrl+S guardar ya. Dentro, `useOfficeShell()` da `{item, canEdit, canComment, startComment, openPanel,
  activeComment, setActiveComment, exportAs}`.
- Comentarios: `CommentAnchorAdapter { capture(): {anchor, quote} | null; exists?(anchor); focus?(anchor); highlight?(threads, active) }`.
- Historial: el panel lista versiones, guarda lo pendiente al abrirse, previsualiza con `renderPreview(doc)` y restaura.
- Inicio: `<OfficeHome kind="sheet" app="sheets" templates={[…]} accept=".xlsx,.csv" />` (galería, importar, recientes
  con miniatura). Plantilla: `{id, name, thumb: ReactNode, title?, build?: async () => ({update, preview})}` (sin `build`
  = en blanco).
- Conversión: `registerExport({kind, id: "xlsx", label: "Microsoft Excel (.xlsx)", ext: "xlsx", export: async ({doc, title, app}) => blob})`
  (devolved `null` si lo gestionáis vosotros, p. ej. PDF por impresión) y `registerImport({kind, id, label, exts, mimes,
  import: async (file, name) => ({update, preview})})`. Registradlos en el módulo del editor (carga diferida). Para que
  Drive ofrezca «Abrir con…» sin cargar el editor, registrad en un módulo pequeño que importe `App.tsx`:
  `registerLazyImport("sheet", [".xlsx", ".csv"], [mimes…], () => import("./sheets/formats"))`.
- `KINDS` (`web/src/office/kinds.tsx`): nombre, ruta, color e icono de cada tipo; `editorPath(item)`.
- Barra de herramientas: clases compartidas en `office.css` — `.ofc-tb` (botón de icono; `.on` activo, `:disabled`),
  `.ofc-tb-sep` (separador vertical) y `.ofc-tb-grow` (relleno flexible). Pasad la barra a `EditorShell` en `toolbar`.
- Miniaturas en Drive: `OfficeThumb` (`web/src/office/DriveThumb.tsx`) pide por lotes `officeApi.previews` (el campo
  `preview` que guardáis en la instantánea) y lo cachea por `id:version`; Drive ya lo usa para los tres tipos.
- Menús: las entradas con `sub` abren submenú al pasar el ratón o al hacer clic (en táctil, el clic alterna).
- CSP: la app sirve `connect-src 'self'`, así que no uséis `fetch()` sobre URL `blob:`/`data:` ajenas; decodificad
  `data:` a mano (ver `docs/formats.ts`).

## Integración (qué tocar al publicar un editor)

1. `web/src/App.tsx`: rutas `/sheets` (inicio) y `/sheets/:id` con `React.lazy` (ya están las de `/docs`).
2. `web/src/shell/AppShell.tsx`: descomentad vuestra entrada en `APPS` (el tipo `AppId` ya incluye `sheets` y `slides`;
   colores `.app-sheets`/`.app-slides` ya en `styles.css`).
3. `web/src/drive/DriveApp.tsx`: en `NEW_OFFICE` marcad vuestro tipo como disponible (`ready: true`). Doble clic y
   «Abrir» ya llevan a `editorPath(item)` para los tres tipos.
4. Importación desde Drive: `registerLazyImport` (ver arriba) en `web/src/office/lazyFormats.ts`… o en vuestro propio
   módulo importado desde `App.tsx`.

## Límites conocidos

- El diario `office_updates` guarda los cambios recientes en SQLite hasta la compactación (segundos); el contenido
  definitivo siempre va por la API de Drive (cifrado incluido).
- Las versiones se recortan a `max_versions` de Drive, también las que tienen nombre.
- Restaurar descarta los cambios sin conexión de quien estuviera desconectado en ese momento.
