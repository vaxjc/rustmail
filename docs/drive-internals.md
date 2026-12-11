# RustMail Drive por dentro

Guía para quien construya sobre Drive (los editores de documentos, hojas de cálculo y presentaciones,
u otros módulos del servidor). Describe el modelo de datos, los permisos y la API interna en Rust
(`rustmail::drive`). La API HTTP está en `src/api/drive.rs` y sigue las mismas reglas.

## Piezas

| Archivo | Qué hay |
|---|---|
| `migrations/0013_drive.sql` | Tablas `drive_*` |
| `src/drive/mod.rs` | `Drive`, `Item`, `Kind`, `Role`, `DriveError`, permisos, carpetas, mover/copiar, papelera, búsqueda, cuota |
| `src/drive/content.rs` | Contenido: crear/escribir archivos en flujo, versiones, documentos nativos, subidas reanudables, barrido periódico |
| `src/drive/sharing.rs` | Compartir con personas y grupos, enlaces (`/d/{token}`) |
| `src/drive/storage.rs` | Ajustes de almacenamiento (`settings`, clave `drive`): disco local o S3 compatible |
| `src/blob.rs`, `src/blob/s3.rs` | Almacén de bytes: disco y S3 (firma SigV4 propia, subidas por partes, lecturas por rangos) |
| `src/api/drive.rs` | Rutas `/api/drive/...`, `/api/admin/drive/...` |
| `src/api/mcp/drive.rs` | Herramientas MCP `drive_*` |
| `src/bin/rustmail-cli/drive.rs` | `rustmail-cli drive ...` |

## Modelo

- **Elemento** (`drive_items`): carpeta, archivo o documento nativo. `kind` ∈ `folder`, `file`, `doc`,
  `sheet`, `slides`. Cada elemento tiene `owner_user_id`, `parent_id` (NULL = raíz de «Mi unidad»),
  `name`, `mime`, `size`, `blob_id` (contenido actual), `version`, `created_by`/`modified_by`,
  fechas y `trashed_at`/`trash_root`.
- **Un árbol, un propietario.** Todo lo que hay dentro de una carpeta es del propietario de la carpeta,
  aunque lo cree otra persona (un editor): ocupa la cuota del propietario y `created_by` recuerda quién
  lo subió. Por eso mover entre unidades de distintos propietarios no está permitido; se copia.
- **Contenido** (`drive_blobs`): bytes inmutables en un almacén (`backend` = `local` o `s3`, `key`,
  `size`, `sha256`). Nunca se direcciona por nombre de archivo: las claves son
  `drive/AAAA/MM/DD/<ulid>` generadas por el servidor, así que el recorrido de rutas es imposible.
  Cada blob recuerda su almacén: cambiar de disco a S3 no rompe lo anterior. Los blobs se comparten
  entre versiones, copias y (si se activa) contenidos idénticos (deduplicación por SHA-256); se borran
  cuando nada los referencia.
- **Versiones** (`drive_versions`): cada escritura de contenido sube `version` y guarda la anterior;
  se conservan las últimas `max_versions` (10 por defecto, ajuste de administración).
- **Papelera**: tirar algo marca `trashed_at` en el elemento (con `trash_root = 1`) y en todo lo de
  dentro (con `trash_root = 0`); restaurar lo revierte. A los 30 días (`TRASH_DAYS`) se borra para
  siempre (al consultar la papelera y en un barrido cada hora).

## Permisos

`Role` es ordenable: `Viewer` (lector) < `Commenter` (comentarista) < `Editor` < `Owner`.

El rol de un usuario sobre un elemento (`Drive::role_of`) es:

1. `Owner` si es el propietario.
2. Si el elemento está en la papelera y no es el propietario: ninguno.
3. Si no, el mayor rol compartido con él (directamente o con un grupo al que pertenece, es decir, un
   alias de la organización del que es destinatario) **en el propio elemento o en cualquier carpeta
   antecesora** (se hereda hacia abajo).

Los enlaces (`drive_links`) **no** dan acceso por id: solo a través de `/d/{token}` y
`/api/drive/public/{token}...`, y solo a lo que cuelga del elemento enlazado.

Qué permite cada rol:

| Acción | Lector | Comentarista | Editor | Propietario |
|---|---|---|---|---|
| Ver, previsualizar, descargar, copiar a su unidad, destacar | sí | sí | sí | sí |
| (Futuro) comentar en documentos | no | sí | sí | sí |
| Subir dentro, renombrar, mover dentro del árbol, escribir contenido, tirar a la papelera, compartir, enlace | no | no | sí | sí |
| Restaurar, borrar para siempre | no | no | no | sí |

Sin acceso → `DriveError::NotFound` (HTTP 404: no se revela que existe). Con acceso pero insuficiente →
`DriveError::Forbidden` (403).

## API interna

```rust
use rustmail::drive::{Drive, DriveError, Kind, Role};

// Un manejador por petición; barato (clona el pool y el almacén local).
let drive = Drive::new(state.db.clone(), state.ing.blobs.clone());
```

### Comprobar permisos

```rust
drive.can(&user, &item_id, Role::Editor).await?            // -> anyhow::Result<bool>
drive.role_of(&user.id, &item_id).await?                   // -> Option<Role>
let item = drive.access(&user, &item_id, Role::Viewer).await?; // -> DResult<Item>; 404/403 ya resueltos
```

