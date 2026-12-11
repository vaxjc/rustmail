-- Presentaciones: imágenes de cada presentación (ver src/api/slides.rs y web/src/slides/data/assets.ts).
--
-- Una imagen insertada en una presentación es un archivo de Drive de quien la insertó. Para que cualquiera
-- que pueda ver la presentación vea también la imagen (aunque el archivo no esté compartido con él), se
-- registra aquí: el servidor la sirve leyéndola por la API de Drive como quien la registró, y solo si
-- quien la pide puede ver la presentación. Si quien la registró pierde el acceso al archivo, deja de verse.
CREATE TABLE slides_assets (
    deck_id     TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    item_id     TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    added_by    TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (deck_id, item_id)
);
CREATE INDEX slides_assets_item_idx ON slides_assets(item_id);
