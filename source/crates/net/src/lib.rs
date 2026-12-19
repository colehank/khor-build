//! Connection substrate (docs/NET.md): who this machine is, and which
//! road its connections are on. Relay tiers and pairing land here as
//! they are built.

mod atomic;
pub mod carry;
pub mod configuration;
pub mod endpoint;
pub mod identity;
pub mod path;
pub mod root;
pub mod trust;
