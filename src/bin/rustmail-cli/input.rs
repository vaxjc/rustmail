//! Lectura de secretos y de la entrada estándar.

use crate::error::{other, usage, Result};
use std::io::{self, BufRead, IsTerminal, Read};

pub fn stdin_is_tty() -> bool {
    io::stdin().is_terminal()
}

fn read_line_stdin() -> Result<String> {
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).map_err(|e| other(format!("No se pudo leer la entrada estándar: {e}")))?;
    let line = line.strip_suffix('\n').unwrap_or(&line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    Ok(line.to_string())
}

/// Un secreto: sin eco si hay terminal; si no, una línea de la entrada estándar.
/// Con `confirm` (y terminal) lo pide dos veces.
pub fn secret(prompt: &str, confirm: bool) -> Result<String> {
    if stdin_is_tty() {
        let p = rpassword::prompt_password(prompt).map_err(|e| other(format!("No se pudo leer del terminal: {e}")))?;
        if confirm {
            let p2 = rpassword::prompt_password("Repítela: ").map_err(|e| other(format!("No se pudo leer del terminal: {e}")))?;
            if p != p2 {
                return Err(usage("Las contraseñas no coinciden"));
            }
        }
        Ok(p)
    } else {
        read_line_stdin()
    }
}

/// Toda la entrada estándar (para el cuerpo de un correo).
pub fn read_all_stdin() -> Result<String> {
    let mut s = String::new();
    io::stdin().lock().read_to_string(&mut s).map_err(|e| other(format!("No se pudo leer la entrada estándar: {e}")))?;
    Ok(s)
}
