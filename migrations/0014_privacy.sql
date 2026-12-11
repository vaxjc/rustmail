-- Privacidad al leer correo (ver src/privacy.rs).
--
-- Los ajustes de la organización (retención de IP, contacto de security.txt, secreto del proxy de
-- imágenes) viven en la tabla `settings`; aquí solo lo que es de cada usuario.

-- Preferencias de privacidad de cada usuario (Configuración → Privacidad). Sin fila = valores por defecto.
CREATE TABLE privacy_prefs (
    user_id        TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    -- proxy (siempre a través del proxy de Órbita) | ask (preguntar) | never (nunca)
    remote_images  TEXT NOT NULL DEFAULT 'proxy',
    -- Pedir confirmación antes de abrir cualquier enlace externo (no solo los sospechosos).
    confirm_links  INTEGER NOT NULL DEFAULT 0,
    updated_at     INTEGER NOT NULL
);

-- «Mostrar siempre las imágenes de este remitente» (para los modos «preguntar» y «nunca»).
CREATE TABLE image_allowed_senders (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address     TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, address)
);

-- «Primera vez que recibes un correo de esta dirección»: buscar mensajes anteriores del mismo remitente.
CREATE INDEX IF NOT EXISTS messages_from_idx ON messages(mailbox_id, from_addr, received_at);
