//! Compartir: con personas y grupos (alias/listas) por rol, y enlaces (`/d/{token}`) para la
//! organización o para cualquiera, con caducidad, contraseña y descarga opcional.

use super::{invalid, DResult, Drive, DriveError, Item, Role};
use crate::{users::User, util};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize)]
pub struct Share {
    pub id: String,
    /// user | group
    pub kind: String,
    pub name: String,
    pub email: String,
    pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    Off,
    Org,
    Anyone,
}

impl Audience {
    fn as_str(self) -> &'static str {
        match self {
            Audience::Off => "off",
            Audience::Org => "org",
            Audience::Anyone => "anyone",
        }
    }
    fn parse(s: &str) -> Audience {
        match s {
            "org" => Audience::Org,
            "anyone" => Audience::Anyone,
            _ => Audience::Off,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Link {
    pub token: String,
    pub audience: Audience,
    pub role: Role,
    pub has_password: bool,
    pub expires_at: Option<i64>,
    pub allow_download: bool,
    #[serde(skip)]
    pub password_hash: Option<String>,
}

impl Link {
    pub fn active(&self) -> bool {
        self.audience != Audience::Off && self.expires_at.is_none_or(|t| t > util::now())
    }
}

/// Cambios en el enlace. Los campos ausentes no cambian; `password: ""` la quita.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LinkInput {
    pub audience: Option<Audience>,
    pub role: Option<String>,
    pub password: Option<String>,
    /// `Some(None)` (JSON `null`) quita la caducidad.
    #[serde(default, deserialize_with = "double_option")]
    pub expires_at: Option<Option<i64>>,
    pub allow_download: Option<bool>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

/// Persona o grupo a quien se puede compartir.
#[derive(Debug, Clone, Serialize)]
pub struct Person {
    pub kind: String,
    pub name: String,
    pub email: String,
}

/// Acceso por un enlace: el elemento enlazado y la configuración del enlace.
#[derive(Debug, Clone)]
pub struct PublicAccess {
    pub item: Item,
    pub link: Link,
}

type LinkRow = (String, String, String, Option<String>, Option<i64>, bool);

fn link_from(r: LinkRow) -> Link {
    Link {
        token: r.0,
        audience: Audience::parse(&r.1),
        role: Role::parse_grant(&r.2).unwrap_or(Role::Viewer),
        has_password: r.3.is_some(),
        password_hash: r.3,
        expires_at: r.4,
        allow_download: r.5,
    }
}

/// Valor de la cookie que demuestra haber dado la contraseña del enlace (cambia si cambia la contraseña).
pub fn unlock_proof(token: &str, password_hash: &str) -> String {
    hex::encode(Sha256::digest(format!("{token}:{password_hash}").as_bytes()))
}

impl Drive {
    pub async fn shares(&self, user: &User, id: &str) -> DResult<(Item, Vec<Share>, Option<Link>)> {
        let item = self.access(user, id, Role::Viewer).await?;
        let rows: Vec<(String, String, String, String, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT s.id, s.grantee_kind, s.grantee_id, s.role, u.name, u.email, a.address
             FROM drive_shares s
             LEFT JOIN users u ON s.grantee_kind = 'user' AND u.id = s.grantee_id
             LEFT JOIN aliases a ON s.grantee_kind = 'group' AND a.id = s.grantee_id
             WHERE s.item_id = ? ORDER BY s.created_at",
        )
        .bind(id)
        .fetch_all(&self.db)
        .await?;
        let shares = rows
            .into_iter()
            .map(|(sid, kind, _, role, uname, uemail, alias)| Share {
                id: sid,
                name: uname.unwrap_or_else(|| alias.clone().unwrap_or_default()),
                email: uemail.or(alias).unwrap_or_default(),
                kind,
                role: Role::parse_grant(&role).unwrap_or(Role::Viewer),
            })
            .collect();
        let link = self.link(id).await?;
        Ok((item, shares, link))
    }

    pub async fn link(&self, id: &str) -> anyhow::Result<Option<Link>> {
        let r: Option<LinkRow> = sqlx::query_as("SELECT token, audience, role, password_hash, expires_at, allow_download FROM drive_links WHERE item_id = ?")
            .bind(id)
            .fetch_optional(&self.db)
            .await?;
        Ok(r.map(link_from))
    }

    /// Comparte con una persona o grupo de la organización por su dirección (o cambia su rol).
    pub async fn share(&self, user: &User, id: &str, email: &str, role: &str) -> DResult<Share> {
        let item = self.access(user, id, Role::Editor).await?;
        let role = Role::parse_grant(role).ok_or_else(|| DriveError::Invalid("Rol no válido (viewer, commenter o editor)".into()))?;
        let email = util::normalize_address(email);
        let target: Option<(String, String)> = sqlx::query_as("SELECT id, name FROM users WHERE email = ? AND disabled = 0").bind(&email).fetch_optional(&self.db).await?;
        let (kind, gid, name) = match target {
            Some((uid, name)) => ("user", uid, name),
            None => {
                let alias: Option<String> = sqlx::query_scalar("SELECT id FROM aliases WHERE address = ?").bind(&email).fetch_optional(&self.db).await?;
                match alias {
                    Some(aid) => ("group", aid, email.clone()),
                    None => return invalid(format!("No hay nadie en la organización con la dirección {email}")),
                }
            }
        };
        if kind == "user" && gid == item.owner_user_id {
            return invalid("Es el propietario: ya tiene acceso");
        }
        sqlx::query(
            "INSERT INTO drive_shares (id, item_id, grantee_kind, grantee_id, role, created_by, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(item_id, grantee_kind, grantee_id) DO UPDATE SET role = excluded.role",
        )
        .bind(util::new_id("shr"))
        .bind(id)
        .bind(kind)
        .bind(&gid)
        .bind(role.as_str())
        .bind(&user.id)
        .bind(util::now())
        .execute(&self.db)
        .await?;
        let sid: String = sqlx::query_scalar("SELECT id FROM drive_shares WHERE item_id = ? AND grantee_kind = ? AND grantee_id = ?")
            .bind(id)
            .bind(kind)
            .bind(&gid)
            .fetch_one(&self.db)
            .await?;
        self.log(id, &user.id, "shared", &format!("{email} ({})", role.label())).await?;
        Ok(Share { id: sid, kind: kind.into(), name, email, role })
    }

    pub async fn update_share(&self, user: &User, id: &str, share_id: &str, role: &str) -> DResult<()> {
        self.access(user, id, Role::Editor).await?;
        let role = Role::parse_grant(role).ok_or_else(|| DriveError::Invalid("Rol no válido (viewer, commenter o editor)".into()))?;
        let n = sqlx::query("UPDATE drive_shares SET role = ? WHERE id = ? AND item_id = ?").bind(role.as_str()).bind(share_id).bind(id).execute(&self.db).await?.rows_affected();
        if n == 0 {
            return Err(DriveError::NotFound);
        }
        Ok(())
    }

    pub async fn unshare(&self, user: &User, id: &str, share_id: &str) -> DResult<()> {
        self.access(user, id, Role::Editor).await?;
        let n = sqlx::query("DELETE FROM drive_shares WHERE id = ? AND item_id = ?").bind(share_id).bind(id).execute(&self.db).await?.rows_affected();
        if n == 0 {
            return Err(DriveError::NotFound);
        }
        self.log(id, &user.id, "unshared", "").await?;
        Ok(())
    }

    /// Crea o cambia el enlace del elemento.
    pub async fn set_link(&self, user: &User, id: &str, input: &LinkInput) -> DResult<Link> {
        let item = self.access(user, id, Role::Editor).await?;
        if item.trashed_at.is_some() {
            return invalid("Está en la papelera");
        }
        let cur = self.link(id).await?;
        let audience = input.audience.or(cur.as_ref().map(|l| l.audience)).unwrap_or(Audience::Off);
        let mut role = match &input.role {
            Some(r) => Role::parse_grant(r).ok_or_else(|| DriveError::Invalid("Rol no válido (viewer, commenter o editor)".into()))?,
            None => cur.as_ref().map(|l| l.role).unwrap_or(Role::Viewer),
        };
        // Sin sesión no hay a quién atribuir cambios: un enlace público es como mucho de comentarista.
        if audience == Audience::Anyone && role == Role::Editor {
            role = Role::Commenter;
        }
        let password_hash = match input.password.as_deref() {
            None => cur.as_ref().and_then(|l| l.password_hash.clone()),
            Some("") => None,
            Some(p) => {
                if p.chars().count() < 4 || p.len() > 200 {
                    return invalid("La contraseña del enlace debe tener entre 4 y 200 caracteres");
                }
                Some(crate::users::hash_password(p)?)
            }
        };
        let expires_at = match input.expires_at {
            Some(e) => e,
            None => cur.as_ref().and_then(|l| l.expires_at),
        };
        if let (Some(e), Some(_)) = (expires_at, input.expires_at) {
            if e <= util::now() {
                return invalid("La caducidad debe ser en el futuro");
            }
        }
        let allow_download = input.allow_download.or(cur.as_ref().map(|l| l.allow_download)).unwrap_or(true);
        let token = cur.as_ref().map(|l| l.token.clone()).unwrap_or_else(|| {
            let b: [u8; 18] = rand::random();
            hex::encode(b)
        });
        let now = util::now();
        sqlx::query(
            "INSERT INTO drive_links (item_id, token, audience, role, password_hash, expires_at, allow_download, created_by, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(item_id) DO UPDATE SET audience = excluded.audience, role = excluded.role, password_hash = excluded.password_hash,
                expires_at = excluded.expires_at, allow_download = excluded.allow_download, updated_at = excluded.updated_at",
        )
        .bind(id)
        .bind(&token)
        .bind(audience.as_str())
        .bind(role.as_str())
        .bind(&password_hash)
        .bind(expires_at)
        .bind(allow_download)
        .bind(&user.id)
        .bind(now)
        .bind(now)
        .execute(&self.db)
        .await?;
        if cur.as_ref().map(|l| l.audience) != Some(audience) {
            let what = match audience {
                Audience::Off => "Enlace desactivado",
                Audience::Org => "Enlace para la organización",
                Audience::Anyone => "Enlace para cualquiera con el enlace",
            };
            self.log(id, &user.id, "link", what).await?;
        }
        Ok(self.link(id).await?.expect("recién guardado"))
    }

    /// Personas y grupos de la organización que coinciden con `q` (para el diálogo de compartir).
    pub async fn people(&self, q: &str) -> DResult<Vec<Person>> {
        let like = format!("%{}%", q.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let mut out: Vec<Person> = sqlx::query_as::<_, (String, String)>(
            "SELECT name, email FROM users WHERE disabled = 0 AND (name LIKE ?1 ESCAPE '\\' OR email LIKE ?1 ESCAPE '\\') ORDER BY name LIMIT 8",
        )
        .bind(&like)
        .fetch_all(&self.db)
        .await?
        .into_iter()
        .map(|(name, email)| Person { kind: "user".into(), name, email })
        .collect();
        let groups: Vec<String> = sqlx::query_scalar("SELECT address FROM aliases WHERE address LIKE ? ESCAPE '\\' ORDER BY address LIMIT 4").bind(&like).fetch_all(&self.db).await?;
        out.extend(groups.into_iter().map(|a| Person { kind: "group".into(), name: a.clone(), email: a }));
        Ok(out)
    }

    // ---------- Acceso por enlace ----------

    /// Resuelve un enlace. `viewer` = usuario con sesión (si lo hay), `proof` = cookie de contraseña.
    pub async fn public_access(&self, token: &str, viewer: Option<&User>, proof: Option<&str>) -> DResult<PublicAccess> {
        if token.len() > 100 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(DriveError::NotFound);
        }
        let row: Option<(String, String, String, String, Option<String>, Option<i64>, bool)> = sqlx::query_as(
            "SELECT item_id, token, audience, role, password_hash, expires_at, allow_download FROM drive_links WHERE token = ?",
        )
        .bind(token)
        .fetch_optional(&self.db)
        .await?;
        let Some((item_id, t, aud, role, ph, exp, dl)) = row else { return Err(DriveError::NotFound) };
        let link = link_from((t, aud, role, ph, exp, dl));
        if !link.active() {
            return Err(DriveError::NotFound);
        }
        let viewer_id = viewer.map(|u| u.id.as_str()).unwrap_or("");
        let item = self.load(viewer_id, &item_id).await?.ok_or(DriveError::NotFound)?;
        if item.trashed_at.is_some() {
            return Err(DriveError::NotFound);
        }
        if link.audience == Audience::Org && viewer.is_none() {
            return Err(DriveError::NeedLogin);
        }
        if let Some(h) = &link.password_hash {
            // Quien ya tiene acceso propio no necesita la contraseña.
            let own = match viewer {
                Some(u) => self.role_of(&u.id, &item.id).await?.is_some(),
                None => false,
            };
            if !own && proof != Some(unlock_proof(token, h).as_str()) {
                return Err(DriveError::NeedPassword);
            }
        }
        Ok(PublicAccess { item, link })
    }

    /// Comprueba la contraseña de un enlace y devuelve la prueba para la cookie.
    pub async fn public_unlock(&self, token: &str, password: &str) -> DResult<String> {
        let ph: Option<Option<String>> = sqlx::query_scalar("SELECT password_hash FROM drive_links WHERE token = ? AND audience <> 'off'")
            .bind(token)
            .fetch_optional(&self.db)
            .await?;
        let Some(Some(h)) = ph else { return Err(DriveError::NotFound) };
        if !crate::users::verify_password(password, &h) {
            return Err(DriveError::Forbidden("Contraseña incorrecta".into()));
        }
        Ok(unlock_proof(token, &h))
    }

    /// Un elemento dentro de una carpeta compartida por enlace (o la propia carpeta).
    pub async fn public_item(&self, access: &PublicAccess, id: Option<&str>) -> DResult<Item> {
        let Some(id) = id.filter(|i| *i != access.item.id) else { return Ok(access.item.clone()) };
        if !access.item.is_folder() || !self.is_within(id, &access.item.id).await? {
            return Err(DriveError::NotFound);
        }
        let item = self.load("", id).await?.ok_or(DriveError::NotFound)?;
        if item.trashed_at.is_some() {
            return Err(DriveError::NotFound);
        }
        Ok(item)
    }

    /// Contenido de una carpeta compartida por enlace.
    pub async fn public_children(&self, access: &PublicAccess, folder: &Item) -> DResult<Vec<Item>> {
        if !folder.is_folder() {
            return Ok(vec![]);
        }
        let _ = access;
        let mut items: Vec<Item> = sqlx::query_as(concat!(super::item_select!(), "WHERE i.parent_id = ?2 AND i.trashed_at IS NULL"))
            .bind("")
            .bind(&folder.id)
            .fetch_all(&self.db)
            .await?;
        super::sort_items(&mut items);
        Ok(items)
    }

    /// Migas de pan dentro de un enlace a carpeta (desde la carpeta enlazada).
    pub async fn public_path(&self, access: &PublicAccess, item: &Item) -> anyhow::Result<Vec<super::Crumb>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "WITH RECURSIVE anc(id, parent_id, name, depth) AS (
                SELECT id, parent_id, name, 0 FROM drive_items WHERE id = ?1
                UNION ALL
                SELECT p.id, p.parent_id, p.name, a.depth + 1 FROM drive_items p JOIN anc a ON p.id = a.parent_id WHERE a.depth < 100 AND a.id <> ?2
             ) SELECT id, name FROM anc ORDER BY depth DESC",
        )
        .bind(&item.id)
        .bind(&access.item.id)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().map(|(id, name)| super::Crumb { id, name }).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_depends_on_password() {
        assert_ne!(unlock_proof("abc", "h1"), unlock_proof("abc", "h2"));
        assert_ne!(unlock_proof("abc", "h1"), unlock_proof("abd", "h1"));
        let l: LinkInput = serde_json::from_str(r#"{"expires_at": null}"#).unwrap();
        assert_eq!(l.expires_at, Some(None));
        let l: LinkInput = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(l.expires_at, None);
    }
}
