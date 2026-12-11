//! RustMail Drive: files, folders and native documents with permissions, versions and sharing.
//!
//! This module is the internal API (used by the HTTP API, MCP and the document editors);
//! see `docs/drive-internals.md`. Every operation receives the acting user and checks their permissions.
//!
//! Permission model:
//! - Each tree has a single owner: whatever is created inside a folder belongs to that folder's owner.
//! - Shared with people or groups (aliases and lists) with a role (viewer, commenter, editor);
//!   sharing a folder grants that role on everything it contains.
//! - Links (`/d/{token}`) don't grant access by id: only through the link itself (see `sharing.rs`).

pub mod content;
pub mod sharing;
pub mod storage;

use crate::{blob::BlobStore, db::Db, users::User, util};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Days something stays in the trash before being deleted forever.
pub const TRASH_DAYS: i64 = 30;

/// Drive access: the database and the local store (the same `BlobStore` as mail).
#[derive(Clone)]
pub struct Drive {
    pub db: Db,
    pub local: Arc<dyn BlobStore>,
}

#[derive(Debug, thiserror::Error)]
pub enum DriveError {
    /// Doesn't exist or the user has no access at all (not distinguished, so as not to reveal what exists).
    #[error("File or folder not found")]
    NotFound,
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    /// No space (quota) or file too large.
    #[error("{0}")]
    Quota(String),
    /// Organization link without a session.
    #[error("Sign in with your organization account to open this link")]
    NeedLogin,
    /// Password-protected link.
    #[error("This link is password protected")]
    NeedPassword,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<sqlx::Error> for DriveError {
    fn from(e: sqlx::Error) -> Self {
        DriveError::Internal(e.into())
    }
}

pub type DResult<T> = Result<T, DriveError>;

pub(crate) fn invalid<T>(m: impl Into<String>) -> DResult<T> {
    Err(DriveError::Invalid(m.into()))
}

/// Role on an item, from least to most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Viewer: view and download.
    Viewer,
    /// Commenter: viewer + comment (used by native documents).
    Commenter,
    /// Editor: change content, name, move, upload inside and share.
    Editor,
    /// Owner: additionally restore from the trash and delete forever.
    Owner,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Commenter => "commenter",
            Role::Editor => "editor",
            Role::Owner => "owner",
        }
    }

    /// Role that can be granted when sharing (never `owner`).
    pub fn parse_grant(s: &str) -> Option<Role> {
        match s {
            "viewer" => Some(Role::Viewer),
            "commenter" => Some(Role::Commenter),
            "editor" => Some(Role::Editor),
            _ => None,
        }
    }

    fn from_rank(r: i64) -> Role {
        match r {
            3.. => Role::Editor,
            2 => Role::Commenter,
            _ => Role::Viewer,
        }
    }

    /// Name in the interface.
    pub fn label(self) -> &'static str {
        match self {
            Role::Viewer => "Viewer",
            Role::Commenter => "Commenter",
            Role::Editor => "Editor",
            Role::Owner => "Owner",
        }
    }
}

/// Item type. `Doc`, `Sheet` and `Slides` are native documents (versioned JSON content).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Folder,
    File,
    Doc,
    Sheet,
    Slides,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Folder => "folder",
            Kind::File => "file",
            Kind::Doc => "doc",
            Kind::Sheet => "sheet",
            Kind::Slides => "slides",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "folder" => Kind::Folder,
            "file" => Kind::File,
            "doc" => Kind::Doc,
            "sheet" => Kind::Sheet,
            "slides" => Kind::Slides,
            _ => return None,
        })
    }

    pub fn is_native(self) -> bool {
        matches!(self, Kind::Doc | Kind::Sheet | Kind::Slides)
    }

    /// MIME type of a native document's content.
    pub fn native_mime(self) -> &'static str {
        match self {
            Kind::Doc => "application/vnd.rustmail.doc+json",
            Kind::Sheet => "application/vnd.rustmail.sheet+json",
            Kind::Slides => "application/vnd.rustmail.slides+json",
            Kind::Folder => "",
            Kind::File => "application/octet-stream",
        }
    }
}

/// Item as a user sees it (with their star and their role).
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Item {
    pub id: String,
    #[serde(rename = "owner_id")]
    pub owner_user_id: String,
    pub parent_id: Option<String>,
    pub kind: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    #[serde(skip)]
    pub blob_id: Option<String>,
    pub version: i64,
    pub description: String,
    pub created_by: String,
    pub modified_by: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub trashed_at: Option<i64>,
    #[serde(skip)]
    pub trash_root: bool,
    pub owner_name: String,
    pub owner_email: String,
    pub modified_by_name: Option<String>,
    /// Starred by the viewer.
    pub starred: bool,
    /// Has people, groups or an active link.
    pub shared: bool,
    /// Viewer's role (filled in by whoever loads it).
    #[sqlx(skip)]
    pub role: Option<Role>,
}

impl Item {
    pub fn kind(&self) -> Kind {
        Kind::parse(&self.kind).unwrap_or(Kind::File)
    }
    pub fn is_folder(&self) -> bool {
        self.kind == "folder"
    }
}

