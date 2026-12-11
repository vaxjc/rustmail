//! Protocolo de sincronización de Yjs («y-sync» + «awareness») sobre WebSocket, en binario lib0.
//!
//! Mensajes (primer varuint = tipo):
//! - `0` sync: `0` paso 1 (vector de estado), `1` paso 2 (actualización), `2` actualización.
//! - `1` awareness: actualización de presencia (cursores, nombres, colores).
//! - `2` auth: `0` + motivo = permiso denegado.
//! - `3` pedir awareness.
//! - `100` control de RustMail: una cadena JSON (`hello`, `saved`, `reset`, `comments`, `version`, `meta`, `readonly`).
//!
//! Se implementa a mano (es un formato mínimo) para no depender de la API de `yrs::sync`, que cambia entre versiones.

use anyhow::{anyhow, bail, Result};

pub const MSG_SYNC: u64 = 0;
pub const MSG_AWARENESS: u64 = 1;
pub const MSG_AUTH: u64 = 2;
pub const MSG_QUERY_AWARENESS: u64 = 3;
pub const MSG_CONTROL: u64 = 100;

pub const SYNC_STEP1: u64 = 0;
pub const SYNC_STEP2: u64 = 1;
pub const SYNC_UPDATE: u64 = 2;

/// Mensaje recibido de un cliente.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    SyncStep1(Vec<u8>),
    SyncStep2(Vec<u8>),
    Update(Vec<u8>),
    Awareness(Vec<u8>),
    QueryAwareness,
    Control(String),
    Other,
}

// ---------- Codificación lib0 ----------

pub fn write_var_uint(out: &mut Vec<u8>, mut n: u64) {
    while n > 0x7f {
        out.push(0x80 | (n as u8 & 0x7f));
        n >>= 7;
    }
    out.push(n as u8);
}

pub fn write_var_bytes(out: &mut Vec<u8>, b: &[u8]) {
    write_var_uint(out, b.len() as u64);
    out.extend_from_slice(b);
}

pub fn write_var_string(out: &mut Vec<u8>, s: &str) {
    write_var_bytes(out, s.as_bytes());
}

pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn done(&self) -> bool {
        self.pos >= self.buf.len()
    }

    pub fn var_uint(&mut self) -> Result<u64> {
        let mut n: u64 = 0;
        let mut shift = 0;
        loop {
            let b = *self.buf.get(self.pos).ok_or_else(|| anyhow!("mensaje truncado"))?;
            self.pos += 1;
            n |= ((b & 0x7f) as u64) << shift;
            if b < 0x80 {
                return Ok(n);
            }
            shift += 7;
            if shift > 63 {
                bail!("entero demasiado largo");
            }
        }
    }

    pub fn var_bytes(&mut self) -> Result<&'a [u8]> {
        let len = self.var_uint()? as usize;
        let end = self.pos.checked_add(len).ok_or_else(|| anyhow!("longitud inválida"))?;
        let b = self.buf.get(self.pos..end).ok_or_else(|| anyhow!("mensaje truncado"))?;
        self.pos = end;
        Ok(b)
    }

    pub fn var_string(&mut self) -> Result<String> {
        Ok(std::str::from_utf8(self.var_bytes()?)?.to_string())
    }
}

// ---------- Mensajes ----------

pub fn decode(buf: &[u8]) -> Result<Incoming> {
    let mut r = Reader::new(buf);
    Ok(match r.var_uint()? {
        MSG_SYNC => match r.var_uint()? {
            SYNC_STEP1 => Incoming::SyncStep1(r.var_bytes()?.to_vec()),
            SYNC_STEP2 => Incoming::SyncStep2(r.var_bytes()?.to_vec()),
            SYNC_UPDATE => Incoming::Update(r.var_bytes()?.to_vec()),
            _ => Incoming::Other,
        },
        MSG_AWARENESS => Incoming::Awareness(r.var_bytes()?.to_vec()),
        MSG_QUERY_AWARENESS => Incoming::QueryAwareness,
        MSG_CONTROL => Incoming::Control(r.var_string()?),
        _ => Incoming::Other,
    })
}

fn sync_msg(kind: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    write_var_uint(&mut out, MSG_SYNC);
    write_var_uint(&mut out, kind);
    write_var_bytes(&mut out, payload);
    out
}

pub fn step1(state_vector: &[u8]) -> Vec<u8> {
    sync_msg(SYNC_STEP1, state_vector)
}

pub fn step2(update: &[u8]) -> Vec<u8> {
    sync_msg(SYNC_STEP2, update)
}

pub fn update(update: &[u8]) -> Vec<u8> {
    sync_msg(SYNC_UPDATE, update)
}

pub fn awareness(update: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(update.len() + 4);
    write_var_uint(&mut out, MSG_AWARENESS);
    write_var_bytes(&mut out, update);
    out
}

pub fn control(json: &serde_json::Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_var_uint(&mut out, MSG_CONTROL);
    write_var_string(&mut out, &json.to_string());
    out
}

pub fn permission_denied(reason: &str) -> Vec<u8> {
    let mut out = Vec::new();
    write_var_uint(&mut out, MSG_AUTH);
    write_var_uint(&mut out, 0);
    write_var_string(&mut out, reason);
    out
}

// ---------- Awareness ----------

/// Una entrada de una actualización de awareness: cliente Yjs, reloj y estado JSON (`"null"` = se fue).
#[derive(Debug, Clone, PartialEq)]
pub struct AwarenessEntry {
    pub client_id: u64,
    pub clock: u64,
    pub state: String,
}

pub fn decode_awareness(buf: &[u8]) -> Result<Vec<AwarenessEntry>> {
    let mut r = Reader::new(buf);
    let n = r.var_uint()?;
    if n > 10_000 {
        bail!("demasiadas entradas de presencia");
    }
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let client_id = r.var_uint()?;
        let clock = r.var_uint()?;
        let state = r.var_string()?;
        out.push(AwarenessEntry { client_id, clock, state });
    }
    Ok(out)
}

pub fn encode_awareness(entries: &[AwarenessEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    write_var_uint(&mut out, entries.len() as u64);
    for e in entries {
        write_var_uint(&mut out, e.client_id);
        write_var_uint(&mut out, e.clock);
        write_var_string(&mut out, &e.state);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let m = step1(&[1, 2, 3]);
        assert_eq!(decode(&m).unwrap(), Incoming::SyncStep1(vec![1, 2, 3]));
        let big = vec![7u8; 300];
        assert_eq!(decode(&update(&big)).unwrap(), Incoming::Update(big.clone()));
        let a = vec![AwarenessEntry { client_id: 123456789, clock: 3, state: "{\"a\":1}".into() }];
        assert_eq!(decode_awareness(&encode_awareness(&a)).unwrap(), a);
        let c = control(&serde_json::json!({"t": "hello"}));
        assert_eq!(decode(&c).unwrap(), Incoming::Control("{\"t\":\"hello\"}".into()));
        assert!(decode(&[0, 0, 5, 1]).is_err());
    }
}
