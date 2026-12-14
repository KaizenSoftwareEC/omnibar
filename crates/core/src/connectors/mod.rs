//! Local tool connectors (`ProviderKind::Local`): pure parsers for
//! credentials exported by AI coding tools installed on the user's machine.
//! Subprocess execution and vault writes live in `crates/service`.

pub mod opencode;
