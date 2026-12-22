//! Values that the terminal's VT version does not define and that pool
//! validation does not look at.
//!
//! Validation checks which commands a version knows, not the values they
//! write. A VT2 or VT3 terminal cannot disable a button or select a Cyrillic
//! font, whether the object says so or a Macro does. It also checks an Input
//! Boolean's own value, but not the variable shown instead.

use super::{
    report::{DesignStage, DiagnosticCategory, TerminalDiagnostic},
    text_fit::{
        pool_view::{MacroCommand, PoolView},
        texts::{TextBox, TRUNCATE, WRAP_ON_HYPHEN},
    },
    ReferenceDesign,
};
use crate::{
    object_properties::PropertyKey,
    pool_validation::ValidationSeverity,
    preview_commands::attribute_key,
    vt_compatibility::{
        supported_font_type, supported_input_boolean_value, supported_vertical_alignment,
    },
};
use ag_iso_stack::object_pool::{
    object::Object,
    object_attributes::{Alignment, FontStyle, FontType, VerticalAlignment},
    vt_version::VtVersion,
    ObjectPool,
};

const MACRO_OPERAND_UNSUPPORTED: &str = "TERMINAL_MACRO_OPERAND_UNSUPPORTED";

/// Attribute ID of an Input Boolean's variable reference.
const BOOLEAN_VARIABLE_AID: u8 = 4;

/// A command that sets something the version does not define.
pub(super) struct UndefinedOperand {
    macro_id: u16,
    target: u16,
    /// Position of the command in the Macro.
    position: usize,
    /// What the command does, as in "changes the button's options".
    effect: String,
    /// Whether it writes an option or the justification of a text object. A
    /// refused replacement explains that already.
    pub writes_text_option: bool,
}

impl UndefinedOperand {
    pub fn target(&self) -> u16 {
        self.target
    }

    pub fn diagnostic(
        &self,
        design: &ReferenceDesign<'_>,
        stage: DesignStage,
    ) -> TerminalDiagnostic {
        TerminalDiagnostic::new(
            MACRO_OPERAND_UNSUPPORTED,
            ValidationSeverity::Error,
            DiagnosticCategory::Compatibility,
            stage,
            format!(
                "Command {} {}, which requires VT4 or later",
                self.position + 1,
                self.effect
            ),
        )
        .object(design.identity(self.macro_id))
        .object(design.identity(self.target))
        .guidance(
            "Remove this from the macro in the reference design, or let the ECU send the command \
             to terminals that support it.",
        )
    }
}

/// A Number Variable whose value the Input Booleans showing it do not define.
pub(super) struct UndefinedVariable {
    id: u16,
    value: u32,
    shown_by: Vec<u16>,
}

impl UndefinedVariable {
    pub fn diagnostic(
        &self,
        design: &ReferenceDesign<'_>,
        stage: DesignStage,
    ) -> TerminalDiagnostic {
        let diagnostic = TerminalDiagnostic::new(
            "TERMINAL_VARIABLE_VALUE_UNSUPPORTED",
            ValidationSeverity::Error,
            DiagnosticCategory::Compatibility,
            stage,
            format!(
                "An Input Boolean shows the value {}; before VT4 it can only be 0 or 1",
                self.value
            ),
        )
        .object(design.identity(self.id))
        .guidance("Set the variable to 0 or 1 in the reference design.");
        self.shown_by.iter().fold(diagnostic, |diagnostic, id| {
            diagnostic.object(design.identity(*id))
        })
    }
}

/// Input Booleans that show the value of a Number Variable, also when only a
/// Macro selects it.
fn booleans_showing(view: &PoolView<'_>, variable: u16) -> Vec<u16> {
    let selected = |id| {
        view.attribute_changes(id, BOOLEAN_VARIABLE_AID)
            .any(|command| command.u16_at(4) == variable)
    };
    view.pool
        .objects()
        .iter()
        .filter_map(|object| match object {
            Object::InputBoolean(boolean) => {
                let id = boolean.id.value();
                (boolean.variable_reference == variable.into() || selected(id)).then_some(id)
            }
            _ => None,
        })
        .collect()
}

/// Number Variables with a value that `version` does not define for the Input
/// Booleans that show it.
pub(super) fn undefined_variables(pool: &ObjectPool, version: VtVersion) -> Vec<UndefinedVariable> {
    if version >= VtVersion::Version4 {
        return Vec::new();
    }
    let view = PoolView::new(pool);
    pool.objects()
        .iter()
        .filter_map(|object| match object {
            Object::NumberVariable(variable) if !defined_boolean(variable.value, version) => {
                let id = variable.id.value();
                Some((id, variable.value, booleans_showing(&view, id)))
            }
            _ => None,
        })
        .filter(|(_, _, shown_by)| !shown_by.is_empty())
        .map(|(id, value, shown_by)| UndefinedVariable {
            id,
            value,
            shown_by,
        })
        .collect()
}

