//! Machine-readable results of adapting a design to one terminal.

use super::TerminalProfile;
use crate::pool_validation::ValidationSeverity;
use ag_iso_stack::object_pool::ObjectPool;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Format version of [`TerminalReport`]'s JSON form.
pub const REPORT_VERSION: u32 = 1;

/// An exact scale factor. All geometry uses integer arithmetic so repeated
/// exports are identical on every platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Ratio {
    pub numerator: u32,
    pub denominator: u32,
}

impl Ratio {
    pub const ONE: Self = Self {
        numerator: 1,
        denominator: 1,
    };

    /// `target / reference` in lowest terms. A zero reference has no
    /// meaningful scale and leaves values unchanged.
    pub fn new(target: u32, reference: u32) -> Self {
        fn gcd(a: u32, b: u32) -> u32 {
            if b == 0 {
                a
            } else {
                gcd(b, a % b)
            }
        }
        if reference == 0 {
            return Self::ONE;
        }
        let divisor = gcd(target, reference).max(1);
        Self {
            numerator: target / divisor,
            denominator: reference / divisor,
        }
    }

    pub fn is_one(self) -> bool {
        self.numerator == self.denominator
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }

    pub fn min(self, other: Self) -> Self {
        let left = u64::from(self.numerator) * u64::from(other.denominator);
        let right = u64::from(other.numerator) * u64::from(self.denominator);
        if left <= right {
            self
        } else {
            other
        }
    }

    /// Scale a coordinate, truncating toward zero.
    pub fn position(self, value: i64) -> i64 {
        // i128 keeps every u32 ratio of every i64 coordinate exact.
        (i128::from(value) * i128::from(self.numerator) / i128::from(self.denominator)) as i64
    }

    /// Scale a dimension: zero stays zero, anything else keeps at least one
    /// pixel.
    pub fn size(self, value: u32) -> u64 {
        if value == 0 {
            return 0;
        }
        (u64::from(value) * u64::from(self.numerator) / u64::from(self.denominator)).max(1)
    }
}

/// The scale factors between the reference design and a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScaleFactors {
    /// Data and alarm masks scale uniformly.
    pub mask: Ratio,
    /// Keys, the Working Set and auxiliary designators.
    pub designator_x: Ratio,
    pub designator_y: Ratio,
}

impl ScaleFactors {
    pub fn new(reference: (u16, (u16, u16)), profile: &TerminalProfile) -> Self {
        let (mask, (width, height)) = reference;
        Self {
            mask: Ratio::new(profile.mask_size.into(), mask.into()),
            designator_x: Ratio::new(profile.designator_width.into(), width.into()),
            designator_y: Ratio::new(profile.designator_height.into(), height.into()),
        }
    }

    pub fn is_identity(self) -> bool {
        self.mask.is_one() && self.designator_x.is_one() && self.designator_y.is_one()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ObjectIdentity {
    pub id: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Why a value differs from the reference design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Positions, dimensions, points and stroke widths.
    Geometry,
    /// A font size substitution.
    Font,
    /// Presentation the terminal's VT version cannot show as designed.
    Presentation,
    /// An operand of a Macro command.
    Macro,
}

/// Whether the terminal shows the same result, apart from scaling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Exactness {
    Exact,
    Approximate,
}

/// One value the adaptation changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AdaptationChange {
    pub object: ObjectIdentity,
    /// Property path, for example `width`, `object_refs[2].offset.x` or
    /// `commands[0].width`.
    pub property: String,
    pub original: Value,
    pub adapted: Value,
    pub kind: ChangeKind,
    pub exactness: Exactness,
    pub reason: String,
}

impl AdaptationChange {
    /// The property in words. `child` names the child at a position in the
    /// changed object's list.
    pub fn property_text(&self, child: impl Fn(usize) -> Option<String>) -> String {
        property_text(&self.property, child)
    }
}

