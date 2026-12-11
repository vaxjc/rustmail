//! Servidor de envío autenticado (rol `relay`, «Servidor de envío dedicado»): otras instalaciones
//! de RustMail le entregan su correo saliente por SMTP en el 587 (STARTTLS) o el 465 (TLS implícito)
//! con usuario y contraseña, y este servidor lo entrega directamente.
//!
//! Seguridad (nunca es un relay abierto):
//! - Sin AUTH correcto no se acepta MAIL ni RCPT (530), sea cual sea el destino.
//! - AUTH solo sobre TLS (salvo desde 127.0.0.1, para pruebas y clientes en la misma máquina).
//! - Cada credencial puede limitarse a sus dominios remitentes (sobre y cabecera From).
//! - 5 fallos de contraseña desde una IP la bloquean 15 minutos.

use super::{Engine, enqueue};
use crate::{
    blob::BlobStore,
    db::Db,
    mail_tls::TlsHub,
    smtp::protocol::{Command, ReadLine, parse_command, read_line},
    users, util,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::Serialize;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, BufWriter},
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
};
use tracing::{debug, info, warn};

const MAX_LINE: usize = 4096;
const MAX_RCPTS: usize = 100;
const MAX_AUTH_FAILURES: u32 = 5;
const LOCKOUT_SECS: i64 = 900;

// ---------- Credenciales ----------

#[derive(Debug, Clone, Serialize)]
pub struct Credential {
    pub id: String,
    pub username: String,
    pub allowed_domains: Vec<String>,
    pub note: Option<String>,
    pub disabled: bool,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

type CredRow = (String, String, String, Option<String>, bool, i64, Option<i64>);

fn to_cred(r: CredRow) -> Credential {
    Credential { id: r.0, username: r.1, allowed_domains: serde_json::from_str(&r.2).unwrap_or_default(), note: r.3, disabled: r.4, created_at: r.5, last_used_at: r.6 }
}

pub async fn list_credentials(db: &Db) -> anyhow::Result<Vec<Credential>> {
    let rows: Vec<CredRow> = sqlx::query_as("SELECT id, username, allowed_domains, note, disabled, created_at, last_used_at FROM relay_credentials ORDER BY username")
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(to_cred).collect())
}

pub async fn credential_by_name(db: &Db, username: &str) -> anyhow::Result<Option<Credential>> {
    let row: Option<CredRow> = sqlx::query_as("SELECT id, username, allowed_domains, note, disabled, created_at, last_used_at FROM relay_credentials WHERE username = ?")
        .bind(username.trim().to_ascii_lowercase())
        .fetch_optional(db)
        .await?;
    Ok(row.map(to_cred))
}

pub fn valid_username(u: &str) -> bool {
    (3..=64).contains(&u.len()) && u.chars().all(|c| c.is_ascii_alphanumeric() || "._-@".contains(c))
}