fn defined_boolean(value: u32, version: VtVersion) -> bool {
    supported_input_boolean_value(value.min(255) as u8, version)
}

/// Whether the pool has no value that `version` does not define.
pub(super) fn all_values_defined(pool: &ObjectPool, version: VtVersion) -> bool {
    undefined_operands(pool, version).is_empty() && undefined_variables(pool, version).is_empty()
}

/// Everything Macros in the pool set that `version` does not define.
pub(super) fn undefined_operands(pool: &ObjectPool, version: VtVersion) -> Vec<UndefinedOperand> {
    if version >= VtVersion::Version4 {
        return Vec::new();
    }
    let view = PoolView::new(pool);
    let mut result = Vec::new();
    for command in view.commands() {
        // Undefined commands do not have a target here, and are reported by
        // pool validation.
        let Some(target) = command.target() else {
            continue;
        };
        let Some(object) = view.get(target) else {
            continue;
        };
        let writes_text_option = command.bytes[0] == 0xAF && TextBox::of(object).is_some();
        let effects = effects(&view, command, object, version);
        result.extend(effects.into_iter().map(|effect| UndefinedOperand {
            macro_id: command.macro_id,
            target,
            position: command.position,
            effect,
            writes_text_option,
        }));
    }
    result
}

fn effects(
    view: &PoolView<'_>,
    command: &MacroCommand<'_>,
    object: &Object,
    version: VtVersion,
) -> Vec<String> {
    let font_type = |value: u8| {
        let font_type = FontType::from(value);
        (!supported_font_type(font_type, version))
            .then(|| format!("selects the {font_type:?} character set"))
    };
    let font_style = |value: u8| {
        FontStyle::from(value)
            .proportional
            .then(|| "selects a proportional font".to_owned())
    };
    let bytes = command.bytes;
    match (bytes[0], object) {
        (0xA1, Object::Button(_)) => vec!["enables or disables a button".to_owned()],
        (0xA2, _) if bytes[3] == 0 => vec!["activates the input for editing".to_owned()],
        (0xA8, Object::InputBoolean(_) | Object::NumberVariable(_))
            if !defined_boolean(command.value(), version) =>
        {
            let shown = matches!(object, Object::InputBoolean(_))
                || !booleans_showing(view, object.id().value()).is_empty();
            shown
                .then(|| {
                    format!(
                        "sets an Input Boolean to {} instead of 0 or 1",
                        command.value()
                    )
                })
                .into_iter()
                .collect()
        }
        (0xAA, Object::FontAttributes(_)) => font_type(bytes[5])
            .into_iter()
            .chain(font_style(bytes[6]))
            .collect(),
        (0xAF, _) => {
            let value = bytes[4];
            if let Some(text_box) = TextBox::of(object) {
                return text_effects(&text_box, bytes[3], value, version);
            }
            match attribute_key(object.object_type(), bytes[3]) {
                // Whatever the value: the attribute itself is new in VT4.
                Some(PropertyKey::Options) if matches!(object, Object::Button(_)) => {
                    vec!["changes the button's options".to_owned()]
                }
                Some(PropertyKey::FontType) => font_type(value).into_iter().collect(),
                Some(PropertyKey::FontStyle) => font_style(value).into_iter().collect(),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

fn text_effects(text_box: &TextBox<'_>, aid: u8, value: u8, version: VtVersion) -> Vec<String> {
    let mut effects = Vec::new();
    if aid == text_box.options_aid() {
        if text_box.is_number() {
            if value & TRUNCATE != 0 {
                effects.push("turns on truncation".to_owned());
            }
        } else if value & WRAP_ON_HYPHEN != 0 {
            effects.push("turns on wrapping at hyphens".to_owned());
        }
    } else if aid == text_box.justification_aid() {
        let vertical = Alignment::from(value).vertical;
        if !supported_vertical_alignment(vertical, version) {
            effects.push(match vertical {
                VerticalAlignment::Middle => "centres text vertically".to_owned(),
                VerticalAlignment::Bottom => "aligns text to the bottom".to_owned(),
                _ => "sets a reserved vertical justification".to_owned(),
            });
        }
    }
    effects
}
