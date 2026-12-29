//! [CORE MANDATORY FEATURE — DO NOT REMOVE]
//! Intranet SMTP Email Relay (`邮件中继`) is the user's #1 non-negotiable core workflow for
//! moving clipboard text, screenshots (RFC 2387 CID inline), OCR text, and local files inside
//! isolated intranet environments. Modularize or harden freely, NEVER delete or disable this module.

pub mod config;
pub mod service;
mod template;

pub use config::{EmailRelayConfig, MASKED_EMAIL_PASSWORD};
pub use service::EmailService;
