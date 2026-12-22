//! Replacement of presentation that older VT versions cannot show.
//!
//! VT4 introduced vertical justification, hyphen wrapping, decorative button
//! options, number truncation and Unicode strings. For VT2 and VT3 each is
//! replaced when the result is the same or acceptably close. Otherwise the
//! property stays as designed, a diagnostic says why, and the export is
//! blocked. Object IDs, object order, functions, events and Macro commands
//! are never removed.

mod options;
mod strings;
mod underlay;
mod vertical;

use super::{
    report::{
        AdaptationChange, AdaptedPool, ChangeKind, DesignStage, DiagnosticCategory, Exactness,
        TerminalDiagnostic,
    },
    text_fit::object_name,
    ReferenceDesign, TerminalProfile,
};
use crate::pool_validation::ValidationSeverity;
use ag_iso_stack::object_pool::{
    object::Object, object_attributes::ObjectRef, vt_version::VtVersion, ObjectPool,
};
use serde_json::Value;
use std::collections::BTreeMap;

/// Replace presentation the terminal's VT version cannot show in the scaled
/// pool. Anything that would change behaviour is left for validation to
/// report as an error.
pub(crate) fn apply_downgrades(
    adapted: &mut AdaptedPool,
    design: &ReferenceDesign<'_>,
    profile: &TerminalProfile,
) {
    if profile.vt_version() >= VtVersion::Version4 {
        return;
    }
    let mut downgrade = Downgrade {
        adapted,
        design,
        profile,
        notes: BTreeMap::new(),
    };
    strings::replace_wide_strings(&mut downgrade);
    // Wrapping decides how many lines a text has, and a button's background
    // decides what lies behind a text, so both come before alignment.
    options::replace_hyphen_wrapping(&mut downgrade);
    options::replace_truncation(&mut downgrade);
    options::replace_button_options(&mut downgrade);
    vertical::replace_vertical_alignment(&mut downgrade);
    downgrade.report_replacements();
}

/// The pool being changed and what has been replaced so far.
struct Downgrade<'a> {
    adapted: &'a mut AdaptedPool,
    design: &'a ReferenceDesign<'a>,
    profile: &'a TerminalProfile,
    /// Replacements per object, reported together in one diagnostic.
    notes: BTreeMap<u16, Vec<(Exactness, String)>>,
}

/// A changed value, before it is attributed to an object.
struct Change {
    property: String,
    original: Value,
    adapted: Value,
    kind: ChangeKind,
}

impl Change {
    fn new(property: &str, original: impl Into<Value>, adapted: impl Into<Value>) -> Self {
        Self {
            property: property.to_owned(),
            original: original.into(),
            adapted: adapted.into(),
            kind: ChangeKind::Presentation,
        }
    }

    /// An operand of the Macro command at `position`.
    fn operand(
        position: usize,
        operand: &str,
        original: impl Into<Value>,
        adapted: impl Into<Value>,
    ) -> Self {
        Self {
            kind: ChangeKind::Macro,
            ..Self::new(
                &format!("commands[{position}].{operand}"),
                original,
                adapted,
            )
        }
    }
}

