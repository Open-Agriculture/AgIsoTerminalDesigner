//! Evaluation of a reference design on one terminal.

use super::{
    downgrade,
    report::*,
    scaling, text_fit,
    undefined_values::{all_values_defined, undefined_operands, undefined_variables},
    ReferenceDesign, TerminalEntry, TerminalProfile,
};
use crate::pool_validation::{ValidationDiagnostic, ValidationSeverity};
use ag_iso_stack::object_pool::{object::Object, vt_version::VtVersion, ObjectId, ObjectPool};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

/// The result of evaluating a design on one terminal. Previews draw
/// [`Self::adapted_pool`], and [`Self::export_iop`] serializes the same pool.
#[derive(Debug, Clone)]
pub struct TerminalEvaluation {
    report: TerminalReport,
    unscaled: Arc<ObjectPool>,
    adapted: Arc<ObjectPool>,
}

impl TerminalEvaluation {
    pub fn report(&self) -> &TerminalReport {
        &self.report
    }

    /// The reference design as an unchanged upload would show it.
    pub fn unscaled_pool(&self) -> &Arc<ObjectPool> {
        &self.unscaled
    }

    /// The design converted for this terminal. Also available when errors
    /// block the export, so the remaining problems can be inspected.
    pub fn adapted_pool(&self) -> &Arc<ObjectPool> {
        &self.adapted
    }

    /// Serialize the adapted pool for the terminal's VT version and confirm
    /// that the terminal's parser reads back objects with the same IDs.
    pub fn export_iop(&self) -> Result<Vec<u8>, String> {
        if !self.report.export_ready {
            return Err(self
                .report
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.blocks_export())
                .map(|diagnostic| diagnostic.message.clone())
                .collect::<Vec<_>>()
                .join("\n"));
        }
        serialize(&self.adapted, self.report.terminal.vt_version())
    }
}

fn serialize(pool: &ObjectPool, version: VtVersion) -> Result<Vec<u8>, String> {
    let prepared = crate::vt_strings::prepare_pool_for_export(pool, version)?;
    let bytes = prepared
        .try_as_iop_for_version(version)
        .map_err(|error| error.to_string())?;
    let parsed = ObjectPool::try_from_iop_for_version(bytes.clone(), version)
        .map_err(|error| format!("The exported pool cannot be read back: {:?}", error.source))?;
    if object_ids(&parsed) != object_ids(pool) {
        return Err("The exported pool does not contain the same object IDs.".into());
    }
    Ok(bytes)
}

fn object_ids(pool: &ObjectPool) -> BTreeSet<u16> {
    pool.objects().iter().map(|o| o.id().value()).collect()
}

/// VT2–VT6 versions whose terminals accept the reference design unchanged.
/// This does not depend on a terminal's dimensions, so callers evaluating
/// several terminals compute it once.
pub fn evaluate_original_versions(pool: &ObjectPool) -> Vec<u8> {
    (2..=6)
        .filter(|number| {
            let version = VtVersion::try_from(*number).expect("VT2 through VT6 exist");
            !crate::pool_validation::validate_complete_pool_state_for_version(pool, version)
                .iter()
                .any(|diagnostic| diagnostic.severity == ValidationSeverity::Error)
                && all_values_defined(pool, version)
        })
        .collect()
}