/// `Item` columns; `?1` is the querying user (for the star).
macro_rules! item_select {
    () => {
        "SELECT i.id, i.owner_user_id, i.parent_id, i.kind, i.name, i.mime, i.size, i.blob_id, i.version, i.description,
                i.created_by, i.modified_by, i.created_at, i.updated_at, i.trashed_at, i.trash_root,
                u.name AS owner_name, u.email AS owner_email,
                (SELECT m.name FROM users m WHERE m.id = i.modified_by) AS modified_by_name,
                EXISTS (SELECT 1 FROM drive_stars s WHERE s.item_id = i.id AND s.user_id = $1) AS starred,
                (EXISTS (SELECT 1 FROM drive_shares sh WHERE sh.item_id = i.id)
                  OR EXISTS (SELECT 1 FROM drive_links l WHERE l.item_id = i.id AND l.audience <> 'off')) AS shared
         FROM drive_items i JOIN users u ON u.id = i.owner_user_id "
    };
}
pub(crate) use item_select;

/// Path element (breadcrumbs).
#[derive(Debug, Clone, Serialize)]
pub struct Crumb {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Usage {
    /// Bytes used (all versions, trash included).
    pub used: i64,
    /// Quota in bytes (`None` = unlimited).
    pub quota: Option<i64>,
    /// Bytes in the trash.
    pub trash: i64,
    pub files: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    /// folder | image | pdf | video | audio | text | doc | sheet | slides | archive
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// me | others | owner's email
    pub owner: Option<String>,
    pub after: Option<i64>,
    pub before: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Activity {
    pub action: String,
    pub detail: String,
    pub at: i64,
    pub user_name: String,
    pub user_email: String,
}

/// Valid name for a file or folder.
pub fn clean_name(name: &str) -> DResult<String> {
    let n: String = name.chars().filter(|c| !c.is_control()).collect::<String>().replace(['/', '\\'], "-");
    let n = n.trim();
    if n.is_empty() || n == "." || n == ".." {
        return invalid("The name can't be empty");
    }
    if n.chars().count() > 255 {
        return invalid("The name is too long (at most 255 characters)");
    }
    Ok(n.to_string())
}

/// MIME type from the extension (when the browser doesn't say).
pub fn mime_from_name(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "pdf" => "application/pdf",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "txt" | "log" | "ini" | "cfg" | "conf" | "env" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "ts" | "tsx" | "jsx" | "rs" | "py" | "go" | "java" | "c" | "h" | "cpp" | "hpp" | "cs" | "rb" | "php" | "sh" | "bash" | "zsh"
        | "swift" | "kt" | "sql" | "yml" | "yaml" | "toml" | "lua" | "pl" | "r" | "scala" | "vue" | "svelte" | "dockerfile"
        | "makefile" => "text/x-code",
        "zip" => "application/zip",
        "tar" => "application/x-tar",
        "gz" | "tgz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        _ => "application/octet-stream",
    }
}

/// Declared MIME type (cleaned) or, if it's no good, the extension's.
pub fn pick_mime(declared: Option<&str>, name: &str) -> String {
    let ct = declared.unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let valid = ct.split_once('/').is_some_and(|(a, b)| {
        let ok = |s: &str| !s.is_empty() && s.len() <= 100 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&c));
        ok(a) && ok(b)
    });
    if valid && ct != "application/octet-stream" { ct } else { mime_from_name(name).to_string() }
}

impl Drive {
    pub fn new(db: Db, local: Arc<dyn BlobStore>) -> Self {
        Self { db, local }
    }

    // ---------- Permissions ----------

