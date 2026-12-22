//! Real-terminal compatibility: profiles, evaluation, and adapted pools.
//!
//! The project's own dimensions and VT version are the *reference design*. A
//! [`TerminalProfile`] describes one physical terminal. [`evaluate`] works on
//! an isolated copy of the materialized pool: it scales the design to the
//! terminal (ISO 11783-6 §4.6.16 makes this the Working Set's job), replaces
//! presentation the terminal's VT version cannot show, and reports everything
//! that still needs attention. The reference design is never modified, and
//! object IDs never change.
//!
//! The editor and the `aitd` CLI use the same functions, and previews and
//! exports use the same adapted pool.

pub(crate) mod downgrade;
mod evaluate;
mod font_mode;
pub mod profile;
pub mod report;
pub(crate) mod scaling;
pub(crate) mod text_fit;
mod undefined_values;

pub use evaluate::{evaluate, evaluate_original_versions, TerminalEvaluation};
pub use profile::{
    builtin_terminals, TerminalEntry, TerminalProfile, TerminalSettings, COMMON_MASK_SIZES,
};
pub use report::{
    AdaptationChange, AdaptedPool, ChangeKind, DesignStage, DiagnosticCategory, Exactness,
    IdMapping, ObjectIdentity, Ratio, ScaleFactors, TerminalDiagnostic, TerminalReport,
};

use ag_iso_stack::object_pool::{vt_version::VtVersion, ObjectPool};
use std::collections::BTreeMap;

/// The authoritative design an evaluation starts from: a materialized pool
/// (component instances included) with its reference dimensions.
#[derive(Clone, Copy)]
pub struct ReferenceDesign<'a> {
    pub pool: &'a ObjectPool,
    /// Display names by object ID, including component-generated objects.
    pub names: &'a BTreeMap<u16, String>,
    /// Editor-only Object Pointer target lists: objects the ECU may point to
    /// at runtime. They count as usages in the pointer's scaling context.
    pub allowed_references: &'a BTreeMap<u16, Vec<u16>>,
    pub mask_size: u16,
    pub soft_key_size: (u16, u16),
    pub vt_version: VtVersion,
}

impl ReferenceDesign<'_> {
    pub fn identity(&self, id: u16) -> ObjectIdentity {
        ObjectIdentity {
            id,
            name: self.names.get(&id).cloned(),
        }
    }
}
