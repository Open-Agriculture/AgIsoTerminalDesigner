//! Vertical middle and bottom justification on terminals that only know top.
//!
//! The box starts where the first line of the text is and keeps its bottom
//! edge, so top justification shows the text at the same place.

use super::{object_refs_mut, underlay, Change, Downgrade};
use crate::{
    layout_containment::Bounds,
    terminal::{
        report::{ChangeKind, Exactness},
        text_fit::{
            pool_view::{MacroCommand, PoolView},
            texts::{self, Content, Difference, Layout, TextBox, TRANSPARENT},
        },
        ReferenceDesign,
    },
};
use ag_iso_stack::object_pool::{
    object::{Object, VtString},
    object_attributes::{Alignment, VerticalAlignment},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A replacement for one text box, or why there is none.
enum Plan {
    /// Only the justification changes; `detail` says what that means.
    Top {
        exactness: Exactness,
        detail: String,
    },
    /// The box also moves down by `distance` and loses as much height.
    /// `difference` is what the terminal shows differently, if anything.
    Move {
        distance: u16,
        difference: Option<String>,
    },
    Refused {
        reason: String,
        guidance: &'static str,
    },
}

struct Planned {
    /// Position of the text box in the pool.
    index: usize,
    id: u16,
    alignment: VerticalAlignment,
    plan: Plan,
    commands: Vec<CommandEdit>,
}

/// A Macro command that has to follow the replacement.
struct CommandEdit {
    macro_id: u16,
    address: (usize, usize),
    bytes: Vec<u8>,
    change: Change,
}

const USE_TOP: &str = "In the reference design, use top justification and a box that is as high \
                       as its text.";
const SAME_LINES: &str = "Give all texts of this object the same number of lines, or use top \
                          justification in the reference design.";
const SAME_SIZE: &str =
    "Let the macro keep the size and font that the text is centred for, or use \
                         top justification in the reference design.";
const SAME_BACKGROUND: &str = "Make the object's background transparent, or use top justification \
                               and a box that is as high as its text in the reference design.";

pub(super) fn replace_vertical_alignment(downgrade: &mut Downgrade<'_>) {
    let mut plans = Vec::new();
    {
        let view = PoolView::new(&downgrade.adapted.pool);
        let placements = Placements::new(&view, downgrade.design);
        let planner = Planner {
            view: &view,
            placements: &placements,
            downgrade,
        };
        for (index, object) in view.pool.objects().iter().enumerate() {
            let Some(text_box) = TextBox::of(object) else {
                continue;
            };
            if let Some(plan) = planner.plan(&text_box) {
                plans.push(Planned {
                    index,
                    id: text_box.id,
                    alignment: text_box.justification.vertical,
                    plan,
                    commands: Vec::new(),
                });
            }
        }
        planner.check_backgrounds(&mut plans);
        for planned in &mut plans {
            if let Some(text_box) = TextBox::of(&view.pool.objects()[planned.index]) {
                planned.commands = match planned.plan {
                    Plan::Refused { .. } => continue,
                    Plan::Top { .. } => command_edits(&view, &text_box, 0),
                    Plan::Move { distance, .. } => command_edits(&view, &text_box, distance),
                };
            }
        }
    }
    let mut edits = BTreeMap::new();
    for planned in plans {
        apply(downgrade, planned, &mut edits);
    }
    downgrade.rewrite_commands(edits);
}

fn alignment_name(alignment: VerticalAlignment) -> &'static str {
    match alignment {
        VerticalAlignment::Top => "top",
        VerticalAlignment::Middle => "middle",
        VerticalAlignment::Bottom => "bottom",
        VerticalAlignment::Reserved => "reserved",
    }
}

/// Where the first line starts below the top of the box from VT4 on. Text
/// higher than its box starts above it.
fn text_offset(layout: &Layout, alignment: VerticalAlignment) -> i32 {
    let free = i32::from(layout.height) - layout.text_height();
    match alignment {
        VerticalAlignment::Middle => free / 2,
        VerticalAlignment::Bottom => free,
        VerticalAlignment::Top | VerticalAlignment::Reserved => 0,
    }
}

