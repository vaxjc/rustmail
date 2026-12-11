-- Cambio de nombre Órbita → RustMail: tipos MIME de los documentos nativos de Drive.
-- `application/vnd.orbita.{doc,sheet,slides}+json` → `application/vnd.rustmail.…`.
--
-- Lo que NO se reescribe aquí (y el código sigue aceptando en lectura):
-- - Instantáneas de Documentos/Hojas/Presentaciones (`"format": "orbita.office/1"`): viven en los
--   blobs (cifrados en reposo), no en columnas SQL. Se leen las dos; al guardar se escribe la nueva.
-- - Marca `orbita-slides` dentro del Y.Doc de las presentaciones (binario Yjs): se aceptan las dos.
-- - Formatos de cifrado (cabecera ORBENC01, valores `enc:v1`, etiquetas de derivación `orbita-*-v1`):
--   son parte del formato en disco y no cambian.
UPDATE drive_items
   SET mime = 'application/vnd.rustmail.' || substr(mime, length('application/vnd.orbita.') + 1)
 WHERE mime LIKE 'application/vnd.orbita.%';

UPDATE drive_versions
   SET mime = 'application/vnd.rustmail.' || substr(mime, length('application/vnd.orbita.') + 1)
 WHERE mime LIKE 'application/vnd.orbita.%';

UPDATE drive_uploads
   SET mime = 'application/vnd.rustmail.' || substr(mime, length('application/vnd.orbita.') + 1)
 WHERE mime LIKE 'application/vnd.orbita.%';
