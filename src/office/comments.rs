//! Comentarios anclados de los documentos de RustMail: hilos, respuestas, resolver y menciones.
//!
//! Permisos (los de Drive sobre el documento): ver comentarios = lector; comentar, responder y
//! resolver/reabrir = comentarista; editar el texto = solo su autor; borrar = su autor o un editor.
//! El ancla (`anchor`) es opaca: la define cada editor (p. ej. posiciones relativas Yjs en base64).

use crate::{
    drive::{Drive, DriveError, DResult, Item, Role},
    users::User,
    util,
};
use serde::Serialize;

pub const MAX_BODY: usize = 10_000;
pub const MAX_ANCHOR: usize = 8_000;
pub const MAX_QUOTE: usize = 2_000;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Comment {
    pub id: String,
    pub item_id: String,
    pub parent_id: Option<String>,
    pub author_id: String,
    pub author_name: String,
    pub author_email: String,
    pub body: String,
    pub anchor: String,
    pub quote: String,
    pub resolved_at: Option<i64>,
    pub resolved_by_name: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Foto de perfil del autor (`/api/users/{id}/avatar?v=…`) o `null`.
    pub avatar_url: Option<String>,
}

macro_rules! select {
    ($tail:literal) => {
        concat!("SELECT c.id, c.item_id, c.parent_id, c.author_id, COALESCE(u.name, '') AS author_name, COALESCE(u.email, '') AS author_email,
        c.body, c.anchor, c.quote, c.resolved_at, (SELECT r.name FROM users r WHERE r.id = c.resolved_by) AS resolved_by_name, c.created_at, c.updated_at,
        (SELECT '/api/users/' || a.user_id || '/avatar?v=' || a.version FROM user_avatars a WHERE a.user_id = c.author_id) AS avatar_url
    FROM office_comments c LEFT JOIN users u ON u.id = c.author_id ", $tail)
    };
}

fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

fn native(item: &Item) -> DResult<()> {
    if item.kind().is_native() { Ok(()) } else { Err(DriveError::Invalid("Solo los documentos de RustMail admiten comentarios".into())) }
}

pub async fn list(drive: &Drive, user: &User, item_id: &str) -> DResult<Vec<Comment>> {
    let item = drive.access(user, item_id, Role::Viewer).await?;
    native(&item)?;
    Ok(sqlx::query_as(select!("WHERE c.item_id = ? ORDER BY c.created_at, c.id")).bind(item_id).fetch_all(&drive.db).await?)
}

pub async fn get(drive: &Drive, id: &str) -> DResult<Comment> {
    sqlx::query_as(select!("WHERE c.id = ?")).bind(id).fetch_optional(&drive.db).await?.ok_or(DriveError::NotFound)
}

/// Comentario nuevo (o respuesta si `parent_id`). Las respuestas heredan el ancla del hilo.
pub async fn create(drive: &Drive, user: &User, item_id: &str, body: &str, anchor: &str, quote: &str, parent_id: Option<&str>) -> DResult<Comment> {
    let item = drive.access(user, item_id, Role::Commenter).await?;
    native(&item)?;
    let body = body.trim();
    if body.is_empty() {
        return Err(DriveError::Invalid("Escribe el comentario".into()));
    }
    if body.len() > MAX_BODY || anchor.len() > MAX_ANCHOR {
        return Err(DriveError::Invalid("El comentario es demasiado largo".into()));
    }
    let parent = match parent_id {
        Some(p) => {
            let c = get(drive, p).await?;
            if c.item_id != item_id {
                return Err(DriveError::NotFound);
            }
            // Siempre se responde al comentario raíz del hilo.
            Some(c.parent_id.unwrap_or(c.id))
        }
        None => None,
    };
    let id = util::new_id("cmt");
    let now = util::now();
    sqlx::query("INSERT INTO office_comments (id, item_id, parent_id, author_id, body, anchor, quote, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(item_id)
        .bind(&parent)
        .bind(&user.id)
        .bind(body)
        .bind(if parent.is_some() { "" } else { anchor })
        .bind(clip(quote, MAX_QUOTE))
        .bind(now)
        .bind(now)
        .execute(&drive.db)
        .await?;
    // Responder a un hilo resuelto lo reabre.
    if let Some(p) = &parent {
        sqlx::query("UPDATE office_comments SET resolved_at = NULL, resolved_by = NULL WHERE id = ?").bind(p).execute(&drive.db).await?;
    }
    get(drive, &id).await
}

/// Cambia el texto (solo su autor) y/o resuelve o reabre el hilo (comentarista o más).
pub async fn update(drive: &Drive, user: &User, item_id: &str, id: &str, body: Option<&str>, resolved: Option<bool>, anchor: Option<&str>) -> DResult<Comment> {
    let item = drive.access(user, item_id, Role::Viewer).await?;
    native(&item)?;
    let c = get(drive, id).await?;
    if c.item_id != item_id {
        return Err(DriveError::NotFound);
    }
    let role = item.role.unwrap_or(Role::Viewer);
    if role < Role::Commenter {
        return Err(DriveError::Forbidden("Necesitas permiso para comentar".into()));
    }
    let now = util::now();
    if let Some(b) = body {
        if c.author_id != user.id {
            return Err(DriveError::Forbidden("Solo quien escribió el comentario puede cambiarlo".into()));
        }
        let b = b.trim();
        if b.is_empty() || b.len() > MAX_BODY {
            return Err(DriveError::Invalid("Texto del comentario no válido".into()));
        }
        sqlx::query("UPDATE office_comments SET body = ?, updated_at = ? WHERE id = ?").bind(b).bind(now).bind(id).execute(&drive.db).await?;
    }
    if let Some(a) = anchor {
        // Reanclar (el editor recoloca un comentario): comentarista o más, solo en hilos.
        if a.len() > MAX_ANCHOR || c.parent_id.is_some() {
            return Err(DriveError::Invalid("Ancla no válida".into()));
        }
        sqlx::query("UPDATE office_comments SET anchor = ? WHERE id = ?").bind(a).bind(id).execute(&drive.db).await?;
    }
    if let Some(r) = resolved {
        let root = c.parent_id.clone().unwrap_or(c.id.clone());
        if r {
            sqlx::query("UPDATE office_comments SET resolved_at = ?, resolved_by = ? WHERE id = ?").bind(now).bind(&user.id).bind(&root).execute(&drive.db).await?;
        } else {
            sqlx::query("UPDATE office_comments SET resolved_at = NULL, resolved_by = NULL WHERE id = ?").bind(&root).execute(&drive.db).await?;
        }
    }
    get(drive, id).await
}

/// Borra un comentario (con sus respuestas si es un hilo): su autor o un editor.
pub async fn delete(drive: &Drive, user: &User, item_id: &str, id: &str) -> DResult<()> {
    let item = drive.access(user, item_id, Role::Viewer).await?;
    native(&item)?;
    let c = get(drive, id).await?;
    if c.item_id != item_id {
        return Err(DriveError::NotFound);
    }
    let role = item.role.unwrap_or(Role::Viewer);
    if c.author_id != user.id && role < Role::Editor {
        return Err(DriveError::Forbidden("Solo su autor o un editor pueden borrar este comentario".into()));
    }
    if role < Role::Commenter {
        return Err(DriveError::Forbidden("Necesitas permiso para comentar".into()));
    }
    sqlx::query("DELETE FROM office_comments WHERE id = ? OR parent_id = ?").bind(id).bind(id).execute(&drive.db).await?;
    Ok(())
}

/// Direcciones mencionadas con `@correo` en el texto (sin repetir, en minúsculas).
pub fn mentions(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in body.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '<' | '>')) {
        let Some(rest) = w.strip_prefix('@') else { continue };
        let addr = rest.trim_end_matches(|c: char| matches!(c, '.' | ':' | '!' | '?' | '»' | '"' | '\''));
        let Some((local, domain)) = addr.split_once('@') else { continue };
        if local.is_empty() || !domain.contains('.') || domain.starts_with('.') || addr.len() > 254 {
            continue;
        }
        let a = addr.to_lowercase();
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn mentions() {
        assert_eq!(super::mentions("Hola @Ana@rustmail.test, mira esto con @bruno@rustmail.test. Y @nadie o a@b"), vec!["ana@rustmail.test", "bruno@rustmail.test"]);
    }
}