/// A property path in words: `font size`, `x of Title`, `command 3 width`.
pub(crate) fn property_text(property: &str, child: impl Fn(usize) -> Option<String>) -> String {
    let position = property
        .strip_prefix("object_refs[")
        .and_then(|rest| rest.split_once("].offset."))
        .and_then(|(position, axis)| Some((position.parse::<usize>().ok()?, axis)));
    if let Some((position, axis)) = position {
        let name = child(position).unwrap_or_else(|| format!("child {}", position + 1));
        return format!("{axis} of {name}");
    }
    property
        .split('.')
        .map(|part| {
            let numbered = part.strip_suffix(']').and_then(|part| {
                let (list, position) = part.split_once('[')?;
                let position = position.parse::<usize>().ok()? + 1;
                Some(format!("{} {position}", list.trim_end_matches('s')))
            });
            numbered
                .unwrap_or_else(|| part.to_owned())
                .replace('_', " ")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCategory {
    /// Objects, attributes, events, commands or encodings the VT version
    /// does not define.
    Compatibility,
    /// Values that cannot be converted for this terminal.
    Adaptation,
    /// Objects outside their mask, designator or parent.
    Layout,
    /// Text that does not fit its box, and font substitutions.
    Text,
    /// Unknown or missing terminal capabilities.
    Capability,
}

/// Which pool a diagnostic describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignStage {
    /// The reference design uploaded to the terminal without changes.
    Unscaled,
    /// The design after adaptation. Only errors in this stage block export.
    Adapted,
}

/// One finding about a design on a terminal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TerminalDiagnostic {
    /// Stable code, for example `TERMINAL_SHARED_SCALE_CONFLICT`.
    pub code: String,
    pub severity: ValidationSeverity,
    pub category: DiagnosticCategory,
    pub stage: DesignStage,
    pub message: String,
    pub objects: Vec<ObjectIdentity>,
    /// Relevant measurements in terminal pixels or counts.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub measurements: BTreeMap<String, Value>,
    /// What to change in the reference design; empty when nothing is needed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub guidance: String,
}

impl TerminalDiagnostic {
    pub fn new(
        code: &str,
        severity: ValidationSeverity,
        category: DiagnosticCategory,
        stage: DesignStage,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity,
            category,
            stage,
            message: message.into(),
            objects: Vec::new(),
            measurements: BTreeMap::new(),
            guidance: String::new(),
        }
    }

    pub fn object(mut self, object: ObjectIdentity) -> Self {
        self.objects.push(object);
        self
    }

    pub fn measure(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.measurements.insert(name.into(), value.into());
        self
    }

    pub fn guidance(mut self, guidance: impl Into<String>) -> Self {
        self.guidance = guidance.into();
        self
    }

    pub fn blocks_export(&self) -> bool {
        self.stage == DesignStage::Adapted && self.severity == ValidationSeverity::Error
    }
}

/// Confirms that an object keeps its ID in the exported pool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IdMapping {
    pub object: ObjectIdentity,
    pub object_type: String,
    pub exported_id: u16,
}

/// A pool converted for one terminal, shared by previews and exports.
#[derive(Debug, Clone)]
pub struct AdaptedPool {
    pub pool: ObjectPool,
    pub changes: Vec<AdaptationChange>,
    /// Problems found while converting. Always [`DesignStage::Adapted`].
    pub diagnostics: Vec<TerminalDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReferenceDimensions {
    pub vt_version: u8,
    pub mask_size: u16,
    pub designator_width: u16,
    pub designator_height: u16,
}

/// Everything known about a design on one terminal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TerminalReport {
    pub report_version: u32,
    pub terminal_id: String,
    pub terminal: TerminalProfile,
    /// Capabilities that are assumed because the terminal did not report them.
    pub assumptions: Vec<String>,
    pub reference: ReferenceDimensions,
    pub scale: ScaleFactors,
    /// VT versions that accept the reference design without adaptation.
    pub compatible_vt_versions: Vec<u8>,
    /// The first of `compatible_vt_versions`.
    pub lowest_compatible_vt_version: Option<u8>,
    /// Whether the terminal's VT version accepts the unchanged design.
    pub unscaled_compatible: bool,
    /// Whether an adapted IOP can be exported.
    pub export_ready: bool,
    pub changes: Vec<AdaptationChange>,
    pub diagnostics: Vec<TerminalDiagnostic>,
    pub objects: Vec<IdMapping>,
}

impl TerminalReport {
    pub fn count(&self, severity: ValidationSeverity) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == severity)
            .count()
    }

    /// Warnings about the design the terminal receives, not about an unchanged
    /// upload.
    pub fn export_warnings(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.stage == DesignStage::Adapted
                    && diagnostic.severity == ValidationSeverity::Warning
            })
            .count()
    }

    /// Pretty JSON with a trailing newline, identical for identical input.
    pub fn to_json(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios_truncate_toward_zero_and_keep_positive_sizes_visible() {
        let ratio = Ratio::new(200, 480);
        assert_eq!((ratio.numerator, ratio.denominator), (5, 12));
        assert_eq!(ratio.position(100), 41);
        assert_eq!(ratio.position(-100), -41);
        assert_eq!(ratio.size(0), 0);
        assert_eq!(ratio.size(1), 1);
        assert_eq!(ratio.size(480), 200);
        assert_eq!(Ratio::new(60, 0), Ratio::ONE);
        assert_eq!(
            Ratio::new(120, 60).min(Ratio::new(80, 60)).as_f64(),
            80.0 / 60.0
        );
    }

    #[test]
    fn changed_properties_read_as_words() {
        let text = |property: &str| {
            property_text(property, |position| (position == 2).then(|| "Title".into()))
        };
        assert_eq!(text("font_size"), "font size");
        assert_eq!(text("object_refs[2].offset.x"), "x of Title");
        assert_eq!(text("object_refs[7].offset.y"), "y of child 8");
        assert_eq!(text("commands[0].font_size"), "command 1 font size");
        assert_eq!(text("commands[1].points[3].x"), "command 2 point 4 x");
        assert_eq!(text("justification.vertical"), "justification vertical");
    }
}