/// Crea una credencial. La contraseña se guarda con Argon2id (como las de los usuarios).
pub async fn create_credential(db: &Db, username: &str, password: &str, domains: &[String], note: Option<&str>) -> anyhow::Result<Credential> {
    let username = username.trim().to_ascii_lowercase();
    if !valid_username(&username) {
        anyhow::bail!("El usuario debe tener entre 3 y 64 caracteres (letras, números, punto, guion, @)");
    }
    if password.len() < 16 {
        anyhow::bail!("La contraseña debe tener al menos 16 caracteres");
    }
    let domains: Vec<String> = domains.iter().map(|d| d.trim().trim_end_matches('.').to_ascii_lowercase()).filter(|d| !d.is_empty()).collect();
    if let Some(bad) = domains.iter().find(|d| !util::valid_domain(d)) {
        anyhow::bail!("Dominio no válido: {bad}");
    }
    let id = util::new_id("rcred");
    sqlx::query("INSERT INTO relay_credentials (id, username, password_hash, allowed_domains, note, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&username)
        .bind(users::hash_password(password)?)
        .bind(serde_json::to_string(&domains)?)
        .bind(note)
        .bind(util::now())
        .execute(db)
        .await?;
    // Firma DKIM lista para sus dominios.
    for d in &domains {
        super::dkim::ensure_keys(db, d).await?;
    }
    credential_by_name(db, &username).await?.ok_or_else(|| anyhow::anyhow!("credencial recién creada no encontrada"))
}

pub async fn delete_credential(db: &Db, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM relay_credentials WHERE id = ?").bind(id).execute(db).await?.rows_affected() > 0)
}

pub async fn set_disabled(db: &Db, id: &str, disabled: bool) -> anyhow::Result<bool> {
    Ok(sqlx::query("UPDATE relay_credentials SET disabled = ? WHERE id = ?").bind(disabled).bind(id).execute(db).await?.rows_affected() > 0)
}

/// Usuario y contraseña → credencial activa.
pub async fn verify(db: &Db, username: &str, password: &str) -> anyhow::Result<Option<Credential>> {
    let row: Option<(String, String)> = sqlx::query_as("SELECT id, password_hash FROM relay_credentials WHERE username = ? AND disabled = 0")
        .bind(username.trim().to_ascii_lowercase())
        .fetch_optional(db)
        .await?;
    let Some((id, hash)) = row else {
        // Mismo coste que con usuario existente: no revela qué usuarios hay.
        let _ = users::verify_password(password, "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        return Ok(None);
    };
    let pw = password.to_string();
    if !tokio::task::spawn_blocking(move || users::verify_password(&pw, &hash)).await? {
        return Ok(None);
    }
    sqlx::query("UPDATE relay_credentials SET last_used_at = ? WHERE id = ?").bind(util::now()).bind(&id).execute(db).await?;
    credential_by_name(db, username).await
}

// ---------- Servidor ----------

#[derive(Clone)]
pub struct SubmissionServer {
    db: Db,
    blobs: Arc<dyn BlobStore>,
    hostname: Arc<str>,
    tls: Option<TlsHub>,
    engine: Option<Engine>,
    max_bytes: usize,
    idle: Duration,
    slots: Arc<Semaphore>,
    failures: Arc<Mutex<HashMap<IpAddr, (u32, i64)>>>,
}

enum Next<S> {
    Done,
    StartTls(S),
}

impl SubmissionServer {
    pub fn new(db: Db, blobs: Arc<dyn BlobStore>, hostname: &str, max_bytes: usize) -> Self {
        Self {
            db,
            blobs,
            hostname: hostname.into(),
            tls: None,
            engine: None,
            max_bytes,
            idle: Duration::from_secs(120),
            slots: Arc::new(Semaphore::new(200)),
            failures: Arc::default(),
        }
    }

    pub fn with_tls(mut self, hub: TlsHub) -> Self {
        self.tls = Some(hub);
        self
    }

    pub fn with_engine(mut self, e: Engine) -> Self {
        self.engine = Some(e);
        self
    }

    fn tls_ready(&self) -> Option<&TlsHub> {
        self.tls.as_ref().filter(|h| h.available())
    }

    /// 587: en claro con STARTTLS.
    pub async fn serve(self, l: TcpListener, stop: watch::Receiver<bool>) -> anyhow::Result<()> {
        self.accept(l, stop, false).await
    }

    /// 465: TLS desde el primer byte.
    pub async fn serve_implicit_tls(self, l: TcpListener, stop: watch::Receiver<bool>) -> anyhow::Result<()> {
        self.accept(l, stop, true).await
    }

    async fn accept(self, l: TcpListener, mut stop: watch::Receiver<bool>, implicit: bool) -> anyhow::Result<()> {
        info!(addr = %l.local_addr()?, implicit_tls = implicit, "servidor de envío (submission) escuchando");
        loop {
            tokio::select! {
                _ = stop.changed() => return Ok(()),
                r = l.accept() => {
                    let (stream, peer) = match r { Ok(v) => v, Err(e) => { warn!(error = %e, "accept falló"); continue; } };
                    let Ok(permit) = self.slots.clone().try_acquire_owned() else { continue };
                    let me = self.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        if let Err(e) = me.handle(stream, peer, implicit).await {
                            debug!(%peer, error = %e, "sesión de envío terminada con error");
                        }
                    });
                }
            }
        }
    }

    async fn handle(self, stream: TcpStream, peer: SocketAddr, implicit: bool) -> anyhow::Result<()> {
        if implicit {
            let Some(hub) = self.tls_ready() else { return Ok(()) };
            let Ok(Ok(tls)) = tokio::time::timeout(self.idle, hub.acceptor().accept(stream)).await else { return Ok(()) };
            self.session(tls, peer, true, true).await?;
            return Ok(());
        }
        if let Next::StartTls(raw) = self.session(stream, peer, false, true).await? {
            let Some(hub) = self.tls.as_ref() else { return Ok(()) };
            let Ok(Ok(tls)) = tokio::time::timeout(self.idle, hub.acceptor().accept(raw)).await else { return Ok(()) };
            self.session(tls, peer, true, false).await?;
        }
        Ok(())
    }

    fn locked_out(&self, ip: IpAddr) -> bool {
        let m = self.failures.lock().expect("mutex");
        m.get(&ip).is_some_and(|(n, since)| *n >= MAX_AUTH_FAILURES && util::now() - since < LOCKOUT_SECS)
    }

    fn auth_failed(&self, ip: IpAddr) {
        let mut m = self.failures.lock().expect("mutex");
        let now = util::now();
        let e = m.entry(ip).or_insert((0, now));
        if now - e.1 >= LOCKOUT_SECS {
            *e = (0, now);
        }
        e.0 += 1;
    }

    async fn session<S: AsyncRead + AsyncWrite + Unpin + Send>(&self, stream: S, peer: SocketAddr, tls: bool, greet: bool) -> anyhow::Result<Next<S>> {
        let (rd, wr) = tokio::io::split(stream);
        let mut r = BufReader::new(rd);
        let mut w = BufWriter::new(wr);
        if greet {
            reply(&mut w, &format!("220 {} ESMTP RustMail (envío)", self.hostname)).await?;
            w.flush().await?;
        }
        // AUTH solo cifrado, salvo en la propia máquina.
        let auth_allowed = tls || peer.ip().is_loopback();
        let mut helo = None::<String>;
        let mut user: Option<Credential> = None;
        let mut from: Option<String> = None;
        let mut rcpts: Vec<String> = Vec::new();
        let mut errors = 0;
        let mut line = Vec::with_capacity(512);
        loop {
            if r.buffer().is_empty() {
                w.flush().await?;
            }
            match tokio::time::timeout(self.idle, read_line(&mut r, &mut line, MAX_LINE)).await {
                Err(_) => {
                    reply(&mut w, "421 4.4.2 Tiempo de espera agotado").await?;
                    break;
                }
                Ok(Err(e)) => return Err(e.into()),
                Ok(Ok(ReadLine::Eof)) => break,
                Ok(Ok(ReadLine::TooLong)) => {
                    reply(&mut w, "500 5.5.2 Línea demasiado larga").await?;
                    continue;
                }
                Ok(Ok(ReadLine::Line)) => {}
            }
            let text = String::from_utf8_lossy(&line).trim_end().to_string();
            let upper = text.to_ascii_uppercase();
            if upper == "AUTH" || upper.starts_with("AUTH ") {
                if helo.is_none() {
                    reply(&mut w, "503 5.5.1 Primero EHLO").await?;
                } else if user.is_some() {
                    reply(&mut w, "503 5.5.1 Ya estás autenticado").await?;
                } else if !auth_allowed {
                    reply(&mut w, "538 5.7.11 Hace falta cifrado: usa STARTTLS antes de AUTH").await?;
                } else if self.locked_out(peer.ip()) {
                    reply(&mut w, "454 4.7.0 Demasiados intentos fallidos; inténtalo más tarde").await?;
                    break;
                } else {
                    match self.auth(&text, &mut r, &mut w).await? {
                        Some(c) => {
                            info!(%peer, user = c.username, "autenticado en el servidor de envío");
                            user = Some(c);
                            reply(&mut w, "235 2.7.0 Autenticado").await?;
                        }
                        None => {
                            self.auth_failed(peer.ip());
                            warn!(%peer, "AUTH fallida en el servidor de envío");
                            reply(&mut w, "535 5.7.8 Usuario o contraseña incorrectos").await?;
                        }
                    }
                }
                continue;
            }
            match parse_command(&text) {
                Command::Ehlo(d) => {
                    helo = Some(d);
                    from = None;
                    rcpts.clear();
                    let mut ext = vec![
                        format!("250-{} te saluda", self.hostname),
                        format!("250-SIZE {}", self.max_bytes),
                        "250-8BITMIME".into(),
                        "250-PIPELINING".into(),
                    ];
                    if !tls && self.tls_ready().is_some() {
                        ext.push("250-STARTTLS".into());
                    }
                    if auth_allowed {
                        ext.push("250-AUTH PLAIN LOGIN".into());
                    }
                    ext.push("250 ENHANCEDSTATUSCODES".into());
                    for l in ext {
                        reply(&mut w, &l).await?;
                    }
                }
                Command::Helo(d) => {
                    helo = Some(d);
                    reply(&mut w, &format!("250 {}", self.hostname)).await?;
                }
                Command::StartTls => {
                    if tls {
                        reply(&mut w, "503 5.5.1 TLS ya está activo").await?;
                    } else if self.tls_ready().is_none() {
                        reply(&mut w, "454 4.7.0 TLS no disponible por ahora").await?;
                    } else {
                        reply(&mut w, "220 2.0.0 Listo para empezar TLS").await?;
                        w.flush().await?;
                        let rd = r.into_inner();
                        let wr = w.into_inner();
                        return Ok(Next::StartTls(rd.unsplit(wr)));
                    }
                }
                Command::Mail { from: f, size } => {
                    let Some(cred) = &user else {
                        reply(&mut w, "530 5.7.0 Hace falta autenticarse (AUTH) para enviar").await?;
                        errors += 1;
                        if errors > 10 {
                            break;
                        }
                        continue;
                    };
                    if from.is_some() {
                        reply(&mut w, "503 5.5.1 Ya hay una transacción en curso").await?;
                    } else if size.is_some_and(|n| n > self.max_bytes) {
                        reply(&mut w, "552 5.3.4 El mensaje supera el tamaño máximo").await?;
                    } else if f.is_empty() {
                        reply(&mut w, "553 5.7.1 Hace falta un remitente").await?;
                    } else if !domain_allowed(cred, &f) {
                        reply(&mut w, &format!("553 5.7.1 Esta credencial no puede enviar como {f}")).await?;
                    } else {
                        from = Some(f);
                        reply(&mut w, "250 2.1.0 OK").await?;
                    }
                }
                Command::Rcpt(to) => {
                    if user.is_none() {
                        reply(&mut w, "530 5.7.0 Hace falta autenticarse (AUTH) para enviar").await?;
                        errors += 1;
                        if errors > 10 {
                            break;
                        }
                    } else if from.is_none() {
                        reply(&mut w, "503 5.5.1 Primero MAIL FROM").await?;
                    } else if rcpts.len() >= MAX_RCPTS {
                        reply(&mut w, "452 4.5.3 Demasiados destinatarios").await?;
                    } else {
                        if !rcpts.contains(&to) {
                            rcpts.push(to);
                        }
                        reply(&mut w, "250 2.1.5 OK").await?;
                    }
                }
                Command::Data => {
                    let (Some(cred), Some(f)) = (&user, &from) else {
                        reply(&mut w, if user.is_none() { "530 5.7.0 Hace falta autenticarse (AUTH) para enviar" } else { "503 5.5.1 Primero MAIL FROM" }).await?;
                        continue;
                    };
                    if rcpts.is_empty() {
                        reply(&mut w, "554 5.5.1 No hay destinatarios").await?;
                        continue;
                    }
                    reply(&mut w, "354 Adelante; termina con <CRLF>.<CRLF>").await?;
                    w.flush().await?;
                    let msg = match self.data(&mut r, cred, f, &rcpts, peer, helo.as_deref().unwrap_or(""), tls).await {
                        Ok(Ok(id)) => format!("250 2.0.0 OK en cola {id}"),
                        Ok(Err(m)) => m,
                        Err(e) => {
                            warn!(error = %e, "no se pudo guardar el mensaje del servidor de envío");
                            "451 4.3.0 Error temporal, inténtalo más tarde".into()
                        }
                    };
                    if msg.is_empty() {
                        break;
                    }
                    reply(&mut w, &msg).await?;
                    from = None;
                    rcpts.clear();
                }
                Command::Rset => {
                    from = None;
                    rcpts.clear();
                    reply(&mut w, "250 2.0.0 OK").await?;
                }
                Command::Noop => reply(&mut w, "250 2.0.0 OK").await?,
                Command::Vrfy => reply(&mut w, "252 2.5.0 No se verifican direcciones").await?,
                Command::Quit => {
                    reply(&mut w, "221 2.0.0 Adiós").await?;
                    break;
                }
                Command::Auth => unreachable!("AUTH se trata antes"),
                Command::Unknown(_) | Command::Invalid(_) => {
                    errors += 1;
                    reply(&mut w, "500 5.5.1 Comando no reconocido").await?;
                    if errors > 10 {
                        break;
                    }
                }
            }
        }
        w.flush().await?;
        Ok(Next::Done)
    }

    /// AUTH PLAIN / LOGIN. `None` = credenciales incorrectas.
    async fn auth<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(&self, line: &str, r: &mut R, w: &mut W) -> anyhow::Result<Option<Credential>> {
        let mut parts = line.split_whitespace().skip(1);
        let mech = parts.next().unwrap_or("").to_ascii_uppercase();
        let initial = parts.next().map(str::to_string);
        let (u, p) = match mech.as_str() {
            "PLAIN" => {
                let resp = match initial {
                    Some(i) => i,
                    None => prompt(w, r, "334 ", self.idle).await?,
                };
                let Ok(raw) = B64.decode(resp.trim()) else { return Ok(None) };
                let mut it = raw.split(|b| *b == 0);
                let (_authz, u, p) = (it.next(), it.next(), it.next());
                match (u, p) {
                    (Some(u), Some(p)) => (String::from_utf8_lossy(u).into_owned(), String::from_utf8_lossy(p).into_owned()),
                    _ => return Ok(None),
                }
            }
            "LOGIN" => {
                let u = match initial {
                    Some(i) => i,
                    None => prompt(w, r, "334 VXNlcm5hbWU6", self.idle).await?,
                };
                let p = prompt(w, r, "334 UGFzc3dvcmQ6", self.idle).await?;
                let dec = |s: &str| B64.decode(s.trim()).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
                match (dec(&u), dec(&p)) {
                    (Some(u), Some(p)) => (u, p),
                    _ => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        verify(&self.db, &u, &p).await
    }

    /// Lee DATA, lo guarda y lo encola. `Ok(Err(msg))` = respuesta de error para el cliente
    /// (vacía si el cliente se fue).
    #[allow(clippy::too_many_arguments)]
    async fn data<R: AsyncBufRead + Unpin>(
        &self,
        r: &mut R,
        cred: &Credential,
        from: &str,
        rcpts: &[String],
        peer: SocketAddr,
        helo: &str,
        tls: bool,
    ) -> anyhow::Result<Result<String, String>> {
        let id = util::new_id("sub");
        let mut body = format!(
            "Received: from {helo} ([{}])\r\n\tby {} (RustMail) with {} id {id}\r\n\t(autenticado como {});\r\n\t{}\r\n",
            peer.ip(),
            self.hostname,
            if tls { "ESMTPSA" } else { "ESMTPA" },
            cred.username,
            chrono::Utc::now().to_rfc2822()
        )
        .into_bytes();
        let header_len = body.len();
        let mut line = Vec::with_capacity(1024);
        let mut too_big = false;
        loop {
            match tokio::time::timeout(self.idle, read_line(r, &mut line, 1024 * 1024)).await {
                Err(_) | Ok(Ok(ReadLine::Eof)) => return Ok(Err(String::new())),
                Ok(Err(e)) => return Err(e.into()),
                Ok(Ok(ReadLine::TooLong)) => {
                    too_big = true;
                    continue;
                }
                Ok(Ok(ReadLine::Line)) => {}
            }
            if line == b".\r\n" || line == b".\n" {
                break;
            }
            if too_big {
                continue;
            }
            body.extend_from_slice(if line.starts_with(b"..") { &line[1..] } else { &line[..] });
            if body.ends_with(b"\n") && !body.ends_with(b"\r\n") {
                body.pop();
                body.extend_from_slice(b"\r\n");
            }
            if body.len() - header_len > self.max_bytes {
                too_big = true;
                body.truncate(header_len);
            }
        }
        if too_big {
            return Ok(Err("552 5.3.4 El mensaje supera el tamaño máximo".into()));
        }
        // La cabecera From también debe ser de un dominio permitido (si no, DMARC fallaría o sería suplantación).
        let header_from = super::dkim::from_domain(&body[header_len..]);
        match header_from {
            None => return Ok(Err("550 5.6.0 Falta la cabecera From".into())),
            Some(d) if !cred.allowed_domains.is_empty() && !cred.allowed_domains.contains(&d) => {
                return Ok(Err(format!("550 5.7.1 Esta credencial no puede enviar como @{d}")));
            }
            _ => {}
        }
        let key = self.blobs.put(&body).await?;
        enqueue(&self.db, &key, body.len(), from, rcpts, &format!("relay:{}", cred.username)).await?;
        if let Some(e) = &self.engine {
            e.wake();
        }
        info!(id, user = cred.username, rcpts = rcpts.len(), "mensaje aceptado para entrega directa");
        Ok(Ok(id))
    }
}

/// Pide una línea de AUTH (`334 ...`). «*» si el cliente cancela o se va.
async fn prompt<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(w: &mut W, r: &mut R, text: &str, idle: Duration) -> anyhow::Result<String> {
    reply(w, text).await?;
    w.flush().await?;
    let mut buf = Vec::new();
    Ok(match tokio::time::timeout(idle, read_line(r, &mut buf, MAX_LINE)).await {
        Ok(Ok(ReadLine::Line)) => String::from_utf8_lossy(&buf).trim().to_string(),
        _ => "*".into(),
    })
}

fn domain_allowed(c: &Credential, addr: &str) -> bool {
    c.allowed_domains.is_empty() || util::domain_of(addr).is_some_and(|d| c.allowed_domains.contains(&d))
}

async fn reply<W: AsyncWrite + Unpin>(w: &mut W, line: &str) -> std::io::Result<()> {
    w.write_all(line.as_bytes()).await?;
    w.write_all(b"\r\n").await
}
