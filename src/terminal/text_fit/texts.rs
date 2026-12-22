//! What a text object can show: its current value and everything the pool's
//! own Macros can change.

use super::pool_view::{MacroCommand, PoolView};
use crate::{
    output_string_rendering::fixed_lines,
    terminal::font_mode::{switches_mode, FontMode},
};
use ag_iso_stack::object_pool::{
    object::{FontAttributes, Object, VtString},
    object_attributes::{
        Alignment, FontSize, FontStyle, FontType, FormatType, NonProportionalFontSize,
        NumberOptions,
    },
    vt_version::VtVersion,
    NullableObjectId, ObjectType,
};

/// Option bits of the string and number objects, as Macros write them.
pub(in crate::terminal) const TRANSPARENT: u8 = 0x01;
pub(in crate::terminal) const AUTO_WRAP: u8 = 0x02;
pub(in crate::terminal) const WRAP_ON_HYPHEN: u8 = 0x04;
pub(in crate::terminal) const TRUNCATE: u8 = 0x08;

/// The shared properties of the four objects that show text in a box.
#[derive(Clone, Copy)]
pub(in crate::terminal) struct TextBox<'a> {
    pub id: u16,
    pub object_type: ObjectType,
    pub width: u16,
    pub height: u16,
    pub background: u8,
    pub transparent: bool,
    pub font: NullableObjectId,
    pub variable: NullableObjectId,
    pub justification: Alignment,
    pub content: Content<'a>,
}

#[derive(Clone, Copy)]
pub(in crate::terminal) enum Content<'a> {
    Text {
        value: &'a VtString,
        wrap: bool,
        wrap_on_hyphen: bool,
    },
    Number {
        value: u32,
        /// Raw minimum and maximum of an Input Number.
        limits: Option<(u32, u32)>,
        format: NumberFormat,
    },
}

#[derive(Clone, Copy)]
pub(in crate::terminal) struct NumberFormat {
    pub offset: i32,
    pub scale: f32,
    pub decimals: u8,
    pub format: FormatType,
    pub options: NumberOptions,
}

impl<'a> TextBox<'a> {
    pub const WIDTH_AID: u8 = 1;
    pub const HEIGHT_AID: u8 = 2;
    pub const BACKGROUND_AID: u8 = 3;
    pub const FONT_AID: u8 = 4;

    pub fn of(object: &'a Object) -> Option<Self> {
        // The four types name these properties alike without sharing a type.
        macro_rules! text_box {
            ($object:ident, $content:expr) => {
                Self {
                    id: $object.id.value(),
                    object_type: object.object_type(),
                    width: $object.width,
                    height: $object.height,
                    background: $object.background_colour,
                    transparent: $object.options.transparent,
                    font: $object.font_attributes,
                    variable: $object.variable_reference,
                    justification: $object.justification,
                    content: $content,
                }
            };
        }
        macro_rules! text {
            ($object:ident) => {
                Content::Text {
                    value: &$object.value,
                    wrap: $object.options.auto_wrap,
                    wrap_on_hyphen: $object.options.wrap_on_hyphen,
                }
            };
        }
        macro_rules! number {
            ($object:ident, $limits:expr) => {
                Content::Number {
                    value: $object.value,
                    limits: $limits,
                    format: NumberFormat {
                        offset: $object.offset,
                        scale: $object.scale,
                        decimals: $object.nr_of_decimals,
                        format: $object.format,
                        options: $object.options,
                    },
                }
            };
        }
        Some(match object {
            Object::InputString(o) => text_box!(o, text!(o)),
            Object::OutputString(o) => text_box!(o, text!(o)),
            Object::InputNumber(o) => {
                text_box!(o, number!(o, Some((o.min_value, o.max_value))))
            }
            Object::OutputNumber(o) => text_box!(o, number!(o, None)),
            _ => return None,
        })
    }

    pub fn is_number(&self) -> bool {
        matches!(self.content, Content::Number { .. })
    }

    pub fn is_input(&self) -> bool {
        matches!(
            self.object_type,
            ObjectType::InputString | ObjectType::InputNumber
        )
    }

    // Attribute IDs from ISO 11783-6 Annex B. An Input String has one more
    // reference (Input Attributes) before its options than the other types.
    pub fn options_aid(&self) -> u8 {
        5 + u8::from(self.object_type == ObjectType::InputString)
    }

    pub fn variable_aid(&self) -> u8 {
        6 + u8::from(self.object_type == ObjectType::InputString)
    }

    pub fn justification_aid(&self) -> u8 {
        match self.object_type {
            ObjectType::InputString => 8,
            ObjectType::OutputNumber => 11,
            ObjectType::InputNumber => 13,
            _ => 7,
        }
    }

