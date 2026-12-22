//! What the adaptation did for one terminal, shown below its preview.

use crate::operations::object_refs;
use crate::terminal::{
    profile::font_size_name, AdaptationChange, ChangeKind, Exactness, ObjectIdentity, Ratio,
    TerminalEvaluation, TerminalReport,
};
use ag_iso_stack::object_pool::{object::Object, object_attributes::FontSize, ObjectId};
use serde_json::Value;

/// Rows shown per list; long lists belong in the compatibility report.
const MAX_ROWS: usize = 40;
const MAX_VALUE_CHARS: usize = 60;

/// The size a Font Attributes object has in the design and on the terminal.
#[derive(Debug, PartialEq)]
pub(super) struct FontRow {
    pub font: ObjectIdentity,
    pub original: String,
    pub adapted: String,
    pub exactness: Exactness,
    pub reason: String,
}

impl FontRow {
    pub fn changed(&self) -> bool {
        self.original != self.adapted
    }
}

/// Every Font Attributes object, in pool order.
pub(super) fn font_rows(evaluation: &TerminalEvaluation) -> Vec<FontRow> {
    rows(
        evaluation.report(),
        evaluation
            .unscaled_pool()
            .objects()
            .iter()
            .filter_map(|object| match object {
                Object::FontAttributes(font) => Some((font.id.value(), font.font_size)),
                _ => None,
            }),
    )
}

