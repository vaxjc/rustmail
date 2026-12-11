//! `rustmail-cli drive …`: archivos de RustMail Drive. Las subidas van por trozos (reanudables en el servidor)
//! y las descargas en flujo: ni unas ni otras cargan el archivo entero en memoria.

use crate::{
    error::{other, usage, Result},
    mail::seg,
    out, Ctx,
};
use clap::Subcommand;
use reqwest::Method;
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const DRIVE_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli drive ls
  rustmail-cli drive ls drv_01jf3k...            (contenido de una carpeta)
  rustmail-cli drive ls --shared                 (compartido conmigo; también --recent, --starred, --trash)
  rustmail-cli drive mkdir \"Facturas 2026\"
  rustmail-cli drive upload informe.pdf fotos/*.jpg --to drv_01jf3k...
  rustmail-cli drive download drv_01jf3k... -o copia.pdf
  rustmail-cli drive share drv_01jf3k... --with ana@empresa.com --role editor
  rustmail-cli drive share drv_01jf3k... --link anyone
  rustmail-cli drive rm drv_01jf3k...            (a la papelera)
  rustmail-cli drive rm drv_01jf3k... --forever --yes";

/// Tamaño de cada trozo de subida.
const CHUNK: usize = 8 * 1024 * 1024;

#[derive(Subcommand, Debug)]
pub enum DriveCmd {
    /// Lista una carpeta (sin id, la raíz de «Mi unidad») o una vista.
    Ls {
        /// Id de la carpeta.
        #[arg(value_name = "CARPETA")]
        folder: Option<String>,
        /// Compartido conmigo.
        #[arg(long, conflicts_with_all = ["recent", "starred", "trash"])]
        shared: bool,
        /// Recientes.
        #[arg(long, conflicts_with_all = ["starred", "trash"])]
        recent: bool,
        /// Destacados.
        #[arg(long, conflicts_with = "trash")]
        starred: bool,
        /// Papelera.
        #[arg(long)]
        trash: bool,
    },
    /// Sube uno o varios archivos.
    Upload {
        /// Archivos locales.
        #[arg(value_name = "ARCHIVO", required = true)]
        files: Vec<PathBuf>,
        /// Carpeta destino (id); por defecto, la raíz de «Mi unidad».
        #[arg(long, value_name = "CARPETA")]
        to: Option<String>,
    },
    /// Descarga un archivo.
    Download {
        /// Id del archivo.
        #[arg(value_name = "ID")]
        id: String,
        /// Ruta de destino (por defecto, el nombre del archivo en el directorio actual; «-» = salida estándar).
        #[arg(short = 'o', long, value_name = "RUTA")]
        output: Option<String>,
    },
    /// Crea una carpeta.
    Mkdir {
        /// Nombre de la carpeta.
        #[arg(value_name = "NOMBRE")]
        name: String,
        /// Dentro de esta carpeta (id).
        #[arg(long = "in", value_name = "CARPETA")]
        parent: Option<String>,
    },
    /// Comparte con una persona o grupo, o cambia el enlace.
    Share {
        /// Id del archivo o carpeta.
        #[arg(value_name = "ID")]
        id: String,
        /// Correo de la persona o grupo de la organización.
        #[arg(long = "with", value_name = "CORREO")]
        with: Option<String>,
        /// Rol: viewer (lector), commenter (comentarista) o editor.
        #[arg(long, default_value = "viewer", value_parser = ["viewer", "commenter", "editor"])]
        role: String,
        /// Enlace: off, org (cualquiera de la organización) o anyone (cualquiera con el enlace).
        #[arg(long, value_parser = ["off", "org", "anyone"])]
        link: Option<String>,
    },
    /// Mueve a la papelera (con --forever, borra para siempre).
    Rm {
        /// Ids de archivos o carpetas.
        #[arg(value_name = "ID", required = true)]
        ids: Vec<String>,
        /// Borrar para siempre (irreversible; exige --yes).
        #[arg(long)]
        forever: bool,
        /// Confirma el borrado definitivo.
        #[arg(long)]
        yes: bool,
    },
}

fn kind_label(v: &Value) -> &'static str {
    match out::s(v, "kind") {
        "folder" => "carpeta",
        "doc" => "documento",
        "sheet" => "hoja",
        "slides" => "presentación",
        _ => "archivo",
    }
}

fn size(v: &Value) -> String {
    if out::s(v, "kind") == "folder" {
        "—".into()
    } else {
        human(out::i(v, "size"))
    }
}

fn human(n: i64) -> String {
    if n >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        out::human_size(n)
    }
}

fn print_items(v: &Value) {
    let items = out::arr(v, "items");
    if items.is_empty() {
        println!("No hay nada aquí.");
        return;
    }
    let rows: Vec<Vec<String>> = items
        .iter()
        .map(|i| {
            vec![
                out::s(i, "id").to_string(),
                out::s(i, "name").to_string(),
                kind_label(i).to_string(),
                size(i),
                out::short_date(out::i(i, "updated_at")),
                out::s(i, "owner_email").to_string(),
            ]
        })
        .collect();
    out::table(&["ID", "NOMBRE", "TIPO", "TAMAÑO", "MODIFICADO", "PROPIETARIO"], &rows, Some(1));
}

pub async fn run(ctx: &Ctx, cmd: DriveCmd) -> Result<()> {
    let api = ctx.api()?;
    match cmd {
        DriveCmd::Ls { folder, shared, recent, starred, trash } => {
            let path = if shared {
                "/drive/shared".to_string()
            } else if recent {
                "/drive/recent".into()
            } else if starred {
                "/drive/starred".into()
            } else if trash {
                "/drive/trash".into()
            } else {
                "/drive/items".into()
            };
            let q: Vec<(&str, String)> = match &folder {
                Some(f) => vec![("parent", seg(f)?)],
                None => vec![],
            };
            let v = api.get(&path, &q).await?;
            ctx.show(&v, |v| {
                if let Some(p) = v["path"].as_array().filter(|p| !p.is_empty()) {
                    let names: Vec<&str> = p.iter().map(|c| out::s(c, "name")).collect();
                    println!("{}\n", names.join(" › "));
                }
                print_items(v);
            });
        }
        DriveCmd::Mkdir { name, parent } => {
            let parent = parent.map(|p| seg(&p)).transpose()?;
            let v = api.post("/drive/folders", json!({"name": name, "parent_id": parent})).await?;
            ctx.show(&v, |v| println!("Carpeta creada: {} ({})", out::s(&v["item"], "name"), out::s(&v["item"], "id")));
        }
        DriveCmd::Upload { files, to } => {
            let to = to.map(|p| seg(&p)).transpose()?;
            let mut items = Vec::new();
            for f in &files {
                items.push(upload(&api, f, to.as_deref()).await?);
                if !ctx.json {
                    let it = items.last().expect("recién subido");
                    println!("Subido: {} ({}) → {}", out::s(it, "name"), size(it), out::s(it, "id"));
                }
            }
            if ctx.json {
                out::print_json(&json!({"items": items}));
            }
        }
        DriveCmd::Download { id, output } => {
            let id = seg(&id)?;
            let meta = api.get(&format!("/drive/items/{id}"), &[]).await?;
            let name = out::s(&meta["item"], "name").to_string();
            if out::s(&meta["item"], "kind") == "folder" {
                return Err(usage("Es una carpeta: descarga sus archivos uno a uno (rustmail-cli drive ls <id>)"));
            }
            let req = api.request(Method::GET, &format!("/drive/items/{id}/content?download=1")).timeout(Duration::from_secs(6 * 3600));
            let mut resp = api.send_raw(req).await?;
            let to_stdout = output.as_deref() == Some("-");
            let dest = PathBuf::from(output.unwrap_or_else(|| safe_local_name(&name)));
            let mut written = 0u64;
            if to_stdout {
                let mut so = tokio::io::stdout();
                while let Some(c) = resp.chunk().await.map_err(|e| other(format!("Descarga interrumpida: {e}")))? {
                    so.write_all(&c).await.map_err(|e| other(e.to_string()))?;
                    written += c.len() as u64;
                }
                so.flush().await.map_err(|e| other(e.to_string()))?;
            } else {
                let tmp = dest.with_extension("rustmail-descarga");
                let mut f = tokio::fs::File::create(&tmp).await.map_err(|e| other(format!("No se pudo crear {}: {e}", tmp.display())))?;
                while let Some(c) = resp.chunk().await.map_err(|e| other(format!("Descarga interrumpida: {e}")))? {
                    f.write_all(&c).await.map_err(|e| other(e.to_string()))?;
                    written += c.len() as u64;
                }
                f.sync_all().await.map_err(|e| other(e.to_string()))?;
                drop(f);
                tokio::fs::rename(&tmp, &dest).await.map_err(|e| other(e.to_string()))?;
            }
            if ctx.json {
                out::print_json(&json!({"ok": true, "path": if to_stdout { Value::Null } else { json!(dest.display().to_string()) }, "bytes": written}));
            } else if !to_stdout {
                println!("Descargado: {} ({})", dest.display(), human(written as i64));
            }
        }
        DriveCmd::Share { id, with, role, link } => {
            let id = seg(&id)?;
            if with.is_none() && link.is_none() {
                return Err(usage("Indica --with <correo> para compartir con alguien o --link off|org|anyone"));
            }
            let mut res = json!({});
            if let Some(email) = with {
                let v = api.post(&format!("/drive/items/{id}/shares"), json!({"email": email, "role": role})).await?;
                res["share"] = v["share"].clone();
            }
            if let Some(l) = link {
                let v = api.put(&format!("/drive/items/{id}/link"), json!({"audience": l})).await?;
                res["link"] = v["link"].clone();
                res["link_url"] = v["link_url"].clone();
            }
            ctx.show(&res, |v| {
                if !v["share"].is_null() {
                    println!("Compartido con {} ({}).", out::s(&v["share"], "email"), out::s(&v["share"], "role"));
                }
                if !v["link"].is_null() {
                    match out::s(&v["link"], "audience") {
                        "off" => println!("Enlace desactivado."),
                        "org" => println!("Enlace para la organización: {}", out::s(v, "link_url")),
                        _ => println!("Enlace para cualquiera: {}", out::s(v, "link_url")),
                    }
                }
            });
        }
        DriveCmd::Rm { ids, forever, yes } => {
            if forever && !yes {
                return Err(usage("Borrar para siempre es irreversible: añade --yes para confirmarlo"));
            }
            let ids = ids.iter().map(|i| seg(i)).collect::<Result<Vec<_>>>()?;
            let v = api.post("/drive/items/actions", json!({"ids": ids, "action": if forever { "delete_forever" } else { "trash" }})).await?;
            ctx.show(&v, |v| {
                let n = out::i(v, "done");
                println!("{n} {} {}.", if n == 1 { "elemento" } else { "elementos" }, if forever { "borrados para siempre" } else { "movidos a la papelera" });
                for e in out::arr(v, "errors") {
                    eprintln!("  {}: {}", out::s(e, "id"), out::s(e, "error"));
                }
            });
            if !out::arr(&v, "errors").is_empty() {
                return Err(crate::error::Error::Api("Algunos elementos no se pudieron borrar".into()));
            }
        }
    }
    Ok(())
}

/// Nombre de archivo local seguro (sin rutas).
fn safe_local_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).collect();
    let n = n.trim().trim_start_matches('.').to_string();
    if n.is_empty() { "descarga".into() } else { n }
}

async fn upload(api: &crate::client::Api, path: &std::path::Path, parent: Option<&str>) -> Result<Value> {
    let mut f = tokio::fs::File::open(path).await.map_err(|e| other(format!("No se pudo abrir {}: {e}", path.display())))?;
    let size = f.metadata().await.map_err(|e| other(e.to_string()))?.len();
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| usage(format!("Nombre de archivo no válido: {}", path.display())))?;
    let start = api.post("/drive/uploads", json!({"name": name, "size": size, "parent_id": parent})).await?;
    let id = out::s(&start["upload"], "id").to_string();
    let mut offset = 0u64;
    let mut buf = vec![0u8; CHUNK];
    while offset < size {
        let mut n = 0;
        while n < CHUNK {
            let r = f.read(&mut buf[n..]).await.map_err(|e| other(e.to_string()))?;
            if r == 0 {
                break;
            }
            n += r;
        }
        if n == 0 {
            break;
        }
        let req = api
            .request(Method::PUT, &format!("/drive/uploads/{id}?offset={offset}"))
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .timeout(Duration::from_secs(600))
            .body(buf[..n].to_vec());
        api.send_json(req).await?;
        offset += n as u64;
    }
    let done = api.post(&format!("/drive/uploads/{id}/complete"), json!({})).await?;
    Ok(done["item"].clone())
}