    /// The objects whose value this box shows: itself or its variable, and
    /// variables that Macros select. Each comes with the selecting Macro.
    pub fn value_objects(&self, view: &PoolView<'_>) -> Vec<(u16, Option<u16>)> {
        let own = |variable: Option<u16>| variable.unwrap_or(self.id);
        let mut objects = vec![(own(self.variable.0.map(|id| id.value())), None)];
        for command in view.attribute_changes(self.id, self.variable_aid()) {
            let variable = Some(command.u16_at(4)).filter(|id| *id != u16::MAX);
            objects.push((own(variable), Some(command.macro_id)));
        }
        if !objects.iter().any(|(id, _)| *id == self.id) {
            // Changing the box itself has no effect while a variable is
            // shown, but the Macro states an intended text.
            objects.push((self.id, None));
        }
        objects
    }

    /// Whether the text wraps, now or after a Macro ran.
    pub fn may_wrap(&self, view: &PoolView<'_>) -> bool {
        matches!(self.content, Content::Text { wrap: true, .. })
            || matches!(self.content, Content::Text { .. })
                && view
                    .attribute_changes(self.id, self.options_aid())
                    .any(|command| command.bytes[4] & AUTO_WRAP != 0)
    }

    /// Whether the ECU replaces this text at runtime by design.
    pub fn changes_at_runtime(&self) -> bool {
        self.variable.0.is_some() || self.is_input()
    }
}

/// Where a known text comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::terminal) enum Source {
    Current,
    Macro(u16),
    Minimum,
    Maximum,
}

impl Source {
    pub fn macro_id(self) -> Option<u16> {
        match self {
            Self::Macro(id) => Some(id),
            _ => None,
        }
    }
}

/// The font an object uses now or after a Macro ran.
#[derive(Clone, Copy)]
pub(in crate::terminal) struct FontState {
    /// `None` for proportional and undefined sizes.
    pub size: Option<NonProportionalFontSize>,
    pub font_type: FontType,
    pub style: FontStyle,
    pub colour: u8,
    pub macro_id: Option<u16>,
}

pub(super) fn fixed_size(value: u8) -> Option<NonProportionalFontSize> {
    crate::terminal::profile::FIXED_FONT_SIZES
        .into_iter()
        .find(|size| u8::from(*size) == value)
}

/// A size that a command writes, or `None` when it is, or can be, a height.
pub(super) fn size_in_mode(mode: FontMode, value: u8) -> Option<NonProportionalFontSize> {
    match mode.for_size(value.into()) {
        FontMode::Fixed => fixed_size(value),
        FontMode::Proportional | FontMode::Unknown => None,
    }
}

/// Whether some Macro makes a fixed font proportional, or the reverse.
pub(super) fn switches_font_mode(view: &PoolView<'_>, font: &FontAttributes) -> bool {
    let id = font.id.value();
    [0xAA, 0xAF]
        .into_iter()
        .flat_map(|code| view.commands_on(id, code))
        .any(|command| switches_mode(command.bytes, font))
}

/// Every font the box can use, the current one first. `None` when a Font
/// Attributes object is missing.
pub(in crate::terminal) fn fonts(
    view: &PoolView<'_>,
    text_box: &TextBox<'_>,
) -> Option<Vec<FontState>> {
    let mut states = Vec::new();
    let current = std::iter::once((text_box.font, None));
    let selected = view
        .attribute_changes(text_box.id, TextBox::FONT_AID)
        .map(|command| (command.u16_at(4).into(), Some(command.macro_id)));
    for (id, macro_id) in current.chain(selected) {
        let Object::FontAttributes(font) = view.resolve(id)? else {
            return None;
        };
        let base = FontState {
            size: match font.font_size {
                FontSize::NonProportional(size) => Some(size),
                FontSize::Proportional(_) => None,
            },
            font_type: font.font_type,
            style: font.font_style,
            colour: font.font_colour,
            macro_id,
        };
        states.push(base);
        let id = font.id.value();
        let mode = if switches_font_mode(view, font) {
            FontMode::Unknown
        } else {
            FontMode::stored(font)
        };
        states.extend(view.commands_on(id, 0xAA).map(|command| {
            let style = FontStyle::from(command.bytes[6]);
            FontState {
                size: fixed_size(command.bytes[4]).filter(|_| !style.proportional),
                font_type: FontType::from(command.bytes[5]),
                style,
                colour: command.bytes[3],
                macro_id: Some(command.macro_id),
            }
        }));
        states.extend(view.commands_on(id, 0xAF).filter_map(|command| {
            let mut state = FontState {
                macro_id: Some(command.macro_id),
                ..base
            };
            let value = command.bytes[4];
            match command.bytes[3] {
                1 => state.colour = value,
                2 => state.size = size_in_mode(mode, value),
                3 => state.font_type = FontType::from(value),
                4 => {
                    state.style = FontStyle::from(value);
                    state.size = state.size.filter(|_| !state.style.proportional);
                }
                _ => return None,
            }
            Some(state)
        }));
    }
    Some(states)
}

