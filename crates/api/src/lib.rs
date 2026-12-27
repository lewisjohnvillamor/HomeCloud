//! HomeCloud HTTP API.
//!
//! The crate is organised so the router can be constructed and tested
//! without binding a socket: `main` only wires configuration, logging,
//! and the listener.

// Application crates have no need for `unsafe`; an exception requires an ADR.
#![forbid(unsafe_code)]

pub mod ai;
pub mod albums;
pub mod allowance;
pub mod app;
pub mod ask;
pub mod auth;
pub mod backup;
pub mod bootstrap;
pub mod config;
pub mod db;
pub mod devices;
pub mod error;
pub mod front;
pub mod hashing;
pub mod health;
pub mod indexing;
pub mod items;
pub mod library;
pub mod members;
pub mod objects;
pub mod observability;
pub mod ocr;
pub mod passkeys;
pub mod pdf;
pub mod photometa;
pub mod ratelimit;
pub mod recovery;
pub mod requests;
pub mod scanjob;
pub mod security;
pub mod server_backup;
pub mod shares;
pub mod thumbnails;
pub mod transfers;
pub mod tv;
pub mod uploads;
pub mod versions;
pub mod view;
pub mod webdav;

/// Name reported by the API in logs and startup output.
pub const SERVICE_NAME: &str = "homecloud-api";
