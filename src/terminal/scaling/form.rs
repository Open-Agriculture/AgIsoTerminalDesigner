//! The changes that convert one object, or one Macro command, for one
//! coordinate system.

use super::adaptation;
use crate::{
    pool_validation::ValidationSeverity,
    terminal::report::{
        property_text, AdaptationChange, ChangeKind, Exactness, ObjectIdentity, TerminalDiagnostic,
    },
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
};

#[derive(Debug, Default)]
pub(super) struct Form {
    pub(super) changes: Vec<AdaptationChange>,
    pub(super) diagnostics: Vec<TerminalDiagnostic>,
}

impl Form {
    pub(super) fn append(&mut self, mut other: Self) {
        self.changes.append(&mut other.changes);
        self.diagnostics.append(&mut other.diagnostics);
    }

    /// Properties for which two forms of the same original differ.
    pub(super) fn differences(&self, designator: &Self) -> Differences {
        let by_property = |form: &Self| -> BTreeMap<String, (Value, Value)> {
            form.changes
                .iter()
                .map(|change| {
                    (
                        change.property.clone(),
                        (change.original.clone(), change.adapted.clone()),
                    )
                })
                .collect()
        };
        let (mask, designator) = (by_property(self), by_property(designator));
        let properties: BTreeSet<_> = mask.keys().chain(designator.keys()).collect();
        // A property only one form changes keeps its original value in the
        // other.
        let value = |form: &BTreeMap<String, (Value, Value)>,
                     other: &BTreeMap<String, (Value, Value)>,
                     property: &String| {
            form.get(property)
                .map(|(_, adapted)| adapted)
                .or_else(|| other.get(property).map(|(original, _)| original))
                .cloned()
                .unwrap_or_default()
        };
        Differences(
            properties
                .into_iter()
                .filter_map(|property| {
                    let on_mask = value(&mask, &designator, property);
                    let in_designator = value(&designator, &mask, property);
                    (on_mask != in_designator).then(|| {
                        (
                            property.clone(),
                            json!({ "mask": on_mask, "designator": in_designator }),
                        )
                    })
                })
                .collect(),
        )
    }

    /// Take over what an equal form for the other coordinate system adds: an
    /// approximation there is an approximation of the shared result.
    pub(super) fn merge_equal(&mut self, other: Self) {
        for (change, other) in self.changes.iter_mut().zip(other.changes) {
            if other.exactness == Exactness::Approximate && change.exactness == Exactness::Exact {
                *change = other;
            }
        }
        // One finding per property is enough, whichever scale caused it.
        for diagnostic in other.diagnostics {
            let known = self.diagnostics.iter().any(|known| {
                known.code == diagnostic.code
                    && known.measurements.get("property") == diagnostic.measurements.get("property")
            });
            if !known {
                self.diagnostics.push(diagnostic);
            }
        }
    }
}

/// Values a shared object needs per coordinate system, by property.
#[derive(Debug)]
pub(super) struct Differences(BTreeMap<String, Value>);

impl Differences {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Up to three property names; the values are in the measurements.
    pub(super) fn summary(&self) -> String {
        const SHOWN: usize = 3;
        let names: Vec<_> = self
            .0
            .keys()
            .take(SHOWN)
            .map(|property| property_text(property, |_| None))
            .collect();
        match self.0.len().saturating_sub(SHOWN) {
            0 => names.join(", "),
            more => format!("{} and {more} more", names.join(", ")),
        }
    }

    pub(super) fn into_measurements(self) -> BTreeMap<String, Value> {
        self.0
    }
}

/// Collects a [`Form`] while an object or command is converted in place.
pub(super) struct Recorder {
    /// The changed object, followed by the object a macro changes.
    pub(super) subjects: Vec<ObjectIdentity>,
    /// `commands[2].` for macro operands.
    prefix: String,
    kind: ChangeKind,
    form: Form,
}

impl Recorder {
    pub(super) fn object(identity: &ObjectIdentity) -> Self {
        Self {
            subjects: vec![identity.clone()],
            prefix: String::new(),
            kind: ChangeKind::Geometry,
            form: Form::default(),
        }
    }

    pub(super) fn command(
        source: &ObjectIdentity,
        target: &ObjectIdentity,
        command: usize,
    ) -> Self {
        Self {
            subjects: vec![source.clone(), target.clone()],
            prefix: format!("commands[{command}]."),
            kind: ChangeKind::Macro,
            form: Form::default(),
        }
    }

    pub(super) fn finish(self) -> Form {
        self.form
    }

    pub(super) fn property(&self, name: &str) -> String {
        format!("{}{name}", self.prefix)
    }

    pub(super) fn report(&mut self, mut diagnostic: TerminalDiagnostic) {
        let mut objects = self.subjects.clone();
        objects.append(&mut diagnostic.objects);
        diagnostic.objects = objects;
        self.form.diagnostics.push(diagnostic);
    }

    /// Record a change of any type. Macro operands are always
    /// [`ChangeKind::Macro`], whatever `kind` says.
    pub(super) fn change(
        &mut self,
        property: &str,
        original: impl Into<Value>,
        adapted: impl Into<Value>,
        kind: ChangeKind,
        exactness: Exactness,
        reason: &str,
    ) {
        self.form.changes.push(AdaptationChange {
            object: self.subjects[0].clone(),
            property: self.property(property),
            original: original.into(),
            adapted: adapted.into(),
            kind: match self.kind {
                ChangeKind::Macro => ChangeKind::Macro,
                _ => kind,
            },
            exactness,
            reason: reason.to_owned(),
        });
    }

    /// Record a scaled number and return the value to store: the scaled one,
    /// or the original when the scaled one does not fit the field.
    pub(super) fn number(
        &mut self,
        property: &str,
        original: i64,
        scaled: i64,
        range: RangeInclusive<i64>,
        exactness: Exactness,
        reason: &str,
    ) -> i64 {
        if original == scaled {
            return original;
        }
        if !range.contains(&scaled) {
            self.out_of_range(property, original, scaled, range);
            return original;
        }
        self.change(
            property,
            original,
            scaled,
            ChangeKind::Geometry,
            exactness,
            reason,
        );
        scaled
    }

    pub(super) fn out_of_range(
        &mut self,
        property: &str,
        original: i64,
        scaled: i64,
        range: RangeInclusive<i64>,
    ) {
        let property = self.property(property);
        let (minimum, maximum) = range.into_inner();
        self.report(
            adaptation(
                "TERMINAL_GEOMETRY_OUT_OF_RANGE",
                ValidationSeverity::Error,
                format!(
                    "{property} would become {scaled}, which is outside {minimum} to {maximum}; \
                     {original} is kept"
                ),
            )
            .measure("property", property)
            .measure("original", original)
            .measure("value", scaled)
            .measure("minimum", minimum)
            .measure("maximum", maximum)
            .guidance(
                "Use a smaller value in the reference design, or drop this terminal as a target.",
            ),
        );
    }
}