impl Downgrade<'_> {
    fn record(&mut self, id: u16, change: Change, exactness: Exactness, reason: &str) {
        self.adapted.changes.push(AdaptationChange {
            object: self.design.identity(id),
            property: change.property,
            original: change.original,
            adapted: change.adapted,
            kind: change.kind,
            exactness,
            reason: reason.to_owned(),
        });
    }

    /// Describe a replacement for the object's diagnostic.
    fn note(&mut self, id: u16, exactness: Exactness, text: impl Into<String>) {
        self.notes
            .entry(id)
            .or_default()
            .push((exactness, text.into()));
    }

    /// Report a property that stays as designed and blocks the export.
    fn refuse(&mut self, id: u16, message: String, guidance: &str) {
        self.adapted.diagnostics.push(
            TerminalDiagnostic::new(
                "TERMINAL_DOWNGRADE_REFUSED",
                ValidationSeverity::Error,
                DiagnosticCategory::Adaptation,
                DesignStage::Adapted,
                message,
            )
            .object(self.design.identity(id))
            .guidance(guidance),
        );
    }

    /// One diagnostic per object with replacements, in pool order.
    fn report_replacements(mut self) {
        let mut diagnostics = Vec::new();
        for object in self.adapted.pool.objects() {
            let id = object.id().value();
            let Some(notes) = self.notes.remove(&id) else {
                continue;
            };
            let exact = notes.iter().all(|(e, _)| *e == Exactness::Exact);
            let (code, severity, guidance) = if exact {
                (
                    "TERMINAL_PRESENTATION_REPLACED",
                    ValidationSeverity::Info,
                    "",
                )
            } else {
                (
                    "TERMINAL_PRESENTATION_APPROXIMATED",
                    ValidationSeverity::Warning,
                    "Check the result in the adapted preview. To control it yourself, turn the \
                     option off in the reference design.",
                )
            };
            let message: Vec<_> = notes.into_iter().map(|(_, text)| text).collect();
            diagnostics.push(
                TerminalDiagnostic::new(
                    code,
                    severity,
                    DiagnosticCategory::Adaptation,
                    DesignStage::Adapted,
                    message.join("; "),
                )
                .object(self.design.identity(id))
                .guidance(guidance),
            );
        }
        self.adapted.diagnostics.extend(diagnostics);
    }

    fn name(&self, kind: &str, id: u16) -> String {
        object_name(kind, id, self.design)
    }

    /// `VT3`, for messages.
    fn terminal_version(&self) -> String {
        format!("VT{}", u8::from(self.profile.vt_version()))
    }

    /// Replace whole Macro commands, addressed by the Macro's position in the
    /// pool and the command's position in the Macro.
    fn rewrite_commands(&mut self, edits: BTreeMap<(usize, usize), Vec<u8>>) {
        let mut by_macro: BTreeMap<usize, BTreeMap<usize, Vec<u8>>> = BTreeMap::new();
        for ((object_index, position), bytes) in edits {
            by_macro
                .entry(object_index)
                .or_default()
                .insert(position, bytes);
        }
        for (object_index, mut edits) in by_macro {
            let Some(Object::Macro(object)) = self.adapted.pool.objects_mut().get_mut(object_index)
            else {
                continue;
            };
            let Ok(ranges) = crate::vt_macro_commands::macro_command_ranges(
                &object.commands,
                VtVersion::Version6,
            ) else {
                continue;
            };
            object.commands = ranges
                .into_iter()
                .enumerate()
                .flat_map(|(position, range)| {
                    edits
                        .remove(&position)
                        .unwrap_or_else(|| object.commands[range].to_vec())
                })
                .collect();
        }
    }
}

/// The positioned children of an object, for moving them.
fn object_refs_mut(pool: &mut ObjectPool, object_index: usize) -> Option<&mut Vec<ObjectRef>> {
    Some(match pool.objects_mut().get_mut(object_index)? {
        Object::WorkingSet(o) => &mut o.object_refs,
        Object::DataMask(o) => &mut o.object_refs,
        Object::AlarmMask(o) => &mut o.object_refs,
        Object::Container(o) => &mut o.object_refs,
        Object::Key(o) => &mut o.object_refs,
        Object::Button(o) => &mut o.object_refs,
        Object::AuxiliaryFunctionType1(o) => &mut o.object_refs,
        Object::AuxiliaryInputType1(o) => &mut o.object_refs,
        Object::AuxiliaryFunctionType2(o) => &mut o.object_refs,
        Object::AuxiliaryInputType2(o) => &mut o.object_refs,
        Object::WindowMask(o) => &mut o.object_refs,
        Object::Animation(o) => &mut o.object_refs,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
