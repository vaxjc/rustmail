//! Reading secrets and standard input.

use crate::error::{Result, other, usage};
use std::io::{self, BufRead, IsTerminal, Read};

pub fn stdin_is_tty() -> bool {
    io::stdin().is_terminal()
}

fn read_line_stdin() -> Result<String> {
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).map_err(|e| other(format!("Could not read standard input: {e}")))?;
    let line = line.strip_suffix('\n').unwrap_or(&line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    Ok(line.to_string())
}

/// A secret: without echo if there is a terminal; otherwise, one line from standard input.
/// With `confirm` (and a terminal) it asks twice.
pub fn secret(prompt: &str, confirm: bool) -> Result<String> {
    if stdin_is_tty() {
        let p = rpassword::prompt_password(prompt).map_err(|e| other(format!("Could not read from the terminal: {e}")))?;
        if confirm {
            let p2 = rpassword::prompt_password("Repeat it: ").map_err(|e| other(format!("Could not read from the terminal: {e}")))?;
            if p != p2 {
                return Err(usage("Passwords don't match"));
            }
        }
        Ok(p)
    } else {
        read_line_stdin()
    }
}

/// All of standard input (for an email body).
pub fn read_all_stdin() -> Result<String> {
    let mut s = String::new();
    io::stdin().lock().read_to_string(&mut s).map_err(|e| other(format!("Could not read standard input: {e}")))?;
    Ok(s)
}
