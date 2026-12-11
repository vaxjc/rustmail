//! `rustmail-cli admin …`: dominios, usuarios, alias, servidor de envío y cola.

use crate::{
    cli::{AdminCmd, AliasesCmd, CloudflareCmd, DomainsCmd, RelayCmd, UsersCmd},
    client::Api,
    error::{usage, Error, Result},
    input,
    mail::seg,
    out, Ctx,
};
use serde_json::{json, Value};

pub async fn run(ctx: &Ctx, cmd: AdminCmd) -> Result<()> {
    // Confirmación antes de tocar credenciales o red.
    if let AdminCmd::Users(UsersCmd::Delete { email, yes: false }) = &cmd {
        return Err(usage(format!(
            "Borrar a {} elimina su buzón y todo su correo, sin vuelta atrás. Repite el comando con --yes para confirmar.",
            email.trim()
        )));
    }
    let api = ctx.api()?;
    match cmd {
        AdminCmd::Overview => {
            let v = api.get("/admin/overview", &[]).await?;
            ctx.show(&v, overview);
        }
        AdminCmd::Domains(c) => domains(ctx, &api, c).await?,
        AdminCmd::Users(c) => users(ctx, &api, c).await?,
        AdminCmd::Aliases(c) => aliases(ctx, &api, c).await?,
        AdminCmd::Relay(c) => relay(ctx, &api, c).await?,
        AdminCmd::Cloudflare(c) => cloudflare(ctx, &api, c).await?,
        AdminCmd::Queue { retry } => match retry {
            Some(id) => {
                let v = api.post(&format!("/admin/queue/{}/retry", seg(&id)?), json!({})).await?;
                ctx.show(&v, |_| println!("Trabajo {id} vuelto a poner en cola."));
            }
            None => {
                let v = api.get("/admin/queue", &[]).await?;
                ctx.show(&v, queue);
            }
        },
    }
    Ok(())
}

fn normalize(s: &str) -> String {
    s.trim().trim_end_matches('.').to_lowercase()
}

/// Busca en `GET path` el elemento cuyo `field` coincide con `name` y devuelve su `id`.
async fn find(api: &Api, path: &str, list_key: &str, field: &str, name: &str, what: &str) -> Result<(String, Value)> {
    let v = api.get(path, &[]).await?;
    let want = normalize(name);
    out::arr(&v, list_key)
        .iter()
        .find(|x| normalize(out::s(x, field)) == want)
        .map(|x| (out::s(x, "id").to_string(), x.clone()))
        .ok_or_else(|| Error::Api(format!("No existe {what} «{}»", name.trim())))
}

fn overview(v: &Value) {
    let c = &v["counts"];
    let q = &v["queue"];
    let rows = vec![
        vec!["Versión".into(), out::s(v, "version").to_string()],
        vec!["Servidor".into(), out::s(v, "hostname").to_string()],
        vec!["URL".into(), out::s(v, "base_url").to_string()],
        vec!["SMTP".into(), out::s(v, "smtp_addr").to_string()],
        vec!["Recepción".into(), out::s(v, "inbound_mode").to_string()],
        vec!["Servidor de envío".into(), if out::b(v, "relay_configured") { "configurado" } else { "sin configurar (solo correo interno)" }.into()],
        vec!["Usuarios".into(), out::i(c, "users").to_string()],
        vec!["Dominios".into(), out::i(c, "domains").to_string()],
        vec!["Alias".into(), out::i(c, "aliases").to_string()],
        vec!["Mensajes".into(), out::i(c, "messages").to_string()],
        vec!["Cola".into(), format!("{} pendientes, {} fallidos", out::i(q, "pending"), out::i(q, "dead"))],
    ];
    print_kv(&rows);
}

fn print_kv(rows: &[Vec<String>]) {
    let w = rows.iter().map(|r| r[0].chars().count()).max().unwrap_or(0);
    for r in rows {
        println!("{:<w$}  {}", format!("{}:", r[0]), r[1], w = w + 1);
    }
}

// ---------- Dominios ----------

