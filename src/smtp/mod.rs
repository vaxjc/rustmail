//! Inbound SMTP (MX). Decides quickly and hands the heavy work to the queue.

pub mod protocol;
pub mod server;

pub use server::{INBOUND_JOB, InboundJob, InboundRecipient, InboundTls, SmtpServer};