/// Where each object is shown.
struct Placements {
    /// Owner position in the pool and position in its child list, by child.
    positioned: HashMap<u16, Vec<(usize, usize)>>,
    /// A pointer or list that shows the object without a position to change.
    unpositioned: HashMap<u16, (&'static str, u16)>,
}

impl Placements {
    fn new(view: &PoolView<'_>, design: &ReferenceDesign<'_>) -> Self {
        let mut placements = Self {
            positioned: HashMap::new(),
            unpositioned: HashMap::new(),
        };
        for (index, object) in view.pool.objects().iter().enumerate() {
            let refs = crate::operations::object_refs(object).unwrap_or_default();
            for (position, child) in refs.iter().enumerate() {
                placements
                    .positioned
                    .entry(child.id.value())
                    .or_default()
                    .push((index, position));
            }
            placements.add_unpositioned(view, design, object);
        }
        placements
    }

    fn add_unpositioned(
        &mut self,
        view: &PoolView<'_>,
        design: &ReferenceDesign<'_>,
        object: &Object,
    ) {
        let id = object.id().value();
        let (kind, targets) = match object {
            Object::ObjectPointer(o) => ("Object Pointer", vec![o.value]),
            Object::ExternalObjectPointer(o) => {
                ("External Object Pointer", vec![o.default_object_id])
            }
            Object::InputList(o) => ("Input List", o.list_items.clone()),
            Object::OutputList(o) => ("Output List", o.list_items.clone()),
            Object::Animation(_) => ("Animation", Vec::new()),
            Object::WindowMask(o) => ("Window Mask", o.objects.clone()),
            _ => return,
        };
        // Change Numeric Value on a list or Animation selects an index, not
        // an object.
        let points = matches!(
            object,
            Object::ObjectPointer(_) | Object::ExternalObjectPointer(_)
        );
        let from_values = view.commands_on(id, 0xA8).filter(|_| points);
        let from_lists = view.commands_on(id, 0xB1);
        let targets = targets
            .into_iter()
            .filter_map(|target| target.0.map(|id| id.value()))
            .chain(
                design
                    .allowed_references
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .copied(),
            )
            .chain(
                from_values
                    .chain(from_lists)
                    .map(|command| command.u16_at(4)),
            );
        for target in targets {
            self.unpositioned.entry(target).or_insert((kind, id));
        }
    }
}

struct Planner<'a> {
    view: &'a PoolView<'a>,
    placements: &'a Placements,
    downgrade: &'a Downgrade<'a>,
}