async fn domains(ctx: &Ctx, api: &Api, cmd: DomainsCmd) -> Result<()> {
    match cmd {
        DomainsCmd::List => {
            let v = api.get("/admin/domains", &[]).await?;
            ctx.show(&v, |v| {
                let ds = out::arr(v, "domains");
                if ds.is_empty() {
                    println!("No hay dominios. Añade uno con `rustmail-cli admin domains add <dominio>`.");
                    return;
                }
                let rows: Vec<Vec<String>> = ds
                    .iter()
                    .map(|d| {
                        vec![
                            out::s(d, "name").to_string(),
                            out::i(d, "users").to_string(),
                            out::i(d, "aliases").to_string(),
                            d.get("catch_all").and_then(Value::as_str).unwrap_or("—").to_string(),
                            out::short_date(out::i(d, "created_at")),
                        ]
                    })
                    .collect();
                out::table(&["DOMINIO", "USUARIOS", "ALIAS", "CATCH-ALL", "CREADO"], &rows, Some(0));
            });
        }
        DomainsCmd::Add { domain } => {
            let v = api.post("/admin/domains", json!({"name": domain.trim()})).await?;
            ctx.show(&v, |v| {
                let name = out::s(&v["domain"], "name");
                println!("Dominio {name} añadido.");
                println!("Configura su DNS: rustmail-cli admin domains dns {name}");
            });
        }
        DomainsCmd::Dns { domain } => {
            let (id, d) = find(api, "/admin/domains", "domains", "name", &domain, "el dominio").await?;
            let v = api.get(&format!("/admin/domains/{}/dns", seg(&id)?), &[]).await?;
            ctx.show(&v, |v| dns(v, out::s(&d, "name")));
        }
        DomainsCmd::Delete { domain } => {
            let (id, _) = find(api, "/admin/domains", "domains", "name", &domain, "el dominio").await?;
            let v = api.delete(&format!("/admin/domains/{}", seg(&id)?)).await?;
            ctx.show(&v, |_| println!("Dominio {} eliminado.", domain.trim()));
        }
        DomainsCmd::CatchAll { domain, target } => {
            let (id, _) = find(api, "/admin/domains", "domains", "name", &domain, "el dominio").await?;
            let t = target.trim();
            let catch_all = if t.eq_ignore_ascii_case("none") || t.is_empty() { Value::Null } else { json!(t) };
            let v = api.patch(&format!("/admin/domains/{}", seg(&id)?), json!({"catch_all": catch_all})).await?;
            ctx.show(&v, |v| match v["domain"].get("catch_all").and_then(Value::as_str) {
                Some(e) => println!("El correo a direcciones inexistentes de {} llegará a {e}.", domain.trim()),
                None => println!("Catch-all desactivado en {}.", domain.trim()),
            });
        }
    }
    Ok(())
}

fn dns(v: &Value, domain: &str) {
    let recs = out::arr(v, "records");
    println!("DNS de {domain} (modo de recepción: {})\n", out::s(v, "mode"));
    let mut pending = 0;
    for r in recs {
        let status = out::s(r, "status");
        let label = match status {
            "ok" => "OK",
            "missing" => "FALTA",
            "mismatch" => "DISTINTO",
            "manual" => "MANUAL",
            other => other,
        };
        if matches!(status, "missing" | "mismatch") {
            pending += 1;
        }
        let prio = r.get("priority").and_then(Value::as_i64).map(|p| format!(" (prioridad {p})")).unwrap_or_default();
        println!("[{label}] {} {}{prio}  — {}", out::s(r, "kind"), out::s(r, "host"), out::s(r, "purpose"));
        println!("    valor:     {}", out::s(r, "value"));
        let found: Vec<&str> = out::arr(r, "found").iter().filter_map(Value::as_str).collect();
        if !found.is_empty() && status != "ok" {
            for f in found {
                println!("    publicado: {f}");
            }
        }
        if let Some(n) = r.get("note").and_then(Value::as_str) {
            println!("    nota:      {n}");
        }
        println!();
    }
    if pending == 0 {
        println!("Todo lo comprobable está bien.");
    } else {
        println!("{pending} registro(s) por corregir. Los cambios de DNS pueden tardar en propagarse.");
    }
}

// ---------- Usuarios ----------

fn user_rows(users: &[Value]) -> Vec<Vec<String>> {
    users
        .iter()
        .map(|u| {
            vec![
                out::s(u, "email").to_string(),
                out::s(u, "name").to_string(),
                if out::b(u, "is_admin") { "admin" } else { "" }.to_string(),
                if out::b(u, "disabled") { "desactivado" } else { "activo" }.to_string(),
                out::i(u, "message_count").to_string(),
                u.get("last_login_at").and_then(Value::as_i64).map(out::short_date).unwrap_or_else(|| "nunca".into()),
            ]
        })
        .collect()
}

fn new_password(email: &str) -> Result<String> {
    let p = input::secret(&format!("Contraseña para {email}: "), true)?;
    if p.is_empty() {
        return Err(usage("No se recibió ninguna contraseña"));
    }
    Ok(p)
}

