//! SMTP entrante (MX). Decide rápido y delega el trabajo pesado a la cola.

pub mod protocol;
pub mod server;

pub use server::{INBOUND_JOB, InboundJob, InboundRecipient, InboundTls, SmtpServer};