impl Planner<'_> {
    fn plan(&self, text_box: &TextBox<'_>) -> Option<Plan> {
        let alignment = text_box.justification.vertical;
        if alignment == VerticalAlignment::Reserved {
            return None;
        }
        // A Macro that sets the same alignment again follows the replacement.
        let other = self
            .view
            .attribute_changes(text_box.id, text_box.justification_aid())
            .find(|command| Alignment::from(command.bytes[4]).vertical != alignment);
        if let Some(command) = other {
            return Some(Plan::Refused {
                reason: format!(
                    "{} changes the vertical justification at runtime",
                    self.macro_name(command.macro_id)
                ),
                guidance: "Remove vertical justification from the macro in the reference design.",
            });
        }
        if alignment == VerticalAlignment::Top {
            return None;
        }
        Some(self.plan_alignment(text_box, alignment))
    }

    fn plan_alignment(&self, text_box: &TextBox<'_>, alignment: VerticalAlignment) -> Plan {
        // Hyphen wrapping is off by now, on this terminal and in this pool.
        let Some(layouts) = texts::layouts(self.view, text_box, false) else {
            return Plan::Refused {
                reason: "the height of its text is unknown, because its font has no fixed size or \
                         its text cannot be read"
                    .into(),
                guidance: "Give the object a font with a fixed size and text in that font's \
                           character set.",
            };
        };
        let current = &layouts.layouts[0];
        let distance = text_offset(current, alignment);
        let varying = layouts
            .layouts
            .iter()
            .find(|layout| text_offset(layout, alignment) != distance);
        let name = alignment_name(alignment);
        if distance <= 0 {
            return self.plan_without_move(text_box, &layouts, varying.is_some());
        }
        if let Some(layout) = varying {
            return self.varying(layout, current, name);
        }
        if !layouts.complete {
            return Plan::Refused {
                reason: "a macro sets a font or text whose height is unknown".into(),
                guidance: SAME_SIZE,
            };
        }
        let distance = distance.unsigned_abs() as u16;
        if let Some((kind, id)) = self.placements.unpositioned.get(&text_box.id) {
            return Plan::Refused {
                reason: format!(
                    "{} shows the object without a position of its own to move",
                    self.downgrade.name(kind, *id)
                ),
                guidance: USE_TOP,
            };
        }
        let Some(placements) = self.placements.positioned.get(&text_box.id) else {
            return Plan::Top {
                exactness: Exactness::Approximate,
                detail: "the object is not placed anywhere, so there is no position to adapt"
                    .into(),
            };
        };
        if text_box.is_input() && self.downgrade.profile.touchscreen != Some(false) {
            return Plan::Refused {
                reason: if self.downgrade.profile.touchscreen.is_some() {
                    "moving the input would move the area that operators touch".into()
                } else {
                    "moving the input would move the area that operators touch, and it is not \
                     known whether this terminal has a touchscreen"
                        .into()
                },
                guidance: USE_TOP,
            };
        }
        if self.leaves_range(text_box.id, placements, distance) {
            return Plan::Refused {
                reason: format!(
                    "moving the object {distance} px down exceeds the largest position"
                ),
                guidance: "Place the object inside its parent in the reference design.",
            };
        }
        let difference = if text_box.is_input() {
            Some("the input field is smaller".to_owned())
        } else if self.may_rewrap(text_box, current) {
            Some(format!(
                "runtime text with another number of lines is not aligned to the {name}"
            ))
        } else {
            None
        };
        Plan::Move {
            distance,
            difference,
        }
    }

    /// Text that fills its box needs no move.
    fn plan_without_move(
        &self,
        text_box: &TextBox<'_>,
        layouts: &texts::Layouts,
        varies: bool,
    ) -> Plan {
        let current = &layouts.layouts[0];
        let name = alignment_name(text_box.justification.vertical);
        let (exactness, detail) = if current.text_height() > i32::from(current.height) {
            (
                Exactness::Approximate,
                "the text is higher than its box, so another part of it is cut off".to_owned(),
            )
        } else if varies || !layouts.complete || self.may_rewrap(text_box, current) {
            (
                Exactness::Approximate,
                format!(
                    "the current text fills its box, but runtime text of another height is not \
                     aligned to the {name}"
                ),
            )
        } else {
            (
                Exactness::Exact,
                "the text fills the height of its box".to_owned(),
            )
        };
        Plan::Top { exactness, detail }
    }

    /// Explain which Macro makes the text start at another height.
    fn varying(&self, layout: &Layout, current: &Layout, name: &str) -> Plan {
        let (reason, guidance) = match layout.difference {
            Some(Difference::Text(id)) => (
                format!(
                    "{} sets text with {} instead of {}, which moves its {name}",
                    self.macro_name(id),
                    line_count(layout.text.len()),
                    line_count(current.text.len())
                ),
                SAME_LINES,
            ),
            Some(Difference::Wrapping(id)) => (
                format!("{} changes how the text wraps", self.macro_name(id)),
                SAME_LINES,
            ),
            Some(Difference::Size(id)) => (
                format!(
                    "{} changes the size to {}×{}, which moves the {name}",
                    self.macro_name(id),
                    layout.width,
                    layout.height
                ),
                SAME_SIZE,
            ),
            Some(Difference::Font(id)) => (
                format!(
                    "{} changes the font, which moves the {name}",
                    self.macro_name(id)
                ),
                SAME_SIZE,
            ),
            None => ("its text changes height at runtime".to_owned(), SAME_LINES),
        };
        Plan::Refused { reason, guidance }
    }

    /// Whether text that is not known yet can wrap to another number of lines.
    fn may_rewrap(&self, text_box: &TextBox<'_>, current: &Layout) -> bool {
        let Content::Text { value, .. } = text_box.content else {
            return false;
        };
        // More than one line in the text itself: the next one can have fewer.
        if text_box.changes_at_runtime() && current.text.len() > 1 {
            return true;
        }
        if !text_box.may_wrap(self.view) {
            return false;
        }
        text_box.changes_at_runtime() || self.capacity_lines(value, current) > current.text.len()
    }

    /// Lines needed when every stored character of the string is in use.
    fn capacity_lines(&self, value: &VtString, layout: &Layout) -> usize {
        let version = self.downgrade.profile.vt_version();
        let columns = usize::from(layout.width / u16::from(layout.cell.width())).max(1);
        texts::capacity(value, version).div_ceil(columns)
    }

    /// Whether a moved position does not fit the pool format.
    fn leaves_range(&self, id: u16, placements: &[(usize, usize)], distance: u16) -> bool {
        let fits = |y: i16| i32::from(y) + i32::from(distance) <= i32::from(i16::MAX);
        !placements.iter().all(|(owner, position)| {
            crate::operations::object_refs(&self.view.pool.objects()[*owner])
                .and_then(|refs| refs.get(*position))
                .is_some_and(|child| fits(child.offset.y))
        }) || !self
            .view
            .moves_of(id)
            .filter(|command| command.bytes[0] == 0xB4)
            .all(|command| fits(command.u16_at(7) as i16))
    }

    /// Refuse moves that uncover something other than the box's own colour.
    fn check_backgrounds(&self, plans: &mut [Planned]) {
        let mut strips = BTreeMap::new();
        let mut own_colours = BTreeMap::new();
        for planned in plans.iter() {
            let Plan::Move { distance, .. } = planned.plan else {
                continue;
            };
            let Some(text_box) = TextBox::of(&self.view.pool.objects()[planned.index]) else {
                continue;
            };
            let colours = self.painted_colours(&text_box);
            if colours.as_ref().is_some_and(BTreeSet::is_empty) {
                continue;
            }
            let width = texts::sizes(self.view, &text_box)
                .into_iter()
                .map(|((width, _), _)| width)
                .max()
                .unwrap_or(text_box.width);
            strips.insert(
                planned.id,
                Bounds {
                    width: width.into(),
                    height: distance.into(),
                    ..Bounds::default()
                },
            );
            own_colours.insert(planned.id, colours);
        }
        let behind = underlay::uniform_colours(
            self.view,
            self.downgrade.design,
            self.downgrade.profile,
            &strips,
        );
        for planned in plans {
            let Some(own) = own_colours.get(&planned.id) else {
                continue;
            };
            let same = match (own, behind.get(&planned.id)) {
                (Some(own), Some(behind)) => own.iter().all(|colour| colour == behind),
                _ => false,
            };
            if !same {
                planned.plan = Plan::Refused {
                    reason: "the object's own background would no longer cover the area above the \
                             text, and what is behind it is not known to be the same colour"
                        .into(),
                    guidance: SAME_BACKGROUND,
                };
            }
        }
    }

    /// Colours the box can paint behind its text; empty when it is always
    /// transparent and `None` when it flashes or its font is unknown.
    fn painted_colours(&self, text_box: &TextBox<'_>) -> Option<BTreeSet<u8>> {
        let opaque = !text_box.transparent
            || self
                .view
                .attribute_changes(text_box.id, text_box.options_aid())
                .any(|command| command.bytes[4] & TRANSPARENT == 0);
        if !opaque {
            return Some(BTreeSet::new());
        }
        let from_attributes = self
            .view
            .attribute_changes(text_box.id, TextBox::BACKGROUND_AID)
            .map(|command| command.bytes[4]);
        let backgrounds = self
            .view
            .commands_on(text_box.id, 0xA7)
            .map(|command| command.bytes[3])
            .chain(from_attributes)
            .chain([text_box.background]);
        let fonts = texts::fonts(self.view, text_box)?;
        if fonts.iter().any(|font| font.style.flashing_inverted) {
            return None;
        }
        // An inverted font swaps the font and background colours.
        let mut colours = BTreeSet::new();
        if fonts.iter().any(|font| font.style.inverted) {
            colours.extend(fonts.iter().map(|font| font.colour));
        }
        if fonts.iter().any(|font| !font.style.inverted) {
            colours.extend(backgrounds);
        }
        Some(colours)
    }

    fn macro_name(&self, id: u16) -> String {
        self.downgrade.name("Macro", id)
    }
}