/// Evaluate a design on a terminal. `compatible_vt_versions` comes from
/// [`evaluate_original_versions`]. The design is not modified.
pub fn evaluate(
    design: &ReferenceDesign<'_>,
    terminal: &TerminalEntry,
    compatible_vt_versions: &[u8],
) -> TerminalEvaluation {
    let profile = &terminal.profile;
    let version = profile.vt_version();
    let mut diagnostics = pool_diagnostics(design.pool, design, profile, DesignStage::Unscaled);

    let mut adapted = scaling::scale_pool(design, profile);
    downgrade::apply_downgrades(&mut adapted, design, profile);
    let mut remaining = pool_diagnostics(&adapted.pool, design, profile, DesignStage::Adapted);
    point_to_adapted_design(&mut diagnostics, &remaining);
    drop_explained(&mut remaining, &adapted, design, version);
    diagnostics.append(&mut adapted.diagnostics);
    diagnostics.extend(remaining);
    if object_ids(&adapted.pool) != object_ids(design.pool) {
        diagnostics.push(TerminalDiagnostic::new(
            "TERMINAL_OBJECT_IDS_CHANGED",
            ValidationSeverity::Error,
            DiagnosticCategory::Adaptation,
            DesignStage::Adapted,
            "The adapted pool does not contain the same object IDs.",
        ));
    }
    diagnostics.extend(capability_diagnostics(design, profile));
    let blocked = |diagnostics: &[TerminalDiagnostic]| {
        diagnostics.iter().any(TerminalDiagnostic::blocks_export)
    };
    if !blocked(&diagnostics) {
        // Serialization is the final authority on what the terminal receives.
        if let Err(message) = serialize(&adapted.pool, version) {
            diagnostics.push(TerminalDiagnostic::new(
                "TERMINAL_EXPORT_INVALID",
                ValidationSeverity::Error,
                DiagnosticCategory::Adaptation,
                DesignStage::Adapted,
                message,
            ));
        }
    }
    sort_diagnostics(&mut diagnostics);

    let mut objects: Vec<_> = design
        .pool
        .objects()
        .iter()
        .map(|object| IdMapping {
            object: design.identity(object.id().value()),
            object_type: format!("{:?}", object.object_type()),
            exported_id: object.id().value(),
        })
        .collect();
    objects.sort_by_key(|mapping| mapping.object.id);
    let report = TerminalReport {
        report_version: REPORT_VERSION,
        terminal_id: terminal.id.clone(),
        terminal: profile.clone(),
        assumptions: profile
            .assumptions()
            .into_iter()
            .map(|assumption| assumption.text().to_owned())
            .collect(),
        reference: ReferenceDimensions {
            vt_version: design.vt_version.into(),
            mask_size: design.mask_size,
            designator_width: design.soft_key_size.0,
            designator_height: design.soft_key_size.1,
        },
        scale: ScaleFactors::new((design.mask_size, design.soft_key_size), profile),
        compatible_vt_versions: compatible_vt_versions.to_vec(),
        lowest_compatible_vt_version: compatible_vt_versions.first().copied(),
        unscaled_compatible: compatible_vt_versions.contains(&profile.vt_version),
        export_ready: !blocked(&diagnostics),
        changes: adapted.changes,
        diagnostics,
        objects,
    };
    TerminalEvaluation {
        report,
        unscaled: Arc::new(design.pool.clone()),
        adapted: Arc::new(adapted.pool),
    }
}

/// Findings about the unchanged design that the adapted design no longer has
/// need no change in the design.
fn point_to_adapted_design(unscaled: &mut [TerminalDiagnostic], adapted: &[TerminalDiagnostic]) {
    for finding in unscaled {
        let remains = adapted.iter().any(|other| {
            other.code == finding.code
                && other.objects == finding.objects
                // Macro messages contain operands, which are scaled.
                && (other.message == finding.message || finding.code == "VT_MACRO_COMMAND_INVALID")
        });
        if finding.category == DiagnosticCategory::Compatibility && !remains {
            finding.guidance =
                "The adapted design replaces this. Upload the adapted pool to this terminal."
                    .to_owned();
        }
    }
}

/// A refused text option already names the Macro that sets it.
fn drop_explained(
    remaining: &mut Vec<TerminalDiagnostic>,
    adapted: &AdaptedPool,
    design: &ReferenceDesign<'_>,
    version: VtVersion,
) {
    let refused: HashSet<u16> = adapted
        .diagnostics
        .iter()
        .filter(|finding| finding.code == "TERMINAL_DOWNGRADE_REFUSED")
        .filter_map(|finding| Some(finding.objects.first()?.id))
        .collect();
    let explained: Vec<_> = undefined_operands(&adapted.pool, version)
        .into_iter()
        .filter(|operand| operand.writes_text_option && refused.contains(&operand.target()))
        .map(|operand| operand.diagnostic(design, DesignStage::Adapted))
        .collect();
    remaining.retain(|finding| !explained.contains(finding));
}