/// The string values a box can show. A value is `None` when its String
/// Variable is missing.
pub(in crate::terminal) fn strings(
    view: &PoolView<'_>,
    text_box: &TextBox<'_>,
) -> Vec<(Option<VtString>, Source)> {
    let Content::Text { value: own, .. } = text_box.content else {
        return Vec::new();
    };
    let objects = text_box.value_objects(view);
    let source = |macro_id: Option<u16>| macro_id.map_or(Source::Current, Source::Macro);
    let mut values = Vec::new();
    for (index, (id, macro_id)) in objects.iter().enumerate() {
        // The last entry can be the box's own value behind a variable.
        if index == 0 || macro_id.is_some() {
            let value = if *id == text_box.id {
                Some(own.clone())
            } else {
                match view.get(*id) {
                    Some(Object::StringVariable(variable)) => Some(variable.value.clone()),
                    _ => None,
                }
            };
            values.push((value, source(*macro_id)));
        }
    }
    for (id, _) in objects {
        values.extend(view.commands_on(id, 0xB3).map(|command| {
            let encoded_bytes = command.string_bytes().to_vec();
            (
                Some(VtString::Encoded { encoded_bytes }),
                Source::Macro(command.macro_id),
            )
        }));
    }
    values
}

/// The formatted numbers a box can show.
pub(in crate::terminal) fn numbers(
    view: &PoolView<'_>,
    text_box: &TextBox<'_>,
) -> Vec<(String, Source)> {
    let Content::Number {
        value: own,
        limits,
        format,
    } = text_box.content
    else {
        return Vec::new();
    };
    let objects = text_box.value_objects(view);
    let mut values = Vec::new();
    for (index, (id, macro_id)) in objects.iter().enumerate() {
        if index == 0 || macro_id.is_some() {
            // A missing Number Variable shows the box's own value.
            let value = match view.get(*id) {
                Some(Object::NumberVariable(variable)) => variable.value,
                _ => own,
            };
            values.push((value, macro_id.map_or(Source::Current, Source::Macro)));
        }
    }
    for (id, _) in objects {
        values.extend(
            view.commands_on(id, 0xA8)
                .map(|command| (command.value(), Source::Macro(command.macro_id))),
        );
    }
    if let Some((minimum, maximum)) = limits {
        values.push((minimum, Source::Minimum));
        values.push((maximum, Source::Maximum));
    }
    values
        .into_iter()
        .map(|(raw, source)| {
            let text = crate::object_rendering::format_number(
                raw,
                format.offset,
                format.scale,
                format.decimals,
                format.format,
                format.options,
            );
            (text, source)
        })
        .collect()
}

/// Characters a string can hold at runtime: the length stored in the pool.
/// Edited text is stored as one byte per character before VT4 and as UTF-16
/// from VT4 on.
pub(in crate::terminal) fn capacity(value: &VtString, version: VtVersion) -> usize {
    match value {
        VtString::Encoded { encoded_bytes } if is_wide(encoded_bytes) => {
            (encoded_bytes.len() - 2) / 2
        }
        VtString::Encoded { encoded_bytes } => encoded_bytes.len(),
        VtString::Text(text) if version < VtVersion::Version4 => text.chars().count(),
        VtString::Text(text) => text.encode_utf16().count(),
    }
}

/// Characters of the text a box shows from its variable, or as its own.
/// `None` without a readable String Variable.
pub(in crate::terminal) fn runtime_capacity(
    view: &PoolView<'_>,
    text_box: &TextBox<'_>,
    version: VtVersion,
) -> Option<usize> {
    Some(capacity(shown_value(view, text_box)?, version))
}

/// The string a box shows: its variable's or its own.
pub(super) fn shown_value<'a>(view: &PoolView<'a>, text_box: &TextBox<'a>) -> Option<&'a VtString> {
    let Content::Text { value: own, .. } = text_box.content else {
        return None;
    };
    match (text_box.variable.0, view.resolve(text_box.variable)) {
        (None, _) => Some(own),
        (_, Some(Object::StringVariable(variable))) => Some(&variable.value),
        _ => None,
    }
}

