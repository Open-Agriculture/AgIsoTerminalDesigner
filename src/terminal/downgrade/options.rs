//! Option flags that VT2 and VT3 do not define.

use super::{underlay, Change, Downgrade};
use crate::{
    layout_containment::Bounds,
    terminal::{
        report::Exactness,
        text_fit::{
            pool_view::PoolView,
            texts::{self, layouts, Content, Layout, TextBox, TRUNCATE, WRAP_ON_HYPHEN},
        },
    },
};
use ag_iso_stack::object_pool::{
    object::Object, object_attributes::FormatType, vt_version::VtVersion,
};
use std::collections::BTreeMap;

/// A Macro command that sets an option the terminal does not define.
struct OptionCommand {
    macro_id: u16,
    address: (usize, usize),
    bytes: Vec<u8>,
}

/// Change Attribute commands that write attribute `aid`, the options of the
/// object, with one of `flags` on.
fn commands_setting(view: &PoolView<'_>, id: u16, aid: u8, flags: u8) -> Vec<OptionCommand> {
    view.attribute_changes(id, aid)
        .filter(|command| command.bytes[4] & flags != 0)
        .map(|command| OptionCommand {
            macro_id: command.macro_id,
            address: (command.object_index, command.position),
            bytes: command.bytes.to_vec(),
        })
        .collect()
}

impl Downgrade<'_> {
    /// Clear `flag` in Macro commands and record it per Macro.
    fn clear_option(
        &mut self,
        commands: Vec<OptionCommand>,
        flag: u8,
        exactness: Exactness,
        reason: &str,
    ) {
        let mut edits = BTreeMap::new();
        for mut command in commands {
            let original = command.bytes[4];
            command.bytes[4] &= !flag;
            let change = Change::operand(command.address.1, "value", original, command.bytes[4]);
            self.record(command.macro_id, change, exactness, reason);
            edits.insert(command.address, command.bytes);
        }
        self.rewrite_commands(edits);
    }
}

/// Turn off wrapping at hyphens. The terminal then wraps at spaces only.
pub(super) fn replace_hyphen_wrapping(downgrade: &mut Downgrade<'_>) {
    let version = downgrade.profile.vt_version();
    let mut plans = Vec::new();
    {
        let view = PoolView::new(&downgrade.adapted.pool);
        for (index, object) in view.pool.objects().iter().enumerate() {
            let Some(text_box) = TextBox::of(object) else {
                continue;
            };
            let Content::Text { wrap_on_hyphen, .. } = text_box.content else {
                continue;
            };
            let commands =
                commands_setting(&view, text_box.id, text_box.options_aid(), WRAP_ON_HYPHEN);
            if wrap_on_hyphen || !commands.is_empty() {
                let exactness = if wraps_alike(&view, &text_box, version) {
                    Exactness::Exact
                } else {
                    Exactness::Approximate
                };
                plans.push((index, text_box.id, wrap_on_hyphen, commands, exactness));
            }
        }
    }
    for (index, id, enabled, commands, exactness) in plans {
        let reason = if exactness == Exactness::Exact {
            "Wrapping at hyphens requires VT4; all known text wraps the same without it"
        } else {
            "Wrapping at hyphens requires VT4; the terminal wraps this text at spaces only"
        };
        if enabled {
            match &mut downgrade.adapted.pool.objects_mut()[index] {
                Object::InputString(o) => o.options.wrap_on_hyphen = false,
                Object::OutputString(o) => o.options.wrap_on_hyphen = false,
                _ => continue,
            }
            let change = Change::new("options.wrap_on_hyphen", true, false);
            downgrade.record(id, change, exactness, reason);
        }
        downgrade.clear_option(commands, WRAP_ON_HYPHEN, exactness, reason);
        downgrade.note(
            id,
            exactness,
            if exactness == Exactness::Exact {
                "Wrapping at hyphens is off; all known text wraps the same"
            } else {
                "Wrapping at hyphens is off; text wraps at spaces only"
            },
        );
    }
}