/// Errors first, then by category, code and object; duplicates removed.
fn sort_diagnostics(diagnostics: &mut Vec<TerminalDiagnostic>) {
    let rank = |severity| match severity {
        ValidationSeverity::Error => 0,
        ValidationSeverity::Warning => 1,
        ValidationSeverity::Info => 2,
    };
    diagnostics.sort_by(|a, b| {
        (
            rank(a.severity),
            a.stage,
            a.category,
            &a.code,
            &a.objects,
            &a.message,
        )
            .cmp(&(
                rank(b.severity),
                b.stage,
                b.category,
                &b.code,
                &b.objects,
                &b.message,
            ))
    });
    diagnostics.dedup();
}

/// Validation, layout and text findings for the pool a terminal receives.
fn pool_diagnostics(
    pool: &ObjectPool,
    design: &ReferenceDesign<'_>,
    profile: &TerminalProfile,
    stage: DesignStage,
) -> Vec<TerminalDiagnostic> {
    let version = profile.vt_version();
    let mut diagnostics: Vec<_> =
        crate::pool_validation::validate_complete_pool_state_for_version(pool, version)
            .into_iter()
            // `text_fit` reports clipping with measurements and runtime text.
            .filter(|diagnostic| diagnostic.code != "TEXT_CLIPPED")
            .map(|diagnostic| from_validation(diagnostic, design, stage))
            .collect();
    diagnostics.extend(
        undefined_operands(pool, version)
            .iter()
            .map(|operand| operand.diagnostic(design, stage)),
    );
    diagnostics.extend(
        undefined_variables(pool, version)
            .iter()
            .map(|variable| variable.diagnostic(design, stage)),
    );
    for overflow in crate::layout_containment::all_overflows(
        pool,
        profile.mask_size,
        profile.designator(),
        version,
    ) {
        diagnostics.push(
            TerminalDiagnostic::new(
                "TERMINAL_OUTSIDE_PARENT",
                ValidationSeverity::Warning,
                DiagnosticCategory::Layout,
                stage,
                format!(
                    "{}×{} at ({}, {}) extends past the {} edge of its parent",
                    overflow.width, overflow.height, overflow.x, overflow.y, overflow.edge
                ),
            )
            .object(design.identity(overflow.child_id))
            .object(design.identity(overflow.parent_id))
            .measure("x", overflow.x)
            .measure("y", overflow.y)
            .measure("width", overflow.width)
            .measure("height", overflow.height)
            .guidance(match stage {
                DesignStage::Unscaled => {
                    "Upload the adapted pool to this terminal, or place the object inside its \
                     parent at this size."
                }
                DesignStage::Adapted => {
                    "Move or shrink the object in the reference design so it stays inside its \
                     parent."
                }
            }),
        );
    }
    diagnostics.extend(text_fit::text_diagnostics(pool, design, profile, stage));
    diagnostics
}

