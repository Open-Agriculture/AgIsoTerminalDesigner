//! Scaling of geometry, fonts and macro operands to a terminal.
//!
//! Masks and designators scale differently, so every object is first assigned
//! the coordinate systems it is drawn in ([`contexts`]). It is then converted
//! for each of them. An object has one stored form, so forms that differ are
//! reported as a conflict instead of allocating a second object.

mod contexts;
mod fonts;
mod form;
mod macros;
mod objects;
#[cfg(test)]
mod tests;

use super::{
    report::{
        AdaptedPool, DesignStage, DiagnosticCategory, ObjectIdentity, Ratio, ScaleFactors,
        TerminalDiagnostic,
    },
    ReferenceDesign, TerminalProfile,
};
use crate::pool_validation::ValidationSeverity;
use ag_iso_stack::object_pool::{
    object::{Button, Object},
    object_attributes::NonProportionalFontSize,
    vt_version::VtVersion,
};
use contexts::Contexts;
use form::{Differences, Form};

/// A coordinate system with its own scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Data, Alarm and Window Masks.
    Mask,
    /// Keys, the Working Set and auxiliary objects.
    Designator,
}

impl Kind {
    const ALL: [Self; 2] = [Self::Mask, Self::Designator];

    fn index(self) -> usize {
        self as usize
    }

    fn other(self) -> Self {
        match self {
            Self::Mask => Self::Designator,
            Self::Designator => Self::Mask,
        }
    }
}

/// Independent horizontal and vertical scale factors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Axes {
    x: Ratio,
    y: Ratio,
}

impl Axes {
    /// The factor for anything that must keep its proportions.
    fn min(self) -> Ratio {
        self.x.min(self.y)
    }

    fn is_one(self) -> bool {
        self.x.is_one() && self.y.is_one()
    }
}

/// Maps positions along one axis of a box to its scaled box.
#[derive(Debug, Clone, Copy)]
struct Axis {
    ratio: Ratio,
    /// Reference and scaled length, when the scaled length is rounded.
    lengths: Option<(u16, u16)>,
}

impl Axis {
    fn unbounded(ratio: Ratio) -> Self {
        Self {
            ratio,
            lengths: None,
        }
    }

    fn within(ratio: Ratio, length: u16) -> Self {
        Self {
            ratio,
            lengths: u16::try_from(ratio.size(length.into()))
                .ok()
                .map(|scaled| (length, scaled)),
        }
    }

    /// Truncates toward zero. A position inside the reference box also stays
    /// inside the scaled box: rounding the box down could otherwise push a
    /// one-pixel line at its far edge outside it.
    fn position(self, value: i64) -> i64 {
        let scaled = self.ratio.position(value);
        match self.lengths {
            Some((from, to)) if to > 0 && (0..i64::from(from)).contains(&value) => {
                scaled.min(i64::from(to) - 1)
            }
            _ => scaled,
        }
    }
}

/// A scaled dimension as it is stored: one that does not fit its field keeps
/// the reference value (and is reported where it is converted).
fn scaled_length(ratio: Ratio, length: u16) -> u16 {
    u16::try_from(ratio.size(length.into())).unwrap_or(length)
}

/// What stays the same while one design is converted for one terminal.
struct Conversion<'a> {
    design: &'a ReferenceDesign<'a>,
    version: VtVersion,
    /// Scale per [`Kind`].
    roots: [Axes; 2],
    /// Why values change, per [`Kind`].
    reasons: [String; 2],
    fonts: Vec<NonProportionalFontSize>,
}

impl<'a> Conversion<'a> {
    fn new(design: &'a ReferenceDesign<'a>, profile: &TerminalProfile) -> Self {
        let factors = ScaleFactors::new((design.mask_size, design.soft_key_size), profile);
        let (width, height) = design.soft_key_size;
        Self {
            design,
            version: profile.vt_version(),
            roots: [
                Axes {
                    x: factors.mask,
                    y: factors.mask,
                },
                Axes {
                    x: factors.designator_x,
                    y: factors.designator_y,
                },
            ],
            reasons: [
                format!(
                    "Scaled with the data mask (from {} to {} pixels)",
                    design.mask_size, profile.mask_size
                ),
                format!(
                    "Scaled with the designator (from {width}×{height} to {}×{} pixels)",
                    profile.designator_width, profile.designator_height
                ),
            ],
            fonts: profile.usable_font_sizes(),
        }
    }