    /// `user_id`'s role on the item (`None` = no access or doesn't exist). Items in the trash are only visible to their owner.
    pub async fn role_of(&self, user_id: &str, item_id: &str) -> anyhow::Result<Option<Role>> {
        let row: Option<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
            "WITH RECURSIVE anc(id, parent_id, depth) AS (
                SELECT id, parent_id, 0 FROM drive_items WHERE id = $1
                UNION ALL
                SELECT p.id, p.parent_id, a.depth + 1 FROM drive_items p JOIN anc a ON p.id = a.parent_id WHERE a.depth < 100
             )
             SELECT i.owner_user_id, i.trashed_at,
                (SELECT MAX(CASE s.role WHEN 'editor' THEN 3 WHEN 'commenter' THEN 2 ELSE 1 END)::bigint FROM drive_shares s
                 WHERE s.item_id IN (SELECT id FROM anc)
                   AND ((s.grantee_kind = 'user' AND s.grantee_id = $2)
                     OR (s.grantee_kind = 'group' AND s.grantee_id IN (SELECT alias_id FROM alias_targets WHERE user_id = $2))))
             FROM drive_items i WHERE i.id = $1",
        )
        .bind(item_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?;
        Ok(match row {
            None => None,
            Some((owner, _, _)) if owner == user_id => Some(Role::Owner),
            Some((_, Some(_), _)) => None,
            Some((_, None, rank)) => rank.map(Role::from_rank),
        })
    }

    /// Can `user` do something that requires `need` on the item? (The editors' check.)
    pub async fn can(&self, user: &User, item_id: &str, need: Role) -> anyhow::Result<bool> {
        Ok(self.role_of(&user.id, item_id).await?.is_some_and(|r| r >= need))
    }

    /// Loads the item if `user` has at least `need`. No access at all → `NotFound` (doesn't reveal that it exists).
    pub async fn access(&self, user: &User, item_id: &str, need: Role) -> DResult<Item> {
        let role = self.role_of(&user.id, item_id).await?.ok_or(DriveError::NotFound)?;
        if role < need {
            return Err(DriveError::Forbidden(match need {
                Role::Owner => "Only the owner can do this".into(),
                Role::Editor => "You need edit permission to do this".into(),
                _ => "You don't have access to this item".into(),
            }));
        }
        let mut item = self.load(&user.id, item_id).await?.ok_or(DriveError::NotFound)?;
        item.role = Some(role);
        Ok(item)
    }

    /// Loads without checking permissions (internal use).
    pub(crate) async fn load(&self, viewer_id: &str, id: &str) -> anyhow::Result<Option<Item>> {
        Ok(sqlx::query_as(concat!(item_select!(), "WHERE i.id = $2")).bind(viewer_id).bind(id).fetch_optional(&self.db).await?)
    }

    /// Breadcrumbs from the highest folder `user` has access to down to the item (included).
    pub async fn path(&self, user: &User, item: &Item) -> anyhow::Result<Vec<Crumb>> {
        let rows: Vec<(String, String, String, bool)> = sqlx::query_as(
            "WITH RECURSIVE anc(id, parent_id, name, owner, depth) AS (
                SELECT id, parent_id, name, owner_user_id, 0 FROM drive_items WHERE id = $1
                UNION ALL
                SELECT p.id, p.parent_id, p.name, p.owner_user_id, a.depth + 1 FROM drive_items p JOIN anc a ON p.id = a.parent_id WHERE a.depth < 100
             )
             SELECT a.id, a.name, a.owner,
                EXISTS (SELECT 1 FROM drive_shares s WHERE s.item_id = a.id
                    AND ((s.grantee_kind = 'user' AND s.grantee_id = $2)
                      OR (s.grantee_kind = 'group' AND s.grantee_id IN (SELECT alias_id FROM alias_targets WHERE user_id = $2))))
             FROM anc a ORDER BY a.depth DESC",
        )
        .bind(&item.id)
        .bind(&user.id)
        .fetch_all(&self.db)
        .await?;
        if item.owner_user_id == user.id {
            return Ok(rows.into_iter().map(|(id, name, _, _)| Crumb { id, name }).collect());
        }
        // Shared: from the highest ancestor shared with me.
        let start = rows.iter().position(|r| r.3).unwrap_or(rows.len().saturating_sub(1));
        Ok(rows.into_iter().skip(start).map(|(id, name, _, _)| Crumb { id, name }).collect())
    }

    /// Destination folder for creating something: `None` = the user's root. Returns the tree's owner.
    async fn target_folder(&self, user: &User, parent: Option<&str>) -> DResult<(Option<String>, String)> {
        match parent.filter(|p| !p.is_empty() && *p != "root") {
            None => Ok((None, user.id.clone())),
            Some(p) => {
                let f = self.access(user, p, Role::Editor).await?;
                if !f.is_folder() {
                    return invalid("The destination isn't a folder");
                }
                if f.trashed_at.is_some() {
                    return invalid("The folder is in the trash");
                }
                Ok((Some(f.id), f.owner_user_id))
            }
        }
    }

    pub(crate) async fn log(&self, item_id: &str, user_id: &str, action: &str, detail: &str) -> anyhow::Result<()> {
        sqlx::query("INSERT INTO drive_activity (item_id, user_id, action, detail, at) VALUES ($1, $2, $3, $4, $5)")
            .bind(item_id)
            .bind(user_id)
            .bind(action)
            .bind(util::truncate_chars(detail, 300))
            .bind(util::now())
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Records that `user` opened the item (at most once an hour), for "Recent".
    pub async fn touch_viewed(&self, user_id: &str, item_id: &str) -> anyhow::Result<()> {
        let recent: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM drive_activity WHERE item_id = $1 AND user_id = $2 AND at > $3)")
                .bind(item_id)
                .bind(user_id)
                .bind(util::now() - 3600)
                .fetch_one(&self.db)
                .await?;
        if !recent {
            self.log(item_id, user_id, "viewed", "").await?;
        }
        Ok(())
    }

    pub async fn activity(&self, user: &User, id: &str) -> DResult<Vec<Activity>> {
        self.access(user, id, Role::Viewer).await?;
        Ok(sqlx::query_as(
            "SELECT a.action, a.detail, a.at, u.name AS user_name, u.email AS user_email FROM drive_activity a JOIN users u ON u.id = a.user_id
             WHERE a.item_id = $1 AND a.action <> 'viewed' ORDER BY a.at DESC, a.id DESC LIMIT 50",
        )
        .bind(id)
        .fetch_all(&self.db)
        .await?)
    }

    // ---------- Listings ----------

    /// Contents of a folder (`None` = root of "My Drive"). Folders first, then by name.
    pub async fn list_children(&self, user: &User, parent: Option<&str>) -> DResult<(Option<Item>, Vec<Item>)> {
        let (folder, mut items, role) = match parent.filter(|p| !p.is_empty() && *p != "root") {
            None => {
                let items: Vec<Item> =
                    sqlx::query_as(concat!(item_select!(), "WHERE i.owner_user_id = $1 AND i.parent_id IS NULL AND i.trashed_at IS NULL"))
                        .bind(&user.id)
                        .fetch_all(&self.db)
                        .await?;
                (None, items, Role::Owner)
            }
            Some(p) => {
                let f = self.access(user, p, Role::Viewer).await?;
                if !f.is_folder() {
                    return invalid("Not a folder");
                }
                let items: Vec<Item> = sqlx::query_as(concat!(item_select!(), "WHERE i.parent_id = $2 AND i.trashed_at IS NULL"))
                    .bind(&user.id)
                    .bind(p)
                    .fetch_all(&self.db)
                    .await?;
                let role = f.role.unwrap_or(Role::Viewer);
                (Some(f), items, role)
            }
        };
        for i in &mut items {
            i.role = Some(role);
        }
        sort_items(&mut items);
        Ok((folder, items))
    }

    /// Shared with me (directly or through a group), most recent first.
    pub async fn shared_with_me(&self, user: &User) -> DResult<Vec<Item>> {
        let mut items: Vec<Item> = sqlx::query_as(concat!(
            item_select!(),
            "WHERE i.owner_user_id <> $1 AND i.trashed_at IS NULL AND i.id IN (
                SELECT s.item_id FROM drive_shares s
                WHERE (s.grantee_kind = 'user' AND s.grantee_id = $1)
                   OR (s.grantee_kind = 'group' AND s.grantee_id IN (SELECT alias_id FROM alias_targets WHERE user_id = $1)))
             ORDER BY i.updated_at DESC LIMIT 500"
        ))
        .bind(&user.id)
        .fetch_all(&self.db)
        .await?;
        for i in &mut items {
            i.role = self.role_of(&user.id, &i.id).await?;
        }
        Ok(items)
    }

    /// Files opened, uploaded or modified by me recently (that I still have access to).
    pub async fn recent(&self, user: &User) -> DResult<Vec<Item>> {
        let rows: Vec<Item> = sqlx::query_as(concat!(
            item_select!(),
            "JOIN (SELECT item_id, MAX(at) AS last FROM drive_activity WHERE user_id = $1 GROUP BY item_id) r ON r.item_id = i.id
             WHERE i.kind <> 'folder' AND i.trashed_at IS NULL ORDER BY r.last DESC LIMIT 100"
        ))
        .bind(&user.id)
        .fetch_all(&self.db)
        .await?;
        let mut out = Vec::new();
        for mut i in rows {
            if let Some(r) = self.role_of(&user.id, &i.id).await? {
                i.role = Some(r);
                out.push(i);
            }
            if out.len() >= 50 {
                break;
            }
        }
        Ok(out)
    }

    pub async fn starred(&self, user: &User) -> DResult<Vec<Item>> {
        let rows: Vec<Item> = sqlx::query_as(concat!(
            item_select!(),
            "JOIN drive_stars st ON st.item_id = i.id AND st.user_id = $1 WHERE i.trashed_at IS NULL ORDER BY st.created_at DESC LIMIT 500"
        ))
        .bind(&user.id)
        .fetch_all(&self.db)
        .await?;
        let mut out = Vec::new();
        for mut i in rows {
            if let Some(r) = self.role_of(&user.id, &i.id).await? {
                i.role = Some(r);
                out.push(i);
            }
        }
        Ok(out)
    }

    /// The user's trash (what was trashed directly; what's inside a trashed folder goes with it).
    pub async fn trash(&self, user: &User) -> DResult<Vec<Item>> {
        self.purge_expired_for(&user.id).await?;
        let mut items: Vec<Item> =
            sqlx::query_as(concat!(item_select!(), "WHERE i.owner_user_id = $1 AND i.trash_root = TRUE ORDER BY i.trashed_at DESC"))
                .bind(&user.id)
                .fetch_all(&self.db)
                .await?;
        for i in &mut items {
            i.role = Some(Role::Owner);
        }
        Ok(items)
    }

    /// Search across everything the user can see: their own and what's shared with them (and its content).
    pub async fn search(&self, user: &User, q: &SearchQuery) -> DResult<Vec<Item>> {
        let text = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| {
            let esc = s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            format!("%{esc}%")
        });
        let kind = q.kind.as_deref().filter(|s| !s.is_empty());
        let owner = q.owner.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
        let limit = q.limit.unwrap_or(100).clamp(1, 500);
        let rows: Vec<Item> = sqlx::query_as(concat!(
            "WITH RECURSIVE acc(id, depth) AS (
                SELECT id, 0 FROM drive_items WHERE owner_user_id = $1 AND trashed_at IS NULL
                UNION
                SELECT s.item_id, 0 FROM drive_shares s
                WHERE (s.grantee_kind = 'user' AND s.grantee_id = $1)
                   OR (s.grantee_kind = 'group' AND s.grantee_id IN (SELECT alias_id FROM alias_targets WHERE user_id = $1))
                UNION
                SELECT c.id, acc.depth + 1 FROM drive_items c JOIN acc ON c.parent_id = acc.id WHERE c.trashed_at IS NULL AND acc.depth < 100
             ) ",
            item_select!(),
            "WHERE i.id IN (SELECT id FROM acc) AND i.trashed_at IS NULL
               AND ($2::text IS NULL OR i.name ILIKE $2 ESCAPE '\\')
               AND ($3 IS NULL
                 OR ($3 = 'folder' AND i.kind = 'folder')
                 OR ($3 = 'image' AND i.mime LIKE 'image/%')
                 OR ($3 = 'video' AND i.mime LIKE 'video/%')
                 OR ($3 = 'audio' AND i.mime LIKE 'audio/%')
                 OR ($3 = 'pdf' AND i.mime = 'application/pdf')
                 OR ($3 = 'text' AND i.kind = 'file' AND (i.mime LIKE 'text/%' OR i.mime IN ('application/json', 'application/xml')))
                 OR ($3 IN ('doc', 'sheet', 'slides') AND i.kind = $3)
                 OR ($3 = 'archive' AND i.mime IN ('application/zip', 'application/x-tar', 'application/gzip', 'application/x-7z-compressed', 'application/vnd.rar')))
               AND ($4 IS NULL OR ($4 = 'me' AND i.owner_user_id = $1) OR ($4 = 'others' AND i.owner_user_id <> $1) OR lower(u.email) = $4)
               AND ($5 IS NULL OR i.updated_at >= $5)
               AND ($6 IS NULL OR i.updated_at < $6)
             ORDER BY i.updated_at DESC LIMIT $7"
        ))
        .bind(&user.id)
        .bind(text)
        .bind(kind)
        .bind(owner)
        .bind(q.after)
        .bind(q.before)
        .bind(limit)
        .fetch_all(&self.db)
        .await?;
        let mut out = Vec::new();
        for mut i in rows {
            i.role = self.role_of(&user.id, &i.id).await?;
            if i.role.is_some() {
                out.push(i);
            }
        }
        Ok(out)
    }

    // ---------- Create, rename, move, copy ----------

    pub async fn create_folder(&self, user: &User, parent: Option<&str>, name: &str) -> DResult<Item> {
        let name = clean_name(name)?;
        let (parent_id, owner) = self.target_folder(user, parent).await?;
        let id = util::new_id("drv");
        let now = util::now();
        sqlx::query(
            "INSERT INTO drive_items (id, owner_user_id, parent_id, kind, name, mime, created_by, modified_by, created_at, updated_at)
             VALUES ($1, $2, $3, 'folder', $4, '', $5, $6, $7, $8)",
        )
        .bind(&id)
        .bind(&owner)
        .bind(&parent_id)
        .bind(&name)
        .bind(&user.id)
        .bind(&user.id)
        .bind(now)
        .bind(now)
        .execute(&self.db)
        .await?;
        self.log(&id, &user.id, "created", &name).await?;
        self.access(user, &id, Role::Viewer).await
    }

    pub async fn rename(&self, user: &User, id: &str, name: &str) -> DResult<Item> {
        let item = self.access(user, id, Role::Editor).await?;
        let name = clean_name(name)?;
        if name == item.name {
            return Ok(item);
        }
        sqlx::query("UPDATE drive_items SET name = $1, updated_at = $2, modified_by = $3 WHERE id = $4")
            .bind(&name)
            .bind(util::now())
            .bind(&user.id)
            .bind(id)
            .execute(&self.db)
            .await?;
        self.log(id, &user.id, "renamed", &format!("{} → {name}", item.name)).await?;
        self.access(user, id, Role::Viewer).await
    }

    pub async fn set_description(&self, user: &User, id: &str, description: &str) -> DResult<Item> {
        self.access(user, id, Role::Editor).await?;
        let d = util::truncate_chars(description.trim(), 2000);
        sqlx::query("UPDATE drive_items SET description = $1 WHERE id = $2").bind(&d).bind(id).execute(&self.db).await?;
        self.access(user, id, Role::Viewer).await
    }

    pub async fn set_star(&self, user: &User, id: &str, starred: bool) -> DResult<()> {
        self.access(user, id, Role::Viewer).await?;
        if starred {
            sqlx::query("INSERT INTO drive_stars (user_id, item_id, created_at) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
                .bind(&user.id)
                .bind(id)
                .bind(util::now())
                .execute(&self.db)
                .await?;
        } else {
            sqlx::query("DELETE FROM drive_stars WHERE user_id = $1 AND item_id = $2").bind(&user.id).bind(id).execute(&self.db).await?;
        }
        Ok(())
    }

    /// Is `ancestor` the `id` itself or one of its ancestors?
    async fn is_within(&self, id: &str, ancestor: &str) -> anyhow::Result<bool> {
        Ok(sqlx::query_scalar(
            "WITH RECURSIVE anc(id, parent_id, depth) AS (
                SELECT id, parent_id, 0 FROM drive_items WHERE id = $1
                UNION ALL
                SELECT p.id, p.parent_id, a.depth + 1 FROM drive_items p JOIN anc a ON p.id = a.parent_id WHERE a.depth < 100
             ) SELECT EXISTS (SELECT 1 FROM anc WHERE id = $2)",
        )
        .bind(id)
        .bind(ancestor)
        .fetch_one(&self.db)
        .await?)
    }

    /// Moves to another folder (`None` = root). Only within the same owner's tree.
    pub async fn move_item(&self, user: &User, id: &str, dest: Option<&str>) -> DResult<Item> {
        let item = self.access(user, id, Role::Editor).await?;
        if item.trashed_at.is_some() {
            return invalid("Restore the item from the trash before moving it");
        }
        let dest = dest.filter(|d| !d.is_empty() && *d != "root");
        if dest.is_none() && item.owner_user_id != user.id {
            return Err(DriveError::Forbidden("Only the owner can move it to their drive".into()));
        }
        let (parent_id, owner) = self.target_folder(user, dest).await?;
        if owner != item.owner_user_id {
            return invalid("Can't move to another owner's folder; make a copy");
        }
        if let Some(p) = &parent_id {
            if self.is_within(p, id).await? {
                return invalid("Can't move a folder inside itself");
            }
        }
        if parent_id == item.parent_id {
            return Ok(item);
        }
        sqlx::query("UPDATE drive_items SET parent_id = $1, updated_at = $2, modified_by = $3 WHERE id = $4")
            .bind(&parent_id)
            .bind(util::now())
            .bind(&user.id)
            .bind(id)
            .execute(&self.db)
            .await?;
        let dest_name = match &parent_id {
            Some(p) => self.load(&user.id, p).await?.map(|f| f.name).unwrap_or_default(),
            None => "My Drive".into(),
        };
        self.log(id, &user.id, "moved", &dest_name).await?;
        self.access(user, id, Role::Viewer).await
    }

    /// Copies (folders with all their content). Content isn't duplicated in the store: copies
    /// point to the same blob, but count against the destination owner's quota.
    pub async fn copy_item(&self, user: &User, id: &str, dest: Option<&str>, name: Option<&str>) -> DResult<Item> {
        let src = self.access(user, id, Role::Viewer).await?;
        let dest = match dest {
            Some(d) => Some(d.to_string()),
            None if src.owner_user_id == user.id => src.parent_id.clone(),
            None => None,
        };
        let (parent_id, owner) = self.target_folder(user, dest.as_deref()).await?;
        if let Some(p) = &parent_id {
            if src.is_folder() && self.is_within(p, id).await? {
                return invalid("Can't copy a folder inside itself");
            }
        }
        let total: i64 = sqlx::query_scalar(
            "WITH RECURSIVE sub(id) AS (SELECT id FROM drive_items WHERE id = $1 UNION ALL SELECT c.id FROM drive_items c JOIN sub ON c.parent_id = sub.id WHERE c.trashed_at IS NULL)
             SELECT COALESCE(SUM(size)::bigint, 0) FROM drive_items WHERE id IN (SELECT id FROM sub)",
        )
        .bind(id)
        .fetch_one(&self.db)
        .await?;
        self.check_quota(&owner, total).await?;
        let new_name = match name {
            Some(n) => clean_name(n)?,
            None if dest.is_none() || dest == src.parent_id => format!("Copy of {}", src.name),
            None => src.name.clone(),
        };
        let now = util::now();
        let mut tx = self.db.begin().await?;
        let new_root = util::new_id("drv");
        let mut queue: Vec<(String, String, Option<String>, Option<String>)> =
            vec![(src.id.clone(), new_root.clone(), parent_id.clone(), Some(new_name))];
        while let Some((src_id, new_id, new_parent, rename)) = queue.pop() {
            let row: (String, String, String, i64, Option<String>) =
                sqlx::query_as("SELECT kind, name, mime, size, blob_id FROM drive_items WHERE id = $1")
                    .bind(&src_id)
                    .fetch_one(&mut *tx)
                    .await?;
            let (kind, old_name, mime, size, blob_id) = row;
            let version = if blob_id.is_some() { 1 } else { 0 };
            sqlx::query(
                "INSERT INTO drive_items (id, owner_user_id, parent_id, kind, name, mime, size, blob_id, version, created_by, modified_by, created_at, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
            )
            .bind(&new_id)
            .bind(&owner)
            .bind(&new_parent)
            .bind(&kind)
            .bind(rename.unwrap_or(old_name))
            .bind(&mime)
            .bind(size)
            .bind(&blob_id)
            .bind(version)
            .bind(&user.id)
            .bind(&user.id)
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            if let Some(b) = &blob_id {
                sqlx::query("INSERT INTO drive_versions (id, item_id, version, blob_id, size, mime, created_by, created_at) VALUES ($1, $2, 1, $3, $4, $5, $6, $7)")
                    .bind(util::new_id("drvv"))
                    .bind(&new_id)
                    .bind(b)
                    .bind(size)
                    .bind(&mime)
                    .bind(&user.id)
                    .bind(now)
                    .execute(&mut *tx)
                    .await?;
            }
            if kind == "folder" {
                let kids: Vec<String> = sqlx::query_scalar("SELECT id FROM drive_items WHERE parent_id = $1 AND trashed_at IS NULL")
                    .bind(&src_id)
                    .fetch_all(&mut *tx)
                    .await?;
                for k in kids {
                    queue.push((k, util::new_id("drv"), Some(new_id.clone()), None));
                }
            }
        }
        tx.commit().await?;
        self.log(&new_root, &user.id, "created", &format!("Copy of \"{}\"", src.name)).await?;
        self.access(user, &new_root, Role::Viewer).await
    }

    // ---------- Trash ----------

    pub async fn trash_item(&self, user: &User, id: &str) -> DResult<()> {
        let item = self.access(user, id, Role::Editor).await?;
        if item.trashed_at.is_some() {
            return Ok(());
        }
        let now = util::now();
        let mut tx = self.db.begin().await?;
        sqlx::query(
            "WITH RECURSIVE sub(id, depth) AS (
                SELECT id, 0 FROM drive_items WHERE parent_id = $1
                UNION ALL SELECT c.id, sub.depth + 1 FROM drive_items c JOIN sub ON c.parent_id = sub.id WHERE sub.depth < 100
             ) UPDATE drive_items SET trashed_at = $2, trash_root = FALSE WHERE id IN (SELECT id FROM sub) AND trashed_at IS NULL",
        )
        .bind(id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE drive_items SET trashed_at = $1, trash_root = TRUE WHERE id = $2").bind(now).bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        self.log(id, &user.id, "trashed", "").await?;
        Ok(())
    }

    /// Takes it out of the trash (owner only). If its folder is gone, it goes back to the root.
    pub async fn restore(&self, user: &User, id: &str) -> DResult<Item> {
        let item = self.access(user, id, Role::Owner).await?;
        let Some(t) = item.trashed_at else { return Ok(item) };
        if !item.trash_root {
            return invalid("It's inside a folder in the trash: restore the folder");
        }
        let parent_ok = match &item.parent_id {
            None => true,
            Some(p) => {
                sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM drive_items WHERE id = $1 AND trashed_at IS NULL)")
                    .bind(p)
                    .fetch_one(&self.db)
                    .await?
            }
        };
        let mut tx = self.db.begin().await?;
        sqlx::query(
            "WITH RECURSIVE sub(id, depth) AS (
                SELECT id, 0 FROM drive_items WHERE parent_id = $1 AND trashed_at = $2 AND trash_root = FALSE
                UNION ALL SELECT c.id, sub.depth + 1 FROM drive_items c JOIN sub ON c.parent_id = sub.id
                    WHERE c.trashed_at = $2 AND c.trash_root = FALSE AND sub.depth < 100
             ) UPDATE drive_items SET trashed_at = NULL WHERE id IN (SELECT id FROM sub)",
        )
        .bind(id)
        .bind(t)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE drive_items SET trashed_at = NULL, trash_root = FALSE, parent_id = CASE WHEN $1 THEN parent_id ELSE NULL END WHERE id = $2")
            .bind(parent_ok)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.log(id, &user.id, "restored", "").await?;
        self.access(user, id, Role::Viewer).await
    }

    /// Deletes forever (owner only) the item, its content and its versions.
    pub async fn delete_forever(&self, user: &User, id: &str) -> DResult<()> {
        self.access(user, id, Role::Owner).await?;
        self.delete_tree(id).await?;
        Ok(())
    }

    pub(crate) async fn delete_tree(&self, id: &str) -> anyhow::Result<()> {
        let blobs: Vec<String> = sqlx::query_scalar(
            "WITH RECURSIVE sub(id, depth) AS (
                SELECT id, 0 FROM drive_items WHERE id = $1
                UNION ALL SELECT c.id, sub.depth + 1 FROM drive_items c JOIN sub ON c.parent_id = sub.id WHERE sub.depth < 100
             ) SELECT DISTINCT blob_id FROM drive_versions WHERE item_id IN (SELECT id FROM sub)",
        )
        .bind(id)
        .fetch_all(&self.db)
        .await?;
        sqlx::query("DELETE FROM drive_items WHERE id = $1").bind(id).execute(&self.db).await?;
        self.gc_blobs(&blobs).await
    }

    pub async fn empty_trash(&self, user: &User) -> DResult<u64> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM drive_items WHERE owner_user_id = $1 AND trash_root = TRUE")
            .bind(&user.id)
            .fetch_all(&self.db)
            .await?;
        for id in &ids {
            self.delete_tree(id).await?;
        }
        Ok(ids.len() as u64)
    }

    async fn purge_expired_for(&self, owner: &str) -> anyhow::Result<()> {
        let ids: Vec<String> =
            sqlx::query_scalar("SELECT id FROM drive_items WHERE owner_user_id = $1 AND trash_root = TRUE AND trashed_at < $2")
                .bind(owner)
                .bind(util::now() - TRASH_DAYS * 86400)
                .fetch_all(&self.db)
                .await?;
        for id in ids {
            self.delete_tree(&id).await?;
        }
        Ok(())
    }

    /// Periodic maintenance: trash older than 30 days, abandoned uploads and orphaned content.
    pub async fn sweep(&self) -> anyhow::Result<()> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM drive_items WHERE trash_root = TRUE AND trashed_at < $1")
            .bind(util::now() - TRASH_DAYS * 86400)
            .fetch_all(&self.db)
            .await?;
        for id in ids {
            self.delete_tree(&id).await?;
        }
        self.purge_stale_uploads().await?;
        let orphans: Vec<String> = sqlx::query_scalar(
            "SELECT b.id FROM drive_blobs b WHERE b.created_at < $1
               AND NOT EXISTS (SELECT 1 FROM drive_versions v WHERE v.blob_id = b.id)
               AND NOT EXISTS (SELECT 1 FROM drive_items i WHERE i.blob_id = b.id)",
        )
        .bind(util::now() - 3600)
        .fetch_all(&self.db)
        .await?;
        self.gc_blobs(&orphans).await
    }

    // ---------- Quota ----------

    pub async fn used_bytes(&self, owner: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar("SELECT COALESCE(SUM(v.size)::bigint, 0) FROM drive_versions v JOIN drive_items i ON i.id = v.item_id WHERE i.owner_user_id = $1")
            .bind(owner)
            .fetch_one(&self.db)
            .await?)
    }

    pub async fn quota_of(&self, user_id: &str) -> anyhow::Result<Option<i64>> {
        let row: Option<(Option<i64>,)> =
            sqlx::query_as("SELECT quota_bytes FROM drive_quotas WHERE user_id = $1").bind(user_id).fetch_optional(&self.db).await?;
        match row {
            Some((q,)) => Ok(q),
            None => Ok(storage::load(&self.db).await?.default_quota_bytes),
        }
    }

    /// Owner's free space (`None` = unlimited).
    pub async fn remaining(&self, owner: &str) -> anyhow::Result<Option<i64>> {
        Ok(match self.quota_of(owner).await? {
            Some(q) => Some((q - self.used_bytes(owner).await?).max(0)),
            None => None,
        })
    }

    pub(crate) async fn check_quota(&self, owner: &str, extra: i64) -> DResult<()> {
        if let Some(free) = self.remaining(owner).await? {
            if extra > free {
                return Err(DriveError::Quota(format!(
                    "There isn't enough space in Drive: {} left and {} needed",
                    human_size(free),
                    human_size(extra)
                )));
            }
        }
        Ok(())
    }

    pub async fn usage(&self, user: &User) -> DResult<Usage> {
        self.purge_expired_for(&user.id).await?;
        let (trash, files): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE((SELECT SUM(v.size)::bigint FROM drive_versions v JOIN drive_items i ON i.id = v.item_id WHERE i.owner_user_id = $1 AND i.trashed_at IS NOT NULL), 0),
                    (SELECT COUNT(*) FROM drive_items WHERE owner_user_id = $1 AND kind <> 'folder' AND trashed_at IS NULL)",
        )
        .bind(&user.id)
        .fetch_one(&self.db)
        .await?;
        Ok(Usage { used: self.used_bytes(&user.id).await?, quota: self.quota_of(&user.id).await?, trash, files })
    }
}

/// Folders first; then by name, case-insensitive.
pub fn sort_items(items: &mut [Item]) {
    items.sort_by(|a, b| (!a.is_folder()).cmp(&!b.is_folder()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
}

pub fn human_size(n: i64) -> String {
    let n = n.max(0) as f64;
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{} B", n as i64) } else { format!("{v:.1} {}", U[i]).replace('.', ",") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_mimes() {
        assert_eq!(clean_name("  Informe/final\u{0}.pdf ").unwrap(), "Informe-final.pdf");
        assert!(clean_name("..").is_err());
        assert!(clean_name("   ").is_err());
        assert_eq!(pick_mime(Some("image/png; charset=x"), "a.bin"), "image/png");
        assert_eq!(pick_mime(Some("application/octet-stream"), "a.PDF"), "application/pdf");
        assert_eq!(pick_mime(None, "codigo.rs"), "text/x-code");
        assert_eq!(pick_mime(Some("text/html<script>"), "x.txt"), "text/plain");
        assert_eq!(human_size(1536), "1,5 KB");
        assert!(Role::Owner > Role::Editor && Role::Editor > Role::Commenter && Role::Commenter > Role::Viewer);
    }
}