fn from_validation(
    diagnostic: ValidationDiagnostic,
    design: &ReferenceDesign<'_>,
    stage: DesignStage,
) -> TerminalDiagnostic {
    let guidance = match diagnostic.code.as_str() {
        "VT_OBJECT_UNSUPPORTED" => {
            "Remove the object, or target terminals whose VT version supports it."
        }
        "VT_EVENT_UNSUPPORTED" => "Bind the macro to an event this VT version supports.",
        "VT_MACRO_COMMAND_INVALID" => {
            "Replace the command with one this VT version supports, or send it from the ECU."
        }
        "VT_MACRO_ID_UNSUPPORTED" => "Give the macro an ID from 0 through 255.",
        "VT_FLAG_UNSUPPORTED" | "VT_ATTRIBUTE_UNSUPPORTED" => {
            "Turn the option off in the reference design, or drop this terminal as a target."
        }
        "VT_FONT_TYPE_UNSUPPORTED" => "Use ISO 8859-1 or ISO 8859-15 for this VT version.",
        "VT_STRING_ENCODING" | "VT_STRING_WIDE_UNSUPPORTED" | "VT_STRING_SHARED_ENCODING" => {
            "Use only characters of the font's ISO 8859 character set."
        }
        "VT_INVALID_CHILD_TYPE" | "VT_INVALID_POINTER_TARGET_TYPE" => {
            "Place an object type this VT version allows here."
        }
        _ if diagnostic.severity == ValidationSeverity::Error => {
            "Repair the object in the reference design."
        }
        _ => "",
    };
    TerminalDiagnostic {
        objects: diagnostic
            .affected_objects
            .unwrap_or_default()
            .into_iter()
            .map(|id| design.identity(id))
            .collect(),
        ..TerminalDiagnostic::new(
            &diagnostic.code,
            diagnostic.severity,
            DiagnosticCategory::Compatibility,
            stage,
            diagnostic.message,
        )
        .guidance(guidance)
    }
}

fn capability_diagnostics(
    design: &ReferenceDesign<'_>,
    profile: &TerminalProfile,
) -> Vec<TerminalDiagnostic> {
    let info = |code: &str, message: String| {
        TerminalDiagnostic::new(
            code,
            ValidationSeverity::Info,
            DiagnosticCategory::Capability,
            DesignStage::Adapted,
            message,
        )
    };
    let mut diagnostics: Vec<_> = profile
        .assumptions()
        .into_iter()
        .map(|assumption| {
            info("TERMINAL_CAPABILITY_UNKNOWN", assumption.text().to_owned())
                .guidance(assumption.guidance())
        })
        .collect();
    let buttons = mask_buttons(design);
    if profile.touchscreen == Some(false) && !buttons.is_empty() {
        let mut diagnostic = info(
            "TERMINAL_BUTTONS_WITHOUT_TOUCH",
            format!(
                "This terminal has no touchscreen; {} on-screen button{} only work{} through its \
                 navigation keys",
                buttons.len(),
                if buttons.len() == 1 { "" } else { "s" },
                if buttons.len() == 1 { "s" } else { "" },
            ),
        )
        .guidance("Also offer essential actions on soft keys.");
        diagnostic.objects = buttons.into_iter().map(|id| design.identity(id)).collect();
        diagnostics.push(diagnostic);
    }
    diagnostics
}

/// Buttons reachable from a mask, in ID order.
fn mask_buttons(design: &ReferenceDesign<'_>) -> BTreeSet<u16> {
    let pool = design.pool;
    // What a pointer or macro may show counts too, like when scaling.
    let mut shown: HashMap<u16, Vec<u16>> = HashMap::new();
    for (owner, target) in scaling::shown_by_macros(pool) {
        shown.entry(owner).or_default().push(target);
    }
    for (pointer, targets) in design.allowed_references {
        shown.entry(*pointer).or_default().extend(targets);
    }
    let mut work: Vec<_> = pool
        .objects()
        .iter()
        .filter(|object| {
            matches!(
                object,
                Object::DataMask(_) | Object::AlarmMask(_) | Object::WindowMask(_)
            )
        })
        .map(|object| object.id())
        .collect();
    let mut visited = HashSet::new();
    let mut buttons = BTreeSet::new();
    while let Some(id) = work.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(object) = pool.object_by_id(id) else {
            continue;
        };
        if matches!(object, Object::Button(_)) {
            buttons.insert(id.value());
        }
        work.extend(object.referenced_objects());
        let shown = shown.get(&id.value()).into_iter().flatten();
        work.extend(shown.filter_map(|id| ObjectId::new(*id).ok()));
    }
    buttons
}