    fn objects(&self) -> &'a [Object] {
        self.design.pool.objects()
    }

    fn identity(&self, index: usize) -> ObjectIdentity {
        self.design.identity(self.objects()[index].id().value())
    }

    /// The scale of an object's contents, given the object's own scale. Only
    /// a Button differs: its border keeps its width, so its face scales by
    /// another factor than its outer rectangle.
    fn content_scale(&self, object: &Object, own: Axes) -> Axes {
        match object {
            Object::Button(button) => self.face_scale(button, own),
            _ => own,
        }
    }

    fn face_scale(&self, button: &Button, own: Axes) -> Axes {
        // Both borders of an axis, in whole pixels.
        let borders =
            |version| 2 * i64::from(crate::button_geometry::face_inset(button, version) as u16);
        let (reference, target) = (borders(self.design.vt_version), borders(self.version));
        let axis = |outer: u16, ratio: Ratio| {
            let face = i64::from(outer) - reference;
            let scaled = i64::from(scaled_length(ratio, outer)) - target;
            match u32::try_from(face) {
                Ok(face) if face > 0 => Ratio::new(u32::try_from(scaled).unwrap_or(0), face),
                // Nothing fits in the reference face, so there is no factor.
                _ => ratio,
            }
        };
        Axes {
            x: axis(button.width, own.x),
            y: axis(button.height, own.y),
        }
    }
}

/// The scale of one object in one coordinate system.
#[derive(Clone, Copy)]
struct ObjectScale<'a> {
    conversion: &'a Conversion<'a>,
    kind: Kind,
    own: Axes,
}

impl ObjectScale<'_> {
    /// Fonts and line widths use the coordinate system's scale. The scale of
    /// a Button's contents would only make shared attributes conflict.
    fn root(&self) -> Axes {
        self.conversion.roots[self.kind.index()]
    }

    fn root_reason(&self) -> &str {
        &self.conversion.reasons[self.kind.index()]
    }

    fn reason(&self, scale: Axes) -> &str {
        if scale == self.root() {
            self.root_reason()
        } else {
            "Scaled with the content area of its button"
        }
    }

    /// How positions inside `object` move: its children, polygon points or
    /// graphics cursor.
    fn interior(&self, object: &Object) -> [Axis; 2] {
        let scale = self.conversion.content_scale(object, self.own);
        let lengths = match object {
            Object::Container(o) => Some((o.width, o.height)),
            Object::Animation(o) => Some((o.width, o.height)),
            Object::OutputPolygon(o) => Some((o.width, o.height)),
            Object::GraphicsContext(o) => Some((o.canvas_width, o.canvas_height)),
            // Masks, designators and Button faces scale to an exact length.
            _ => None,
        };
        match lengths {
            Some((width, height)) => [Axis::within(scale.x, width), Axis::within(scale.y, height)],
            None => [Axis::unbounded(scale.x), Axis::unbounded(scale.y)],
        }
    }
}

/// Scale an isolated copy of the design to the terminal's dimensions.
pub(crate) fn scale_pool(design: &ReferenceDesign<'_>, profile: &TerminalProfile) -> AdaptedPool {
    let conversion = Conversion::new(design, profile);
    let contexts = Contexts::solve(&conversion);
    let mut pool = design.pool.clone();
    let mut result = Form::default();
    for (index, object) in pool.objects_mut().iter_mut().enumerate() {
        if let Object::Macro(object) = object {
            result.append(macros::scale(
                &conversion,
                &contexts,
                index,
                &mut object.commands,
            ));
            continue;
        }
        let identity = conversion.identity(index);
        let pictures = contexts.pictures(&conversion, index);
        let (mut form, differences) = in_each_kind(object, contexts.scales(&conversion, index), {
            |object, scale| objects::scale(object, scale, &identity, &pictures)
        });
        contexts.drop_findings_about_unused_text(index, &mut form);
        result.append(form);
        if let Some(differences) = differences {
            result.diagnostics.push(shared_scale_conflict(
                &conversion,
                &contexts,
                None,
                index,
                differences,
            ));
        }
    }
    result
        .diagnostics
        .extend(unplaced_objects(&conversion, &contexts));
    AdaptedPool {
        pool,
        changes: result.changes,
        diagnostics: result.diagnostics,
    }
}

/// Objects that a macro can show in another object, as pairs of owner and
/// target ID.
pub(super) fn shown_by_macros(pool: &ag_iso_stack::object_pool::ObjectPool) -> Vec<(u16, u16)> {
    pool.objects()
        .iter()
        .filter_map(|object| match object {
            Object::Macro(object) => Some(&object.commands),
            _ => None,
        })
        .flat_map(|commands| macros::references(commands, pool))
        .filter(|(_, reference)| reference.role == contexts::Role::Content)
        .map(|(owner, reference)| (owner, reference.target))
        .collect()
}