/// Whether all text has the same lines with and without hyphen wrapping. Text
/// that is only known at runtime has to fit on one line.
fn wraps_alike(view: &PoolView<'_>, text_box: &TextBox<'_>, version: VtVersion) -> bool {
    if !text_box.may_wrap(view) {
        return true;
    }
    let (Some(with), Some(without)) = (
        layouts(view, text_box, true),
        layouts(view, text_box, false),
    ) else {
        return false;
    };
    if text_box.changes_at_runtime() {
        let Some(capacity) = texts::runtime_capacity(view, text_box, version) else {
            return false;
        };
        let columns = |layout: &Layout| usize::from(layout.width / u16::from(layout.cell.width()));
        if with.layouts.iter().any(|layout| capacity > columns(layout)) {
            return false;
        }
    }
    with.complete
        && with
            .layouts
            .iter()
            .zip(&without.layouts)
            .all(|(with, without)| with.text == without.text)
}

/// Turn off number truncation where every value is whole before formatting, so
/// truncating and rounding agree. Elsewhere it changes displayed values.
pub(super) fn replace_truncation(downgrade: &mut Downgrade<'_>) {
    let mut plans = Vec::new();
    {
        let view = PoolView::new(&downgrade.adapted.pool);
        for (index, object) in view.pool.objects().iter().enumerate() {
            let Some(text_box) = TextBox::of(object) else {
                continue;
            };
            let Content::Number { format, .. } = text_box.content else {
                continue;
            };
            let commands = commands_setting(&view, text_box.id, text_box.options_aid(), TRUNCATE);
            let whole = format.format == FormatType::Decimal
                && format.scale.is_finite()
                && format.scale.fract() == 0.0
                && !scaling_may_change(&view, &text_box);
            if format.options.truncate || !commands.is_empty() {
                plans.push((index, text_box.id, format.options.truncate, commands, whole));
            }
        }
    }
    const REASON: &str = "Truncation requires VT4; the displayed values have no fraction, so the \
                          terminal shows the same digits without it";
    for (index, id, enabled, commands, whole) in plans {
        if !whole {
            // Validation reports the object's own flag, but not a Macro's.
            for command in commands {
                let macro_name = downgrade.name("Macro", command.macro_id);
                let version = downgrade.terminal_version();
                downgrade.refuse(
                    id,
                    format!(
                        "Truncation cannot be replaced: {macro_name} turns it on, {version} does \
                         not support it, and rounding would show other values"
                    ),
                    "Remove the truncate option from the macro in the reference design, or give \
                     the number a whole scale and fixed decimal format.",
                );
            }
            continue;
        }
        if enabled {
            match &mut downgrade.adapted.pool.objects_mut()[index] {
                Object::InputNumber(o) => o.options.truncate = false,
                Object::OutputNumber(o) => o.options.truncate = false,
                _ => continue,
            }
            let change = Change::new("options.truncate", true, false);
            downgrade.record(id, change, Exactness::Exact, REASON);
        }
        downgrade.clear_option(commands, TRUNCATE, Exactness::Exact, REASON);
        downgrade.note(
            id,
            Exactness::Exact,
            "Truncation is off; the displayed values have no fraction",
        );
    }
}

/// Whether a Macro can change the number's offset, scale, decimals or format.
fn scaling_may_change(view: &PoolView<'_>, text_box: &TextBox<'_>) -> bool {
    // These attributes follow the variable reference (and an Input Number's
    // limits); only the justification comes after them.
    view.commands_on(text_box.id, 0xAF).any(|command| {
        (text_box.variable_aid() + 1..text_box.justification_aid()).contains(&command.bytes[3])
    })
}

/// Restore the normal border and give transparent buttons the colour that is
/// visible through them.
pub(super) fn replace_button_options(downgrade: &mut Downgrade<'_>) {
    let mut plans = Vec::new();
    {
        let view = PoolView::new(&downgrade.adapted.pool);
        let transparent: BTreeMap<_, _> = view
            .pool
            .objects()
            .iter()
            .filter_map(|object| match object {
                Object::Button(button) if button.options.transparent_background => {
                    let (width, height) = (button.width.into(), button.height.into());
                    let area = Bounds {
                        width,
                        height,
                        ..Bounds::default()
                    };
                    Some((button.id.value(), area))
                }
                _ => None,
            })
            .collect();
        let colours =
            underlay::uniform_colours(&view, downgrade.design, downgrade.profile, &transparent);
        for (index, object) in view.pool.objects().iter().enumerate() {
            let Object::Button(button) = object else {
                continue;
            };
            let id = button.id.value();
            let background = transparent
                .contains_key(&id)
                .then(|| background_behind(&view, object, colours.get(&id).copied()));
            plans.push((index, id, background));
        }
    }
    for (index, id, background) in plans {
        for name in ["no_border", "suppress_border"] {
            restore_border(downgrade, index, id, name);
        }
        match background {
            Some(Ok(colour)) => fill_background(downgrade, index, id, colour),
            Some(Err(obstacle)) => refuse_transparency(downgrade, id, obstacle),
            None => {}
        }
    }
}

