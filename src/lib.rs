//! Decisions that must be right every time: what counts as a password or key, whether a request
//! was meant to last, which notes to trust, and which of them to bring up.

pub mod engine;
pub mod redact;
pub mod text;
pub mod wording;

pub use redact::redact;
