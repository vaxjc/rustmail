//! Address book (see `crate::contacts`): list and search, create, edit, delete, and import/export as
//! vCard or CSV. Compose autocomplete (`/mail/contacts`) suggests these contacts first.

use super::{ApiError, ApiResult, AppState, CurrentUser, bad, not_found, ok};
use crate::{
    contacts::{self, ContactData},
    util,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/contacts", get(list).post(create))
        .route("/contacts/import", post(import).layer(DefaultBodyLimit::max(contacts::MAX_IMPORT_BYTES + 64 * 1024)))
        .route("/contacts/export", get(export))
        .route("/contacts/{id}", get(get_one).patch(update).delete(remove))
}

type Row = (String, String, Vec<String>, Vec<String>, String, String, bool, i64, i64);

const COLUMNS: &str = "id, name, emails, phones, company, notes, favorite, created_at, updated_at";

fn row_json(r: &Row) -> Value {
    json!({
        "id": r.0, "name": r.1, "emails": r.2, "phones": r.3, "company": r.4, "notes": r.5,
        "favorite": r.6, "created_at": r.7, "updated_at": r.8,
    })
}

fn row_data(r: Row) -> ContactData {
    ContactData { name: r.1, emails: r.2, phones: r.3, company: r.4, notes: r.5, favorite: r.6 }
}

#[derive(Deserialize)]
pub struct ListParams {
    q: Option<String>,
    favorite: Option<bool>,
}

/// Contacts, favorites first and then by name. `q` searches name, addresses, company and phones.
pub async fn list(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<ListParams>) -> ApiResult<Json<Value>> {
    let q = p.q.unwrap_or_default().trim().to_lowercase();
    let pat = super::compose::like_pattern(&q);
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM contacts WHERE user_id = $1
           AND ($2 = '' OR name ILIKE $3 ESCAPE '\\' OR company ILIKE $3 ESCAPE '\\'
                OR EXISTS (SELECT 1 FROM unnest(emails || phones) v WHERE v ILIKE $3 ESCAPE '\\'))
           AND ($4::boolean IS NULL OR favorite = $4)
         ORDER BY favorite DESC, lower(CASE WHEN name = '' THEN emails[1] ELSE name END), id"
    )))
    .bind(&u.id)
    .bind(&q)
    .bind(&pat)
    .bind(p.favorite)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({"contacts": rows.iter().map(row_json).collect::<Vec<_>>()})))
}

async fn count(st: &AppState, user_id: &str) -> ApiResult<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM contacts WHERE user_id = $1").bind(user_id).fetch_one(&st.db).await?)
}

async fn insert(st: &AppState, user_id: &str, c: &ContactData) -> ApiResult<Row> {
    let now = util::now();
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO contacts (id, user_id, name, emails, phones, company, notes, favorite, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9) RETURNING {COLUMNS}"
    )))
    .bind(util::new_id("cnt"))
    .bind(user_id)
    .bind(&c.name)
    .bind(&c.emails)
    .bind(&c.phones)
    .bind(&c.company)
    .bind(&c.notes)
    .bind(c.favorite)
    .bind(now)
    .fetch_one(&st.db)
    .await?)
}

pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ContactData>) -> ApiResult<Json<Value>> {
    let c = b.normalized().map_err(bad)?;
    if count(&st, &u.id).await? >= contacts::MAX_CONTACTS {
        return Err(bad(format!("You've reached the maximum of {} contacts", contacts::MAX_CONTACTS)));
    }
    let row = insert(&st, &u.id, &c).await?;
    Ok(Json(json!({"contact": row_json(&row)})))
}

pub async fn get_one(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM contacts WHERE id = $1 AND user_id = $2")))
        .bind(&id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Contact not found"))?;
    Ok(Json(json!({"contact": row_json(&row)})))
}

/// Partial update: what isn't sent is kept.
#[derive(Deserialize)]
pub struct PatchBody {
    name: Option<String>,
    emails: Option<Vec<String>>,
    phones: Option<Vec<String>>,
    company: Option<String>,
    notes: Option<String>,
    favorite: Option<bool>,
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<PatchBody>,
) -> ApiResult<Json<Value>> {
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM contacts WHERE id = $1 AND user_id = $2")))
        .bind(&id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Contact not found"))?;
    let mut c = row_data(row);
    if let Some(v) = b.name {
        c.name = v;
    }
    if let Some(v) = b.emails {
        c.emails = v;
    }
    if let Some(v) = b.phones {
        c.phones = v;
    }
    if let Some(v) = b.company {
        c.company = v;
    }
    if let Some(v) = b.notes {
        c.notes = v;
    }
    if let Some(v) = b.favorite {
        c.favorite = v;
    }
    let c = c.normalized().map_err(bad)?;
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE contacts SET name = $3, emails = $4, phones = $5, company = $6, notes = $7, favorite = $8, updated_at = $9
         WHERE id = $1 AND user_id = $2 RETURNING {COLUMNS}"
    )))
    .bind(&id)
    .bind(&u.id)
    .bind(&c.name)
    .bind(&c.emails)
    .bind(&c.phones)
    .bind(&c.company)
    .bind(&c.notes)
    .bind(c.favorite)
    .bind(util::now())
    .fetch_one(&st.db)
    .await?;
    Ok(Json(json!({"contact": row_json(&row)})))
}