async fn users(ctx: &Ctx, api: &Api, cmd: UsersCmd) -> Result<()> {
    match cmd {
        UsersCmd::List => {
            let v = api.get("/admin/users", &[]).await?;
            ctx.show(&v, |v| {
                let us = out::arr(v, "users");
                if us.is_empty() {
                    println!("No hay usuarios.");
                    return;
                }
                out::table(&["EMAIL", "NOMBRE", "ROL", "ESTADO", "MENSAJES", "ÚLTIMO ACCESO"], &user_rows(us), Some(1));
            });
        }
        UsersCmd::Add { email, name, admin } => {
            let email = email.trim().to_string();
            let password = new_password(&email)?;
            let v = api.post("/admin/users", json!({"email": email, "name": name, "password": password, "is_admin": admin})).await?;
            ctx.show(&v, |v| println!("Usuario {} creado.", out::person(&v["user"])));
        }
        UsersCmd::Disable { email } => {
            let (id, _) = find(api, "/admin/users", "users", "email", &email, "el usuario").await?;
            let v = api.patch(&format!("/admin/users/{}", seg(&id)?), json!({"disabled": true})).await?;
            ctx.show(&v, |_| println!("Usuario {} desactivado; sus sesiones se han cerrado (sigue recibiendo correo).", email.trim()));
        }
        UsersCmd::Enable { email } => {
            let (id, _) = find(api, "/admin/users", "users", "email", &email, "el usuario").await?;
            let v = api.patch(&format!("/admin/users/{}", seg(&id)?), json!({"disabled": false})).await?;
            ctx.show(&v, |_| println!("Usuario {} reactivado.", email.trim()));
        }
        UsersCmd::Delete { email, .. } => {
            let (id, _) = find(api, "/admin/users", "users", "email", &email, "el usuario").await?;
            let v = api.delete(&format!("/admin/users/{}", seg(&id)?)).await?;
            ctx.show(&v, |_| println!("Usuario {} borrado.", email.trim()));
        }
        UsersCmd::ResetPassword { email } => {
            let (id, _) = find(api, "/admin/users", "users", "email", &email, "el usuario").await?;
            let password = new_password(email.trim())?;
            let v = api.patch(&format!("/admin/users/{}", seg(&id)?), json!({"password": password})).await?;
            ctx.show(&v, |_| println!("Contraseña de {} cambiada.", email.trim()));
        }
    }
    Ok(())
}

// ---------- Alias ----------

fn targets(to: Vec<String>) -> Result<Vec<String>> {
    let t: Vec<String> = to.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if t.is_empty() {
        return Err(usage("Indica al menos un destino con --to"));
    }
    Ok(t)
}

async fn aliases(ctx: &Ctx, api: &Api, cmd: AliasesCmd) -> Result<()> {
    let joined = |v: &Value| out::arr(v, "targets").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
    match cmd {
        AliasesCmd::List => {
            let v = api.get("/admin/aliases", &[]).await?;
            ctx.show(&v, |v| {
                let al = out::arr(v, "aliases");
                if al.is_empty() {
                    println!("No hay alias.");
                    return;
                }
                let rows: Vec<Vec<String>> = al.iter().map(|a| vec![out::s(a, "address").to_string(), joined(a)]).collect();
                out::table(&["DIRECCIÓN", "DESTINOS"], &rows, Some(1));
            });
        }
        AliasesCmd::Add { address, to } => {
            let v = api.post("/admin/aliases", json!({"address": address.trim(), "targets": targets(to)?})).await?;
            ctx.show(&v, |v| println!("Alias {} → {}", out::s(&v["alias"], "address"), joined(&v["alias"])));
        }
        AliasesCmd::Set { address, to } => {
            let t = targets(to)?;
            let (id, _) = find(api, "/admin/aliases", "aliases", "address", &address, "el alias").await?;
            let v = api.patch(&format!("/admin/aliases/{}", seg(&id)?), json!({"targets": t})).await?;
            ctx.show(&v, |v| println!("Alias {} → {}", out::s(&v["alias"], "address"), joined(&v["alias"])));
        }
        AliasesCmd::Delete { address } => {
            let (id, _) = find(api, "/admin/aliases", "aliases", "address", &address, "el alias").await?;
            let v = api.delete(&format!("/admin/aliases/{}", seg(&id)?)).await?;
            ctx.show(&v, |_| println!("Alias {} eliminado.", address.trim()));
        }
    }
    Ok(())
}

// ---------- Servidor de envío ----------

