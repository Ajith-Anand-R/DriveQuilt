//! Verbatim pure engine modules extracted from MIT-licensed `RustyFiles` (`crates/rf-core`
//! @ `03ba0a3b34fe286dcbbce846059f08ed0445d697`).

pub mod addrcmd;
pub mod entry;
pub mod format;
pub mod freedesktop_trash;
// pub mod legacynames; // Excluded: requires chardetng
pub mod namefilter;
pub mod openrules;
pub mod recycle_bin;
pub mod rename;
pub mod sort;
pub mod sortkeys;
pub mod syncstate;
pub mod tr;
pub mod transfer;
pub mod treemap;

pub use entry::{Entry, EntryKind, attrs};
pub use sort::natural_cmp;