/// Why a transparent button cannot be filled with the colour behind it. Macros
/// that turn the transparency off are errors on these versions anyway.
enum Obstacle {
    Resized(u16),
    Recoloured(u16),
    Behind,
}

fn background_behind(
    view: &PoolView<'_>,
    object: &Object,
    colour: Option<u8>,
) -> Result<u8, Obstacle> {
    if let Some(macro_id) = underlay::resizing_macro(view, object) {
        return Err(Obstacle::Resized(macro_id));
    }
    let colour = colour.ok_or(Obstacle::Behind)?;
    match underlay::recolouring_macro(view, object, colour) {
        Some(macro_id) => Err(Obstacle::Recoloured(macro_id)),
        None => Ok(colour),
    }
}

fn refuse_transparency(downgrade: &mut Downgrade<'_>, id: u16, obstacle: Obstacle) {
    let name = |macro_id| downgrade.name("Macro", macro_id);
    let (reason, guidance) = match obstacle {
        Obstacle::Resized(macro_id) => (
            format!("{} can change the button's size", name(macro_id)),
            "Let the macro keep the button's size, or turn off the transparent background and \
             choose a background colour.",
        ),
        Obstacle::Recoloured(macro_id) => (
            format!(
                "{} can change the button's background colour",
                name(macro_id)
            ),
            "Remove the colour change from the macro, or turn off the transparent background and \
             choose a background colour.",
        ),
        Obstacle::Behind => (
            "what is behind the button is not one known colour everywhere it is shown".into(),
            "Turn off the transparent background and choose a background colour, or place the \
             button on an empty area of one colour.",
        ),
    };
    let message = format!("Transparent background cannot be replaced: {reason}");
    downgrade.refuse(id, message, guidance);
}

const BORDER_REASON: &str =
    "Hiding a button's border requires VT4; the terminal draws its normal border";
const FILL_REASON: &str =
    "Transparent buttons require VT4; the area behind the button has one colour";

fn note_border(downgrade: &mut Downgrade<'_>, id: u16) {
    let version = downgrade.terminal_version();
    let text = format!("The button has a border, because {version} always draws one");
    let known = downgrade.notes.get(&id);
    if !known.is_some_and(|notes| notes.iter().any(|(_, note)| *note == text)) {
        downgrade.note(id, Exactness::Approximate, text);
    }
}

fn restore_border(downgrade: &mut Downgrade<'_>, index: usize, id: u16, name: &str) {
    let Object::Button(button) = &mut downgrade.adapted.pool.objects_mut()[index] else {
        return;
    };
    let flag = match name {
        "no_border" => &mut button.options.no_border,
        _ => &mut button.options.suppress_border,
    };
    if !std::mem::take(flag) {
        return;
    }
    downgrade.record(
        id,
        Change::new(&format!("options.{name}"), true, false),
        Exactness::Approximate,
        BORDER_REASON,
    );
    note_border(downgrade, id);
}

fn fill_background(downgrade: &mut Downgrade<'_>, index: usize, id: u16, colour: u8) {
    let Object::Button(button) = &mut downgrade.adapted.pool.objects_mut()[index] else {
        return;
    };
    button.options.transparent_background = false;
    let original = std::mem::replace(&mut button.background_colour, colour);
    let change = Change::new("options.transparent_background", true, false);
    downgrade.record(id, change, Exactness::Exact, FILL_REASON);
    if original != colour {
        let change = Change::new("background_colour", original, colour);
        downgrade.record(id, change, Exactness::Exact, FILL_REASON);
    }
    downgrade.note(
        id,
        Exactness::Exact,
        format!("The transparent background is filled with colour {colour}, as behind the button"),
    );
}