fn relay_human(v: &Value) {
    let source = out::s(v, "relay_source");
    match v.get("relay").filter(|r| !r.is_null()) {
        None => println!("Sin servidor de envío: solo se entrega el correo interno."),
        Some(r) => {
            let origin = if source == "env" { " (definido por variable de entorno)" } else { "" };
            print_kv(&[
                vec!["Servidor".into(), format!("{}:{}{origin}", out::s(r, "host"), out::i(r, "port"))],
                vec!["Seguridad".into(), out::s(r, "security").to_string()],
                vec!["Usuario".into(), out::s(r, "username").to_string()],
                vec!["Contraseña".into(), if out::b(r, "has_password") { "guardada" } else { "ninguna" }.into()],
            ]);
        }
    }
}

async fn relay(ctx: &Ctx, api: &Api, cmd: RelayCmd) -> Result<()> {
    match cmd {
        RelayCmd::Show => {
            let v = api.get("/admin/settings", &[]).await?;
            // Solo la parte de envío: el resto de ajustes incluye el secreto de entrada.
            let v = json!({"relay": v.get("relay").cloned().unwrap_or(Value::Null), "relay_source": v.get("relay_source").cloned().unwrap_or(Value::Null)});
            ctx.show(&v, relay_human);
        }
        RelayCmd::Set { host, port, security, user } => {
            let password = input::secret(&format!("Contraseña SMTP de {user} (vacía = conservar la actual): "), false)?;
            let mut r = json!({"host": host.trim(), "port": port, "username": user, "security": security});
            if !password.is_empty() {
                r["password"] = json!(password);
            }
            let v = api.put("/admin/settings", json!({"relay": r})).await?;
            let v = json!({"relay": v.get("relay").cloned().unwrap_or(Value::Null), "relay_source": v.get("relay_source").cloned().unwrap_or(Value::Null)});
            ctx.show(&v, |v| {
                println!("Servidor de envío guardado.");
                relay_human(v);
                println!("Pruébalo con: rustmail-cli admin relay test <email>");
            });
        }
        RelayCmd::Test { to } => {
            let v = api.post("/admin/settings/relay-test", json!({"to": to.trim()})).await?;
            ctx.show(&v, |_| println!("Correo de prueba enviado a {}.", to.trim()));
        }
        RelayCmd::Remove => {
            let v = api.put("/admin/settings", json!({"relay": null})).await?;
            let v = json!({"relay": v.get("relay").cloned().unwrap_or(Value::Null), "relay_source": v.get("relay_source").cloned().unwrap_or(Value::Null)});
            ctx.show(&v, |v| {
                if out::s(v, "relay_source") == "env" {
                    println!("Ajuste guardado eliminado; sigue activo el servidor definido por variable de entorno.");
                } else {
                    println!("Servidor de envío eliminado: solo se entregará el correo interno.");
                }
            });
        }
    }
    Ok(())
}

// ---------- Cola ----------

fn queue(v: &Value) {
    println!("{} pendientes, {} fallidos", out::i(v, "pending"), out::i(v, "dead"));
    let jobs = out::arr(v, "jobs");
    if jobs.is_empty() {
        return;
    }
    println!();
    let rows: Vec<Vec<String>> = jobs
        .iter()
        .map(|j| {
            let status = match out::s(j, "status") {
                "dead" => "fallido",
                "queued" => "en cola",
                "running" => "enviando",
                o => o,
            };
            vec![
                out::s(j, "id").to_string(),
                out::s(j, "kind").to_string(),
                status.to_string(),
                out::i(j, "attempts").to_string(),
                out::short_date(out::i(j, "run_at")),
                j.get("last_error").and_then(Value::as_str).unwrap_or("").to_string(),
            ]
        })
        .collect();
    out::table(&["ID", "TIPO", "ESTADO", "INTENTOS", "PRÓXIMO", "ÚLTIMO ERROR"], &rows, Some(5));
    if jobs.iter().any(|j| out::s(j, "status") == "dead") {
        println!("\nReintenta un fallido con: rustmail-cli admin queue --retry <id>");
    }
}

// ---------- Cloudflare ----------

fn cf_status_human(v: &Value) {
    if !out::b(v, "connected") {
        println!("Cloudflare no está conectado. Conéctalo con: rustmail-cli admin cloudflare connect");
        return;
    }
    println!("Conectado (token {}) · Worker «{}».", out::s(v, "token_hint"), out::s(v, "worker_name"));
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        println!("Aviso: {e}");
    }
    let rows: Vec<Vec<String>> = out::arr(v, "zones").iter().map(|z| vec![out::s(z, "name").to_string(), out::s(z, "status").to_string()]).collect();
    if !rows.is_empty() {
        out::table(&["ZONA", "ESTADO"], &rows, Some(0));
    }
}