/// Convert `value` for every coordinate system it is used in. When the results
/// differ, the mask's is kept so previews still work, and the differences are
/// returned.
fn in_each_kind<T: Clone>(
    value: &mut T,
    scales: [Option<ObjectScale<'_>>; 2],
    convert: impl Fn(&mut T, &ObjectScale<'_>) -> Form,
) -> (Form, Option<Differences>) {
    match scales {
        [None, None] => (Form::default(), None),
        [Some(scale), None] | [None, Some(scale)] => (convert(value, &scale), None),
        [Some(mask), Some(designator)] => {
            let designator = convert(&mut value.clone(), &designator);
            let mut mask = convert(value, &mask);
            let differences = mask.differences(&designator);
            if differences.is_empty() {
                mask.merge_equal(designator);
                (mask, None)
            } else {
                (mask, Some(differences))
            }
        }
    }
}

/// `shared` (an index) needs one value on masks and another in designators.
/// `source` is the macro that changes it, if the values are macro operands.
fn shared_scale_conflict(
    conversion: &Conversion<'_>,
    contexts: &Contexts,
    source: Option<usize>,
    shared: usize,
    differences: Differences,
) -> TerminalDiagnostic {
    let users = Kind::ALL.map(|kind| {
        contexts
            .representative_user(conversion, shared, kind)
            .map(|index| conversion.identity(index))
    });
    let [mask_user, designator_user] = users.each_ref().map(|user| {
        user.as_ref()
            .map_or_else(String::new, |user| format!(" by {}", label(user)))
    });
    let shared_identity = conversion.identity(shared);
    let subject = match source {
        Some(_) => format!(
            "The macro changes {}, which is used",
            label(&shared_identity)
        ),
        None => "Used".into(),
    };
    let mut diagnostic = adaptation(
        "TERMINAL_SHARED_SCALE_CONFLICT",
        ValidationSeverity::Error,
        format!(
            "{subject} on masks{mask_user} and in designators{designator_user}, \
             which need different values for {}",
            differences.summary()
        ),
    )
    .guidance(match source {
        Some(_) => {
            "Duplicate the changed object in the reference design, use one copy on masks and the \
             other in keys and designators, and let the macro change both."
        }
        None => {
            "Duplicate the object in the reference design; use one copy on masks and the other in \
             keys and designators."
        }
    });
    diagnostic.objects = source
        .map(|index| conversion.identity(index))
        .into_iter()
        .chain([shared_identity])
        .chain(users.into_iter().flatten())
        .collect();
    diagnostic.measurements = differences.into_measurements();
    diagnostic
}

fn unplaced_objects(
    conversion: &Conversion<'_>,
    contexts: &Contexts,
) -> Option<TerminalDiagnostic> {
    let count = contexts.unplaced().len();
    if count == 0 || conversion.roots.iter().all(|root| root.is_one()) {
        return None;
    }
    let objects = if count == 1 {
        "1 object is"
    } else {
        &format!("{count} objects are")
    };
    let mut diagnostic = adaptation(
        "TERMINAL_UNPLACED_ASSUMED_MASK",
        ValidationSeverity::Info,
        format!(
            "{objects} not placed on a mask or in a designator; {}",
            match (conversion.roots[Kind::Mask.index()].is_one(), count) {
                (true, 1) => "it keeps its size, like the data mask",
                (true, _) => "they keep their size, like the data mask",
                (false, 1) => "it is scaled with the data mask",
                (false, _) => "they are scaled with the data mask",
            }
        ),
    )
    .guidance(
        "If the ECU shows one of them in a key or designator, list it as an allowed target of the \
         Object Pointer that shows it.",
    );
    diagnostic.objects = contexts
        .unplaced()
        .iter()
        .map(|index| conversion.identity(*index))
        .collect();
    diagnostic.objects.sort();
    Some(diagnostic)
}

fn adaptation(
    code: &str,
    severity: ValidationSeverity,
    message: impl Into<String>,
) -> TerminalDiagnostic {
    TerminalDiagnostic::new(
        code,
        severity,
        DiagnosticCategory::Adaptation,
        DesignStage::Adapted,
        message,
    )
}

fn label(object: &ObjectIdentity) -> String {
    match &object.name {
        Some(name) => format!("‘{name}’"),
        None => format!("object {}", object.id),
    }
}
