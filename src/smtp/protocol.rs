//! Parte pura del protocolo: parseo de comandos y lectura de líneas con límite. Sin red, fácil de probar.

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Ehlo(String),
    Helo(String),
    /// Remitente (vacío = `<>`, rebotes) y `SIZE=` declarado.
    Mail {
        from: String,
        size: Option<usize>,
    },
    Rcpt(String),
    Data,
    Rset,
    Noop,
    Quit,
    Vrfy,
    StartTls,
    Auth,
    Unknown(String),
    Invalid(&'static str),
}

pub fn parse_command(line: &str) -> Command {
    let line = line.trim_end_matches(['\r', '\n']);
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    match verb.to_ascii_uppercase().as_str() {
        "EHLO" if !rest.is_empty() => {
            Command::Ehlo(rest.split_whitespace().next().unwrap_or("").to_string())
        }
        "HELO" if !rest.is_empty() => {
            Command::Helo(rest.split_whitespace().next().unwrap_or("").to_string())
        }
        "EHLO" | "HELO" => Command::Invalid("501 5.5.4 Falta el dominio"),
        "MAIL" => match parse_path(rest, "FROM:") {
            Some((from, params)) => {
                let size = params
                    .iter()
                    .find_map(|p| p.strip_prefix("SIZE=").or_else(|| p.strip_prefix("size=")));
                match size.map(str::parse::<usize>) {
                    Some(Err(_)) => Command::Invalid("501 5.5.4 SIZE inválido"),
                    Some(Ok(n)) => Command::Mail {
                        from,
                        size: Some(n),
                    },
                    None => Command::Mail { from, size: None },
                }
            }
            None => Command::Invalid("501 5.5.4 Sintaxis: MAIL FROM:<direccion>"),
        },
        "RCPT" => match parse_path(rest, "TO:") {
            Some((to, _)) if !to.is_empty() => Command::Rcpt(to),
            _ => Command::Invalid("501 5.5.4 Sintaxis: RCPT TO:<direccion>"),
        },
        "DATA" => Command::Data,
        "RSET" => Command::Rset,
        "NOOP" => Command::Noop,
        "QUIT" => Command::Quit,
        "VRFY" | "EXPN" => Command::Vrfy,
        "STARTTLS" => Command::StartTls,
        "AUTH" => Command::Auth,
        _ => Command::Unknown(verb.to_string()),
    }
}

/// `FROM:<a@b.com> SIZE=10` → (`a@b.com`, [`SIZE=10`]). Tolera espacio tras los dos puntos.
fn parse_path(rest: &str, keyword: &str) -> Option<(String, Vec<String>)> {
    if rest.len() < keyword.len() || !rest[..keyword.len()].eq_ignore_ascii_case(keyword) {
        return None;
    }
    let rest = rest[keyword.len()..].trim_start();
    let rest = rest.strip_prefix('<')?;
    let end = rest.find('>')?;
    let addr = rest[..end].trim();
    // Ruta de origen obsoleta (`<@relay:user@dom>`): nos quedamos con la dirección final.
    let addr = addr.rsplit_once(':').map(|(_, a)| a).unwrap_or(addr);
    if !addr.is_empty() && !is_plausible_address(addr) {
        return None;
    }
    let params = rest[end + 1..]
        .split_whitespace()
        .map(str::to_string)
        .collect();
    Some((addr.to_lowercase(), params))
}

fn is_plausible_address(addr: &str) -> bool {
    match addr.rsplit_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && local.len() <= 64
                && !domain.is_empty()
                && domain.len() <= 253
                && !addr
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || c == '<' || c == '>')
        }
        None => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadLine {
    Line,
    TooLong,
    Eof,
}

/// Lee hasta `\n` sin pasar de `max` bytes. Si la línea es más larga, la descarta entera y devuelve `TooLong`,
/// así un cliente no puede hacernos guardar en memoria una línea infinita.
pub async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<ReadLine> {
    buf.clear();
    let mut too_long = false;
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return Ok(if buf.is_empty() && !too_long {
                ReadLine::Eof
            } else if too_long {
                ReadLine::TooLong
            } else {
                ReadLine::Line
            });
        }
        let (take, done) = match memchr(b'\n', chunk) {
            Some(i) => (i + 1, true),
            None => (chunk.len(), false),
        };
        if !too_long {
            if buf.len() + take > max {
                too_long = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&chunk[..take]);
            }
        }
        reader.consume(take);
        if done {
            return Ok(if too_long {
                ReadLine::TooLong
            } else {
                ReadLine::Line
            });
        }
    }
}

fn memchr(needle: u8, hay: &[u8]) -> Option<usize> {
    hay.iter().position(|b| *b == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        assert_eq!(
            parse_command("EHLO mail.ejemplo.com\r\n"),
            Command::Ehlo("mail.ejemplo.com".into())
        );
        assert_eq!(
            parse_command("ehlo"),
            Command::Invalid("501 5.5.4 Falta el dominio")
        );
        assert_eq!(
            parse_command("MAIL FROM:<Ana@Ejemplo.com> SIZE=1024 BODY=8BITMIME"),
            Command::Mail {
                from: "ana@ejemplo.com".into(),
                size: Some(1024)
            }
        );
        assert_eq!(
            parse_command("MAIL FROM:<>"),
            Command::Mail {
                from: "".into(),
                size: None
            }
        );
        assert_eq!(
            parse_command("mail from: <a@b.c>"),
            Command::Mail {
                from: "a@b.c".into(),
                size: None
            }
        );
        assert_eq!(
            parse_command("RCPT TO:<@relay.x:bob@b.com>"),
            Command::Rcpt("bob@b.com".into())
        );
        assert!(matches!(parse_command("RCPT TO:<>"), Command::Invalid(_)));
        assert!(matches!(
            parse_command("RCPT TO:<sin-arroba>"),
            Command::Invalid(_)
        ));
        assert!(matches!(
            parse_command("MAIL FROM:a@b.c"),
            Command::Invalid(_)
        ));
        assert_eq!(parse_command("XYZZY"), Command::Unknown("XYZZY".into()));
    }

    #[tokio::test]
    async fn line_limit() {
        let data = b"corta\r\nlarguisima-linea\r\nfin\r\n".to_vec();
        let mut r = tokio::io::BufReader::with_capacity(4, &data[..]);
        let mut buf = Vec::new();
        assert_eq!(
            read_line(&mut r, &mut buf, 10).await.unwrap(),
            ReadLine::Line
        );
        assert_eq!(buf, b"corta\r\n");
        assert_eq!(
            read_line(&mut r, &mut buf, 10).await.unwrap(),
            ReadLine::TooLong
        );
        assert_eq!(
            read_line(&mut r, &mut buf, 10).await.unwrap(),
            ReadLine::Line
        );
        assert_eq!(buf, b"fin\r\n");
        assert_eq!(
            read_line(&mut r, &mut buf, 10).await.unwrap(),
            ReadLine::Eof
        );
    }
}