fn rows(report: &TerminalReport, fonts: impl Iterator<Item = (u16, FontSize)>) -> Vec<FontRow> {
    fonts
        .map(|(id, size)| {
            let name = report
                .objects
                .iter()
                .find(|mapping| mapping.object.id == id)
                .and_then(|mapping| mapping.object.name.clone());
            let changes: Vec<_> = report
                .changes
                .iter()
                .filter(|change| change.object.id == id && change.property == "font_size")
                .collect();
            let original = font_size_text(size);
            // Scaling and a later downgrade can both change the size.
            let adapted = changes
                .last()
                .map_or_else(|| original.clone(), |change| value_text(&change.adapted));
            FontRow {
                font: ObjectIdentity { id, name },
                original,
                adapted,
                exactness: overall_exactness(&changes),
                reason: changes
                    .iter()
                    .map(|change| change.reason.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            }
        })
        .collect()
}

fn overall_exactness(changes: &[&AdaptationChange]) -> Exactness {
    if changes
        .iter()
        .any(|change| change.exactness == Exactness::Approximate)
    {
        Exactness::Approximate
    } else {
        Exactness::Exact
    }
}

fn font_size_text(size: FontSize) -> String {
    match size {
        FontSize::NonProportional(size) => font_size_name(size),
        FontSize::Proportional(height) => format!("proportional {height}"),
    }
}

/// A changed value without JSON quoting, cut off when it is a long list.
fn value_text(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Null => "none".into(),
        other => other.to_string(),
    };
    match text.char_indices().nth(MAX_VALUE_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// `× 0.417 (5/12)`, or `× 1` when nothing is scaled. The sign stays on the
/// line of its number.
fn ratio_text(ratio: Ratio) -> String {
    if ratio.is_one() {
        return "×\u{a0}1".into();
    }
    format!(
        "×\u{a0}{:.3}\u{a0}({}/{})",
        ratio.as_f64(),
        ratio.numerator,
        ratio.denominator
    )
}

/// Show scale factors, font sizes and replaced presentation. `name` turns an
/// identity into the name used elsewhere in the editor.
pub(super) fn show(
    ui: &mut egui::Ui,
    evaluation: &TerminalEvaluation,
    name: impl Fn(&ObjectIdentity) -> String,
) {
    let report = evaluation.report();
    let scale = report.scale;
    ui.strong("Scale");
    wrapped(ui, format!("Masks {}", ratio_text(scale.mask)));
    wrapped(
        ui,
        format!(
            "Designators {} wide, {} high",
            ratio_text(scale.designator_x),
            ratio_text(scale.designator_y)
        ),
    );

    let fonts = font_rows(evaluation);
    if !fonts.is_empty() {
        ui.add_space(4.0);
        ui.strong("Fonts");
    }
    capped(ui, &fonts, |ui, row| {
        let text = if row.changed() {
            format!("{}: {} to {}", name(&row.font), row.original, row.adapted)
        } else {
            format!("{}: {}", name(&row.font), row.original)
        };
        change_row(
            ui,
            text,
            row.changed().then_some(row.exactness),
            &row.reason,
        );
    });

    let replaced: Vec<_> = report
        .changes
        .iter()
        .filter(|change| change.kind == ChangeKind::Presentation)
        .collect();
    ui.add_space(4.0);
    ui.strong("Replaced presentation");
    if replaced.is_empty() {
        ui.weak("None");
    }
    capped(ui, &replaced, |ui, change| {
        let text = format!(
            "{}, {}: {} to {}",
            name(&change.object),
            change.property_text(|position| child_name(evaluation, change, position, &name)),
            value_text(&change.original),
            value_text(&change.adapted)
        );
        change_row(ui, text, Some(change.exactness), &change.reason);
    });
}

/// The child at `position` in the changed object's list. Adapted pools keep the
/// order of the design.
fn child_name(
    evaluation: &TerminalEvaluation,
    change: &AdaptationChange,
    position: usize,
    name: impl Fn(&ObjectIdentity) -> String,
) -> Option<String> {
    let parent = ObjectId::new(change.object.id).ok()?;
    let parent = evaluation.adapted_pool().object_by_id(parent)?;
    let child = object_refs(parent)?.get(position)?.id.value();
    let objects = &evaluation.report().objects;
    let index = objects
        .binary_search_by_key(&child, |mapping| mapping.object.id)
        .ok()?;
    Some(name(&objects[index].object))
}

fn wrapped(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(text).wrap())
}

/// A change, whether the terminal shows the same result, and the reason on
/// hover. Approximations use the warning colour.
fn change_row(ui: &mut egui::Ui, text: String, exactness: Option<Exactness>, reason: &str) {
    let response = match exactness {
        None => wrapped(ui, text),
        Some(Exactness::Exact) => wrapped(ui, format!("{text} (exact)")),
        Some(Exactness::Approximate) => {
            let colour = ui.visuals().warn_fg_color;
            wrapped(
                ui,
                egui::RichText::new(format!("{text} (approximate)")).color(colour),
            )
        }
    };
    if !reason.is_empty() {
        response.on_hover_text(reason);
    }
}

fn capped<T>(ui: &mut egui::Ui, rows: &[T], mut show: impl FnMut(&mut egui::Ui, &T)) {
    for row in rows.iter().take(MAX_ROWS) {
        show(ui, row);
    }
    if rows.len() > MAX_ROWS {
        ui.weak(format!("{} more", rows.len() - MAX_ROWS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{builtin_terminals, evaluate, ReferenceDesign};
    use ag_iso_stack::object_pool::{
        object_attributes::NonProportionalFontSize, vt_version::VtVersion, ObjectPool,
    };
    use std::collections::BTreeMap;

    fn report() -> TerminalReport {
        let design = ObjectPool::default();
        let evaluation = evaluate(
            &ReferenceDesign {
                pool: &design,
                names: &BTreeMap::new(),
                allowed_references: &BTreeMap::new(),
                mask_size: 480,
                soft_key_size: (60, 60),
                vt_version: VtVersion::Version4,
            },
            &builtin_terminals()[2],
            &[],
        );
        evaluation.report().clone()
    }

    fn change(id: u16, property: &str, adapted: Value, exactness: Exactness) -> AdaptationChange {
        AdaptationChange {
            object: ObjectIdentity { id, name: None },
            property: property.into(),
            original: "ignored".into(),
            adapted,
            kind: ChangeKind::Font,
            exactness,
            reason: format!("reason {property}"),
        }
    }

    #[test]
    fn fonts_show_the_design_size_and_the_final_size_on_the_terminal() {
        let mut report = report();
        report.changes = vec![
            change(5, "font_size", "12x16".into(), Exactness::Approximate),
            change(6, "font_size", "proportional 20".into(), Exactness::Exact),
            change(5, "font_style", 0.into(), Exactness::Exact),
            change(6, "font_size", "8x12".into(), Exactness::Exact),
        ];
        let fonts = [
            (4, FontSize::NonProportional(NonProportionalFontSize::Px6x8)),
            (
                5,
                FontSize::NonProportional(NonProportionalFontSize::Px24x32),
            ),
            (6, FontSize::Proportional(48)),
        ];
        let rows: Vec<_> = rows(&report, fonts.into_iter())
            .into_iter()
            .map(|row| (row.changed(), row.original, row.adapted, row.exactness))
            .collect();
        let row = |changed, original: &str, adapted: &str, exactness| {
            (changed, original.to_owned(), adapted.to_owned(), exactness)
        };
        assert_eq!(
            rows,
            [
                row(false, "6x8", "6x8", Exactness::Exact),
                row(true, "24x32", "12x16", Exactness::Approximate),
                row(true, "proportional 48", "8x12", Exactness::Exact),
            ]
        );
    }

    #[test]
    fn scale_factors_are_readable_and_exact() {
        let scale = report().scale;
        let text = |ratio| ratio_text(ratio).replace('\u{a0}', " ");
        assert_eq!(text(scale.mask), "× 0.417 (5/12)");
        assert_eq!(text(scale.designator_x), "× 1");
        assert_eq!(text(scale.designator_y), "× 0.783 (47/60)");
    }

    #[test]
    fn changed_values_are_plain_text_of_limited_length() {
        assert_eq!(value_text(&"8x12".into()), "8x12");
        assert_eq!(value_text(&Value::Null), "none");
        assert_eq!(value_text(&3.into()), "3");
        let long = value_text(&"é".repeat(100).into());
        assert_eq!(long, format!("{}…", "é".repeat(60)));
    }
}