pub async fn remove(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM contacts WHERE id = $1 AND user_id = $2").bind(&id).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("Contact not found"));
    }
    Ok(ok())
}

/// Import a vCard (3.0/4.0, also 2.1) or CSV file sent as the request body. A contact whose address
/// is already in the address book is skipped (counted in `duplicates`).
pub async fn import(State(st): State<AppState>, CurrentUser(u): CurrentUser, body: Bytes) -> ApiResult<Json<Value>> {
    if body.len() > contacts::MAX_IMPORT_BYTES {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "The file is too large (5 MB at most)".into()));
    }
    let text = String::from_utf8_lossy(&body);
    if text.trim().is_empty() {
        return Err(bad("The file is empty"));
    }
    let (found, mut skipped) = contacts::parse_any(&text);
    if found.is_empty() && skipped == 0 {
        return Err(bad("No contacts found: use a vCard (.vcf) or CSV file with a header line"));
    }
    let mut known: std::collections::HashSet<String> =
        sqlx::query_scalar::<_, String>("SELECT unnest(emails) FROM contacts WHERE user_id = $1")
            .bind(&u.id)
            .fetch_all(&st.db)
            .await?
            .into_iter()
            .collect();
    let mut total = count(&st, &u.id).await?;
    let (mut imported, mut duplicates) = (0, 0);
    let mut tx = st.db.begin().await?;
    let now = util::now();
    for c in found {
        if !c.emails.is_empty() && c.emails.iter().any(|e| known.contains(e)) {
            duplicates += 1;
            continue;
        }
        if total >= contacts::MAX_CONTACTS {
            skipped += 1;
            continue;
        }
        sqlx::query(
            "INSERT INTO contacts (id, user_id, name, emails, phones, company, notes, favorite, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)",
        )
        .bind(util::new_id("cnt"))
        .bind(&u.id)
        .bind(&c.name)
        .bind(&c.emails)
        .bind(&c.phones)
        .bind(&c.company)
        .bind(&c.notes)
        .bind(c.favorite)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        known.extend(c.emails.iter().cloned());
        total += 1;
        imported += 1;
    }
    tx.commit().await?;
    Ok(Json(json!({"imported": imported, "duplicates": duplicates, "skipped": skipped})))
}

#[derive(Deserialize)]
pub struct ExportParams {
    /// vcard (default) | csv
    format: Option<String>,
    /// vCard version: 3 (default) or 4.
    version: Option<u8>,
}

/// Download of the whole address book.
pub async fn export(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<ExportParams>) -> ApiResult<Response> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM contacts WHERE user_id = $1 ORDER BY lower(CASE WHEN name = '' THEN emails[1] ELSE name END), id"
    )))
    .bind(&u.id)
    .fetch_all(&st.db)
    .await?;
    let data: Vec<ContactData> = rows.into_iter().map(row_data).collect();
    let (body, ctype, name) = match p.format.as_deref().unwrap_or("vcard") {
        "vcard" | "vcf" => {
            let version = match p.version.unwrap_or(3) {
                3 => 3,
                4 => 4,
                _ => return Err(bad("The vCard version must be 3 or 4")),
            };
            (contacts::to_vcards(&data, version), "text/vcard; charset=utf-8", "contacts.vcf")
        }
        "csv" => (format!("\u{feff}{}", contacts::to_csv(&data)), "text/csv; charset=utf-8", "contacts.csv"),
        _ => return Err(bad("Unknown format: use vcard or csv")),
    };
    Ok((
        [
            (header::CONTENT_TYPE, ctype.to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
        ],
        body,
    )
        .into_response())
}