fn line_count(lines: usize) -> String {
    format!("{lines} line{}", if lines == 1 { "" } else { "s" })
}

fn apply(
    downgrade: &mut Downgrade<'_>,
    planned: Planned,
    edits: &mut BTreeMap<(usize, usize), Vec<u8>>,
) {
    let Planned {
        index,
        id,
        alignment,
        plan,
        commands,
    } = planned;
    let name = alignment_name(alignment);
    let (distance, exactness, detail) = match plan {
        Plan::Refused { reason, guidance } => {
            let message = if alignment == VerticalAlignment::Top {
                format!("Vertical justification cannot be replaced: {reason}")
            } else {
                format!("Vertical {name} justification cannot be replaced: {reason}")
            };
            downgrade.refuse(id, message, guidance);
            return;
        }
        Plan::Top { exactness, detail } => (0, exactness, detail),
        Plan::Move {
            distance,
            difference,
        } => {
            let start = format!("the box starts {distance} px lower, where the text is");
            match difference {
                Some(difference) => (
                    distance,
                    Exactness::Approximate,
                    format!("{start}; {difference}"),
                ),
                None => (distance, Exactness::Exact, start),
            }
        }
    };
    let reason = format!(
        "{} has no vertical justification; {detail}",
        downgrade.terminal_version()
    );
    let Some((original, height)) =
        set_top(&mut downgrade.adapted.pool.objects_mut()[index], distance)
    else {
        return;
    };
    let change = |property: &str, original: Value, adapted: Value| Change {
        property: property.to_owned(),
        original,
        adapted,
        kind: ChangeKind::Presentation,
    };
    let value = |alignment| serde_json::to_value(alignment).unwrap_or_default();
    downgrade.record(
        id,
        change(
            "justification.vertical",
            value(original),
            value(VerticalAlignment::Top),
        ),
        exactness,
        &reason,
    );
    if distance > 0 {
        let height = change("height", height.into(), (height - distance).into());
        downgrade.record(id, height, exactness, &reason);
        move_placements(downgrade, id, distance, exactness, &reason);
    }
    for command in commands {
        downgrade.record(command.macro_id, command.change, exactness, &reason);
        edits.insert(command.address, command.bytes);
    }
    downgrade.note(
        id,
        exactness,
        format!("Vertical {name} justification is replaced by top justification: {detail}"),
    );
}

