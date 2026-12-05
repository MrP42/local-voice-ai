//! Reiner, geräteübergreifender Stand-Vertrag `lva.stand/2` (lva#1139).
mod apply;
mod migrate;
mod model;
mod text;
pub use apply::{reduce, StandLog};
pub use migrate::{decode_v1, migrate, migration_steps, open_stand};
pub use model::*;
#[cfg(test)]
mod tests;