Usa `access` en los manejadores: devuelve el `Item` (con `role` del usuario rellenado) o el error
correcto. `DriveError` se convierte en `ApiError` con `?` dentro de `src/api`.

### Documentos nativos (doc, sheet, slides)

El contenido es un JSON libre que define cada editor; Drive lo guarda como un blob
(`application/vnd.rustmail.doc+json`, `...sheet+json`, `...slides+json`, ver `Kind::native_mime`) con
versiones, cuota, papelera, permisos y enlaces como cualquier archivo. Límite: 20 MB
(`content::MAX_DOCUMENT_BYTES`).

```rust
// Crear (en la raíz o en una carpeta donde el usuario sea editor). Versión 1.
let item = drive.create_document(&user, parent_id.as_deref(), Kind::Sheet, "Presupuesto", &json!({"cells": {}})).await?;

// Leer (lector o más). Devuelve el elemento y el JSON.
let doc = drive.read_document(&user, &item.id).await?;   // doc.item.version, doc.content

// Escribir (editor o más) con control de concurrencia optimista:
match drive.write_document(&user, &item.id, &nuevo, Some(doc.item.version)).await {
    Ok(item) => { /* item.version = versión nueva */ }
    Err(DriveError::Conflict(_)) => { /* otro guardó antes: recargar y fusionar */ }
    Err(e) => return Err(e.into()),
}
```

- `expected_version: None` escribe sin comprobar (último en guardar gana).
- Cada escritura crea una versión (`drive.versions(&user, &id)`), con `modified_by` = quien guarda.
- Para guardar a menudo (autoguardado) conviene agrupar cambios: cada escritura es una versión y las
  antiguas se recortan a `max_versions`.
- `read_document`/`write_document` devuelven `DriveError::Invalid` si el elemento no es nativo.
- Por HTTP, el mismo contenido se lee con `GET /api/drive/items/{id}/content` y se escribe con
  `PUT /api/drive/items/{id}/content?expected_version=N` (cuerpo = JSON). La interfaz de Drive ya
  muestra los tipos nativos (icono y filtro de búsqueda `type=doc|sheet|slides`); el botón «Nuevo»
  los tiene como «Próximamente»: al publicar un editor, basta con crear con `create_document` (o
  `POST` equivalente que añada el editor) y abrir su ruta al hacer doble clic (ver `openItem` en
  `web/src/drive/DriveApp.tsx`).

### Archivos en flujo

```rust
use rustmail::blob;
let item = drive.create_file(&user, parent, "a.txt", Some("text/plain"), Kind::File, blob::once(bytes), Some(len)).await?;
let item = drive.write_stream(&user, &id, stream, declared_len, Some("text/plain"), expected_version).await?;
let meta = drive.content_meta(&user, &id, None).await?;   // lector; versión opcional
let stream = drive.open(&meta, Some((start, end_inclusive))).await?;
let bytes = drive.read_all(&meta, max_bytes).await?;
```

`create_file`/`write_stream` comprueban la cuota del **propietario** mientras llega el flujo (si se
pasa, no queda nada guardado) y devuelven `DriveError::Quota` (HTTP 413).

### Otras operaciones

`create_folder`, `rename`, `set_description`, `set_star`, `move_item`, `copy_item`, `trash_item`,
`restore`, `delete_forever`, `empty_trash`, `list_children`, `shared_with_me`, `recent`, `starred`,
`trash`, `search(&SearchQuery { q, kind, owner, after, before, limit })`, `usage`, `share`,
`update_share`, `unshare`, `set_link`, `activity`. Todas reciben el `&User` que actúa y aplican los
permisos de arriba; ninguna confía en quien llama.

## Almacenamiento

Ajustes en `settings` (clave `drive`, `storage::DriveSettings`): `backend` (`local` | `s3`), `s3`
(endpoint, región, bucket, claves, prefijo, estilo de ruta), `default_quota_bytes` (NULL = sin
límite), `max_versions`, `dedupe`. Cuotas por usuario en `drive_quotas`. El secreto de S3 nunca se
devuelve por la API y sus rutas de administración solo aceptan sesión web (no claves de API).

- **VPS**: por defecto, disco local (el mismo directorio de blobs del correo, espacio `drive/`).
- **Cloudflare**: R2 es S3 compatible (`https://<cuenta>.r2.cloudflarestorage.com`, región `auto`).
- AWS S3 y MinIO funcionan igual. «Probar conexión» escribe, lee y borra un objeto pequeño.

Las subidas reanudables guardan los trozos en disco local (`drive-parts/`) y al completar se copian en
flujo al almacén configurado; las sesiones abandonadas se borran a las 24 h.

## Seguridad al servir contenido

- `X-Content-Type-Options: nosniff` siempre; `Content-Security-Policy: sandbox; default-src 'none'; ...`
  en todo lo que se sirve en línea (HTML y SVG no pueden ejecutar scripts ni leer cookies del origen).
  Los PDF se sirven con una CSP propia para el visor del navegador.
- Solo se sirven en línea imágenes, PDF, audio, vídeo y texto (el texto como `text/plain`); el resto,
  y todo lo que se pide con `?download=1`, va como `attachment` y `application/octet-stream` si no es
  previsualizable.
- Enlaces con contraseña: la prueba de desbloqueo es una cookie `HttpOnly` ligada al token y al hash
  de la contraseña (cambiarla invalida las anteriores); cada intento lleva un retraso fijo.