/// Returns the original justification and height.
fn set_top(object: &mut Object, distance: u16) -> Option<(VerticalAlignment, u16)> {
    let (justification, height) = match object {
        Object::InputString(o) => (&mut o.justification, &mut o.height),
        Object::OutputString(o) => (&mut o.justification, &mut o.height),
        Object::InputNumber(o) => (&mut o.justification, &mut o.height),
        Object::OutputNumber(o) => (&mut o.justification, &mut o.height),
        _ => return None,
    };
    let original = (justification.vertical, *height);
    justification.vertical = VerticalAlignment::Top;
    *height = height.saturating_sub(distance);
    Some(original)
}

fn move_placements(
    downgrade: &mut Downgrade<'_>,
    id: u16,
    distance: u16,
    exactness: Exactness,
    reason: &str,
) {
    for owner in 0..downgrade.adapted.pool.objects().len() {
        let owner_id = downgrade.adapted.pool.objects()[owner].id().value();
        let mut moved = Vec::new();
        for (position, child) in object_refs_mut(&mut downgrade.adapted.pool, owner)
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(_, child)| child.id.value() == id)
        {
            let original = child.offset.y;
            child.offset.y = original.saturating_add_unsigned(distance);
            moved.push((position, original, child.offset.y));
        }
        for (position, original, adapted) in moved {
            let property = format!("object_refs[{position}].offset.y");
            let change = Change::new(&property, original, adapted);
            downgrade.record(owner_id, change, exactness, reason);
        }
    }
}

/// Keep Macros that place, resize or justify the box in step with it when it
/// starts `distance` lower.
fn command_edits(view: &PoolView<'_>, text_box: &TextBox<'_>, distance: u16) -> Vec<CommandEdit> {
    let mut edits = Vec::new();
    let mut edit = |command: &MacroCommand<'_>, at: usize, value: u16, change: Change| {
        if command.u16_at(at) == value {
            return;
        }
        let mut bytes = command.bytes.to_vec();
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
        edits.push(CommandEdit {
            macro_id: command.macro_id,
            address: (command.object_index, command.position),
            bytes,
            change,
        });
    };
    for command in view.moves_of(text_box.id) {
        // Change Child Location is relative and needs no change.
        if command.bytes[0] == 0xB4 {
            let original = command.u16_at(7) as i16;
            let y = original.saturating_add_unsigned(distance);
            let change = Change::operand(command.position, "y", original, y);
            edit(command, 7, y as u16, change);
        }
    }
    let sizes = view.commands_on(text_box.id, 0xA6);
    let sizes = sizes.map(|command| (command, 5, "height"));
    let heights = view.attribute_changes(text_box.id, TextBox::HEIGHT_AID);
    let heights = heights.map(|command| (command, 4, "value"));
    for (command, at, operand) in sizes.chain(heights) {
        let original = command.u16_at(at);
        let height = original.saturating_sub(distance);
        let change = Change::operand(command.position, operand, original, height);
        edit(command, at, height, change);
    }
    for command in view.attribute_changes(text_box.id, text_box.justification_aid()) {
        let original = command.bytes[4];
        let top = u8::from(Alignment {
            vertical: VerticalAlignment::Top,
            ..Alignment::from(original)
        });
        let change = Change::operand(command.position, "value", original, top);
        let value = u16::from_le_bytes([top, command.bytes[5]]);
        edit(command, 4, value, change);
    }
    edits
}