/// Bytes a string takes in the exported pool. The terminal does not accept
/// longer text for it.
pub(super) fn stored_length(value: &VtString, version: VtVersion) -> usize {
    match value {
        VtString::Encoded { encoded_bytes } => encoded_bytes.len(),
        VtString::Text(_) if version < VtVersion::Version4 => capacity(value, version),
        VtString::Text(_) => value.wire_bytes().len(),
    }
}

/// Whether string bytes hold UTF-16LE text, marked by a byte order mark.
pub(in crate::terminal) fn is_wide(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xFE])
}

/// One combination of size, font and text, with the Macro behind the first
/// value that differs from the current one.
pub(in crate::terminal) struct Layout {
    pub width: u16,
    pub height: u16,
    pub cell: NonProportionalFontSize,
    pub text: Vec<Vec<char>>,
    pub difference: Option<Difference>,
}

impl Layout {
    pub fn text_height(&self) -> i32 {
        self.text.len() as i32 * i32::from(self.cell.height())
    }
}

/// What a Macro changes compared to the current presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::terminal) enum Difference {
    Font(u16),
    Size(u16),
    Wrapping(u16),
    Text(u16),
}

/// The presentations of a box that are known from the pool.
pub(in crate::terminal) struct Layouts {
    /// The current presentation comes first.
    pub layouts: Vec<Layout>,
    /// Whether every font size and text could be determined.
    pub complete: bool,
}

/// Lay out every combination of the box's known sizes, fonts and texts with
/// `wrap_on_hyphen` as given. Numbers always take one line. `None` when the
/// current presentation cannot be determined.
pub(in crate::terminal) fn layouts(
    view: &PoolView<'_>,
    text_box: &TextBox<'_>,
    wrap_on_hyphen: bool,
) -> Option<Layouts> {
    let fonts = fonts(view, text_box)?;
    let sizes = sizes(view, text_box);
    let (values, wraps) = match text_box.content {
        Content::Number { .. } => (
            vec![(Some(VtString::default()), Source::Current)],
            vec![(false, None)],
        ),
        Content::Text { wrap, .. } => {
            let mut wraps = vec![(wrap, None)];
            wraps.extend(
                view.attribute_changes(text_box.id, text_box.options_aid())
                    .map(|command| (command.bytes[4] & AUTO_WRAP != 0, Some(command.macro_id))),
            );
            (strings(view, text_box), wraps)
        }
    };
    let mut result = Layouts {
        layouts: Vec::new(),
        complete: true,
    };
    for font in &fonts {
        for (value, source) in &values {
            let text = value.as_ref().and_then(|v| v.decode(font.font_type).ok());
            let (Some(cell), Some(text)) = (font.size, text) else {
                if result.layouts.is_empty() {
                    return None;
                }
                result.complete = false;
                continue;
            };
            for ((width, height), size_macro) in &sizes {
                for (wrap, wrap_macro) in &wraps {
                    result.layouts.push(Layout {
                        width: *width,
                        height: *height,
                        cell,
                        text: fixed_lines(
                            &text,
                            *width,
                            cell.width(),
                            *wrap,
                            wrap_on_hyphen,
                            text_box.justification.horizontal,
                        ),
                        difference: font
                            .macro_id
                            .map(Difference::Font)
                            .or(size_macro.map(Difference::Size))
                            .or(wrap_macro.map(Difference::Wrapping))
                            .or(source.macro_id().map(Difference::Text)),
                    });
                }
            }
        }
    }
    Some(result)
}

/// The sizes a box can have, the current one first.
pub(in crate::terminal) fn sizes(
    view: &PoolView<'_>,
    text_box: &TextBox<'_>,
) -> Vec<((u16, u16), Option<u16>)> {
    let mut sizes = vec![((text_box.width, text_box.height), None)];
    sizes.extend(view.commands_on(text_box.id, 0xA6).map(|command| {
        (
            (command.u16_at(3), command.u16_at(5)),
            Some(command.macro_id),
        )
    }));
    // A single changed dimension can combine with every other known size.
    let known = sizes.clone();
    let changed = |command: &MacroCommand<'_>| (command.u16_at(4), Some(command.macro_id));
    let widths: Vec<_> = view
        .attribute_changes(text_box.id, TextBox::WIDTH_AID)
        .map(changed)
        .collect();
    let heights: Vec<_> = view
        .attribute_changes(text_box.id, TextBox::HEIGHT_AID)
        .map(changed)
        .collect();
    for ((width, height), _) in known {
        sizes.extend(widths.iter().map(|(new, id)| ((*new, height), *id)));
        sizes.extend(heights.iter().map(|(new, id)| ((width, *new), *id)));
    }
    for (width, id) in &widths {
        sizes.extend(heights.iter().map(|(height, _)| ((*width, *height), *id)));
    }
    sizes
}