fn mark(ok: bool) -> String {
    if ok { "✓".into() } else { "·".into() }
}

fn part_ok(p: &Value, pred: impl Fn(&Value) -> bool) -> String {
    if p["ok"] == true {
        mark(pred(&p["value"]))
    } else {
        format!("! {}", p["error"].as_str().unwrap_or("error"))
    }
}

fn cf_check_human(v: &Value) {
    if v["zone"].is_null() {
        println!("El token no ve ninguna zona que contenga {}.", out::s(v, "domain"));
        return;
    }
    let r = &v["receive"];
    let s = &v["send"];
    println!("{} · zona {}", out::s(v, "domain"), v["zone"]["name"].as_str().unwrap_or(""));
    print_kv(&[
        vec!["Recepción".into(), if out::b(r, "ready") { "lista".into() } else { "pendiente".into() }],
        vec!["  Email Routing".into(), part_ok(&r["routing"], |x| x["enabled"] == true)],
        vec!["  MX y SPF".into(), part_ok(&r["dns"], |x| x["missing"].as_array().is_some_and(|m| m.is_empty()))],
        vec!["  Worker".into(), part_ok(&r["worker_deployed"], |x| x == &Value::Bool(true))],
        vec!["  Catch-all".into(), part_ok(&r["catch_all_to_worker"], |x| x == &Value::Bool(true))],
        vec!["  Sin MX ajenos".into(), part_ok(&r["conflicting_mx"], |x| x.as_array().is_some_and(|m| m.is_empty()))],
        vec!["Envío".into(), if out::b(s, "ready") { "listo".into() } else { "pendiente".into() }],
        vec!["  Email Service".into(), part_ok(&s["subdomain"], |x| !x.is_null())],
        vec!["  Registros".into(), part_ok(&s["records"], |x| x.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|r| r["present"] == true)))],
        vec!["  Relay Cloudflare".into(), mark(out::b(s, "relay_is_cloudflare"))],
    ]);
}

fn cf_steps_human(v: &Value) {
    for st in out::arr(v, "steps") {
        let icon = match out::s(st, "status") {
            "ok" => "✓",
            "skip" => "–",
            "warn" => "!",
            _ => "✗",
        };
        println!("{icon} {}", out::s(st, "detail"));
    }
    if !out::b(v, "ok") {
        println!("Se detuvo: {}", out::s(v, "error"));
    }
}

async fn cloudflare(ctx: &Ctx, api: &Api, cmd: CloudflareCmd) -> Result<()> {
    let domain_id = |d: String| async move { find(api, "/admin/domains", "domains", "name", &d, "el dominio").await.map(|(id, _)| id) };
    match cmd {
        CloudflareCmd::Status => {
            let v = api.get("/admin/cloudflare", &[]).await?;
            ctx.show(&v, cf_status_human);
        }
        CloudflareCmd::Connect { worker } => {
            let token = input::secret("Token de API de Cloudflare: ", false)?;
            if token.trim().is_empty() {
                return Err(usage("Hace falta el token de API de Cloudflare."));
            }
            let v = api.put("/admin/cloudflare", json!({"token": token.trim(), "worker_name": worker})).await?;
            ctx.show(&v, cf_status_human);
        }
        CloudflareCmd::Disconnect => {
            let v = api.delete("/admin/cloudflare").await?;
            ctx.show(&v, |_| println!("Token olvidado. Revócalo también en Cloudflare si solo lo usaba RustMail."));
        }
        CloudflareCmd::Check { domain } => {
            let id = domain_id(domain).await?;
            let v = api.get(&format!("/admin/domains/{}/cloudflare", seg(&id)?), &[]).await?;
            ctx.show(&v, cf_check_human);
        }
        CloudflareCmd::Receive { domain, url, replace_mx } => {
            let id = domain_id(domain).await?;
            let v = api.post(&format!("/admin/domains/{}/cloudflare/receive", seg(&id)?), json!({"inbound_url": url, "replace_mx": replace_mx})).await?;
            let failed = !out::b(&v, "ok");
            ctx.show(&v, cf_steps_human);
            if failed {
                return Err(Error::Api(out::s(&v, "error").to_string()));
            }
        }
        CloudflareCmd::Send { domain, set_relay } => {
            let id = domain_id(domain).await?;
            let v = api.post(&format!("/admin/domains/{}/cloudflare/send", seg(&id)?), json!({"set_relay": set_relay})).await?;
            let failed = !out::b(&v, "ok");
            ctx.show(&v, cf_steps_human);
            if failed {
                return Err(Error::Api(out::s(&v, "error").to_string()));
            }
        }
    }
    Ok(())
}
