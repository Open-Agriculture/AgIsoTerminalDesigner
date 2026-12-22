//! Tests of the whole conversion, by subject.

mod containment;
mod contexts;
mod fonts;
mod macros;
mod objects;
mod pictures;
mod reports;

use super::scale_pool;
use crate::{
    pool_validation::ValidationSeverity,
    terminal::{
        report::{AdaptationChange, AdaptedPool, DesignStage, TerminalDiagnostic},
        ReferenceDesign, TerminalProfile,
    },
};
use ag_iso_stack::object_pool::{
    object::Object,
    object_attributes::{FontSize, NonProportionalFontSize, ObjectRef, Point},
    vt_version::VtVersion,
    NullableObjectId, ObjectId, ObjectPool,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// A default object of a type, with an ID and some fields set.
macro_rules! object {
    ($variant:ident $id:expr $(, $field:ident: $value:expr)* $(,)?) => {{
        let object = crate::default_object(ag_iso_stack::object_pool::ObjectType::$variant);
        let ag_iso_stack::object_pool::object::Object::$variant(mut object) = object else {
            unreachable!()
        };
        object.id = $crate::terminal::scaling::tests::id($id);
        $(object.$field = $value;)*
        ag_iso_stack::object_pool::object::Object::$variant(object)
    }};
}
/// The converted object with an ID, as its concrete type.
macro_rules! converted {
    ($adapted:expr, $variant:ident $id:expr) => {
        match $adapted
            .pool
            .object_by_id($crate::terminal::scaling::tests::id($id))
        {
            Some(ag_iso_stack::object_pool::object::Object::$variant(object)) => object,
            other => panic!("unexpected object {other:?}"),
        }
    };
}
use {converted, object};

fn id(id: u16) -> ObjectId {
    ObjectId::new(id).unwrap()
}

fn null_or(id: u16) -> NullableObjectId {
    NullableObjectId::new(id)
}

/// Positioned children: `(id, x, y)`.
fn children(children: &[(u16, i16, i16)]) -> Vec<ObjectRef> {
    children
        .iter()
        .map(|(child, x, y)| ObjectRef {
            id: id(*child),
            offset: Point { x: *x, y: *y },
        })
        .collect()
}

fn offsets(children: &[ObjectRef]) -> Vec<(i16, i16)> {
    children
        .iter()
        .map(|child| (child.offset.x, child.offset.y))
        .collect()
}

fn fixed(size: NonProportionalFontSize) -> FontSize {
    FontSize::NonProportional(size)
}

/// A 480 pixel VT4 design with 60×60 designators, unless changed.
struct Design {
    pool: ObjectPool,
    names: BTreeMap<u16, String>,
    allowed: BTreeMap<u16, Vec<u16>>,
    mask_size: u16,
    designator: (u16, u16),
    version: VtVersion,
}

impl Design {
    fn new(objects: impl IntoIterator<Item = Object>) -> Self {
        let mut pool = ObjectPool::new();
        for object in objects {
            pool.add(object);
        }
        Self {
            pool,
            names: BTreeMap::new(),
            allowed: BTreeMap::new(),
            mask_size: 480,
            designator: (60, 60),
            version: VtVersion::Version4,
        }
    }

    /// Convert the design, checking what holds for every conversion.
    fn scale(&self, profile: &TerminalProfile) -> AdaptedPool {
        let design = ReferenceDesign {
            pool: &self.pool,
            names: &self.names,
            allowed_references: &self.allowed,
            mask_size: self.mask_size,
            soft_key_size: self.designator,
            vt_version: self.version,
        };
        let adapted = scale_pool(&design, profile);
        let again = scale_pool(&design, profile);
        assert_eq!(adapted.pool, again.pool);
        assert_eq!(adapted.changes, again.changes);
        assert_eq!(adapted.diagnostics, again.diagnostics);
        assert_eq!(adapted.pool.size(), self.pool.size());
        for (before, after) in self.pool.objects().iter().zip(adapted.pool.objects()) {
            assert_eq!(before.id(), after.id());
            assert_eq!(before.object_type(), after.object_type());
            assert_eq!(before.referenced_objects(), after.referenced_objects());
            assert_eq!(
                before != after,
                adapted
                    .changes
                    .iter()
                    .any(|change| change.object.id == before.id().value()),
                "object {} must change exactly when a change is listed",
                before.id().value()
            );
        }
        for change in &adapted.changes {
            assert_ne!(change.original, change.adapted, "{}", change.property);
            assert!(!change.reason.is_empty());
        }
        assert!(adapted
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.stage == DesignStage::Adapted));
        adapted
    }
}

/// A terminal with every fixed font size.
fn terminal(vt_version: u8, mask_size: u16, designator: (u16, u16)) -> TerminalProfile {
    TerminalProfile {
        name: "Test".into(),
        vt_version,
        mask_size,
        designator_width: designator.0,
        designator_height: designator.1,
        touchscreen: None,
        font_sizes: None,
    }
}

/// A 200 pixel mask: everything on masks scales by 5/12.
fn small() -> TerminalProfile {
    terminal(4, 200, (60, 60))
}

fn change<'a>(adapted: &'a AdaptedPool, id: u16, property: &str) -> &'a AdaptationChange {
    adapted
        .changes
        .iter()
        .find(|change| change.object.id == id && change.property == property)
        .unwrap_or_else(|| panic!("no change of {property} on {id}: {:#?}", adapted.changes))
}

/// Codes with the IDs of the objects they name, in order.
fn codes(adapted: &AdaptedPool) -> Vec<(&str, Vec<u16>)> {
    adapted
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.code.as_str(),
                diagnostic.objects.iter().map(|object| object.id).collect(),
            )
        })
        .collect()
}

fn only(adapted: &AdaptedPool) -> &TerminalDiagnostic {
    let [diagnostic] = adapted.diagnostics.as_slice() else {
        panic!("expected one diagnostic: {:#?}", adapted.diagnostics)
    };
    diagnostic
}

fn blocked(adapted: &AdaptedPool) -> bool {
    adapted
        .diagnostics
        .iter()
        .any(TerminalDiagnostic::blocks_export)
}

fn needs(mask: impl Into<Value>, designator: impl Into<Value>) -> Value {
    json!({ "mask": mask.into(), "designator": designator.into() })
}

fn assert_conflict(diagnostic: &TerminalDiagnostic, objects: &[u16]) {
    assert_eq!(diagnostic.code, "TERMINAL_SHARED_SCALE_CONFLICT");
    assert_eq!(diagnostic.severity, ValidationSeverity::Error);
    assert!(diagnostic.guidance.contains("Duplicate"));
    let named: Vec<_> = diagnostic.objects.iter().map(|object| object.id).collect();
    assert_eq!(named, objects);
}
