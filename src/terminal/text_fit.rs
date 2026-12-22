//! Whether text fits its box, for current and known runtime text.

#[cfg(test)]
pub(super) mod fixtures;
pub(super) mod pool_view;
#[cfg(test)]
mod tests;
pub(super) mod texts;

use super::{
    font_mode::{style_set_by, FontMode},
    profile::font_size_name,
    report::{DesignStage, DiagnosticCategory, TerminalDiagnostic},
    ReferenceDesign, TerminalProfile,
};
use crate::{
    layout_containment::bounds_for_object_with_soft_key_size, output_string_rendering::fixed_lines,
    pool_validation::ValidationSeverity,
};
use ag_iso_stack::object_pool::{
    object::{FontAttributes, Object, VtString},
    object_attributes::{
        Alignment, FontSize, FontType, HorizontalAlignment, NonProportionalFontSize,
        VerticalAlignment,
    },
    vt_version::VtVersion,
    NullableObjectId, ObjectPool,
};
use pool_view::PoolView;
use std::collections::BTreeSet;
use texts::{Content, Source, TextBox};

/// Characters of an offending text shown in a diagnostic.
const TEXT_EXCERPT: usize = 80;

/// Report text that is, or can become, wider or higher than its box.
///
/// `pool` is the pool the terminal would receive in `stage`; `design` only
/// supplies names. Glyph widths of proportional fonts belong to the terminal,
/// so only fixed fonts are measured. Missing fonts and text that the font
/// cannot decode are validation errors and are skipped here.
pub(crate) fn text_diagnostics(
    pool: &ObjectPool,
    design: &ReferenceDesign<'_>,
    profile: &TerminalProfile,
    stage: DesignStage,
) -> Vec<TerminalDiagnostic> {
    let view = PoolView::new(pool);
    let context = Context {
        view: &view,
        design,
        version: profile.vt_version(),
        font_sizes: profile.usable_font_sizes(),
        stage,
    };
    let mut diagnostics = Vec::new();
    for object in pool.objects() {
        if let Some(text_box) = TextBox::of(object) {
            diagnostics.extend(context.text_box(&text_box));
        }
        match object {
            Object::InputList(list) => {
                let size = (list.width, list.height);
                context.list(list.id.value(), size, &list.list_items, &mut diagnostics);
            }
            Object::OutputList(list) => {
                let size = (list.width, list.height);
                context.list(list.id.value(), size, &list.list_items, &mut diagnostics);
            }
            Object::StringVariable(variable) => {
                diagnostics.extend(context.string_length(variable.id.value(), &variable.value));
            }
            Object::FontAttributes(font) => diagnostics.extend(context.font_sizes(font)),
            // Next to a variable, the object's own text is not stored.
            Object::InputString(string) if string.variable_reference.0.is_none() => {
                diagnostics.extend(context.string_length(string.id.value(), &string.value));
            }
            Object::OutputString(string) if string.variable_reference.0.is_none() => {
                diagnostics.extend(context.string_length(string.id.value(), &string.value));
            }
            _ => {}
        }
    }
    diagnostics
}

struct Context<'a> {
    view: &'a PoolView<'a>,
    design: &'a ReferenceDesign<'a>,
    version: VtVersion,
    /// The fixed sizes the terminal has.
    font_sizes: Vec<NonProportionalFontSize>,
    stage: DesignStage,
}

/// The size a text needs, so everything visible in it is shown: blanks after
/// the last visible character of a line pad fixed-length strings and lose
/// nothing when they are cut off. Right-justified lines lose their first
/// blanks instead. The same goes for blank last lines, unless they push the
/// text above them out of a box of `height`.
fn needed_size(
    lines: &[Vec<char>],
    cell: NonProportionalFontSize,
    alignment: Alignment,
    height: u16,
) -> (usize, usize) {
    let is_visible = |c: &char| *c != ' ';
    let visible = |line: &Vec<char>| line.iter().rposition(is_visible).map_or(0, |i| i + 1);
    let needed = |line: &Vec<char>| match alignment.horizontal {
        HorizontalAlignment::Right => {
            line.len() - line.iter().position(is_visible).unwrap_or(line.len())
        }
        _ => visible(line),
    };
    let columns = lines.iter().map(needed).max().unwrap_or(0);
    let first = lines.iter().position(|line| visible(line) > 0);
    let last = lines.iter().rposition(|line| visible(line) > 0);
    let line_height = i32::from(cell.height());
    // Twice the distance, to keep half pixels.
    let start = |total: i32| match alignment.vertical {
        VerticalAlignment::Middle => i32::from(height) - total,
        VerticalAlignment::Bottom => 2 * (i32::from(height) - total),
        VerticalAlignment::Top | VerticalAlignment::Reserved => 0,
    };
    let rows = match (first, last) {
        (Some(first), Some(last)) => {
            let start = start(lines.len() as i32 * line_height);
            let top = start + 2 * first as i32 * line_height;
            let bottom = start + 2 * (last as i32 + 1) * line_height;
            if start == 0 {
                last + 1
            } else if top < 0 || bottom > 2 * i32::from(height) {
                lines.len()
            } else {
                last + 1 - first
            }
        }
        _ => 0,
    };
    (
        columns * usize::from(cell.width()),
        rows * usize::from(cell.height()),
    )
}

/// A box and its font after a Macro ran.
#[derive(Clone, Copy)]
struct Presentation<'a> {
    text_box: TextBox<'a>,
    /// `None` for a proportional or undefined size.
    cell: Option<NonProportionalFontSize>,
}

impl Context<'_> {
    fn text_box(&self, text_box: &TextBox<'_>) -> Option<TerminalDiagnostic> {
        let Object::FontAttributes(font) = self.view.resolve(text_box.font)? else {
            return None;
        };
        let FontSize::NonProportional(cell) = font.font_size else {
            return None;
        };
        if text_box.justification.horizontal == HorizontalAlignment::Reserved
            || text_box.justification.vertical == VerticalAlignment::Reserved
        {
            return None;
        }
        self.clipped_text(text_box, font)
            .or_else(|| self.capacity(text_box, cell, font.font_type))
    }

    /// Fixed sizes that the terminal does not have: the font's own, and those
    /// that Macros set.
    fn font_sizes(&self, font: &FontAttributes) -> Vec<TerminalDiagnostic> {
        let own = match font.font_size {
            FontSize::NonProportional(size) => Some((size, None)),
            FontSize::Proportional(_) => None,
        };
        let id = font.id.value();
        let set = self.view.commands_on(id, 0xAA).map(|command| {
            let mode = FontMode::from_style(command.bytes[6]);
            (mode, command)
        });
        let changed = self
            .view
            .attribute_changes(id, 2)
            .map(|command| (self.font_mode(font), command));
        let by_macros = set.chain(changed).filter_map(|(mode, command)| {
            let size = texts::size_in_mode(mode, command.bytes[4])?;
            Some((size, Some(command.macro_id)))
        });
        own.into_iter()
            .chain(by_macros)
            .filter(|(size, _)| !self.font_sizes.contains(size))
            .map(|(size, macro_id)| {
                let name = font_size_name(size);
                let message = match macro_id {
                    Some(id) => format!(
                        "{} sets font size {name}, which this terminal does not have",
                        self.macro_name(id)
                    ),
                    None => format!("This terminal does not have font size {name}"),
                };
                let diagnostic = self
                    .warning(
                        "TERMINAL_FONT_SIZE_UNSUPPORTED",
                        DiagnosticCategory::Compatibility,
                        message,
                    )
                    .object(self.design.identity(id))
                    .measure("font", name)
                    .guidance("Use a font size this terminal has.");
                match macro_id {
                    Some(id) => diagnostic.object(self.design.identity(id)),
                    None => diagnostic,
                }
            })
            .collect()
    }

    fn known_texts(&self, text_box: &TextBox<'_>, font_type: FontType) -> Vec<(String, Source)> {
        match text_box.content {
            Content::Number { .. } => texts::numbers(self.view, text_box),
            Content::Text { .. } => texts::strings(self.view, text_box)
                .into_iter()
                .filter_map(|(value, source)| Some((value?.decode(font_type).ok()?, source)))
                .collect(),
        }
    }

    /// The first known text that does not fit: the current one before texts
    /// from Macros and an input's limits, then the current one after a Macro
    /// changed the box or its font.
    fn clipped_text(
        &self,
        text_box: &TextBox<'_>,
        font: &FontAttributes,
    ) -> Option<TerminalDiagnostic> {
        let texts = self.known_texts(text_box, font.font_type);
        let with_text: BTreeSet<_> = texts.iter().filter_map(|(_, s)| s.macro_id()).collect();
        let current = texts.first().map(|(text, _)| text.clone());
        let changed = self
            .presentation_macros(text_box, font)
            .into_iter()
            .filter(|id| !with_text.contains(id))
            .filter_map(|id| Some((current.clone()?, Source::Current, Some(id))));
        let texts = texts
            .into_iter()
            .map(|(text, source)| (text, source, source.macro_id()));
        texts.chain(changed).find_map(|(text, source, macro_id)| {
            let Presentation { text_box, cell } = self.after_macro(text_box, font, macro_id);
            let cell = cell?;
            // Older versions show every text at the top.
            let mut alignment = text_box.justification;
            if self.version < VtVersion::Version4 {
                alignment.vertical = VerticalAlignment::Top;
            }
            let lines = lines(&text_box, &text, cell);
            let (width, height) = needed_size(&lines, cell, alignment, text_box.height);
            (width > usize::from(text_box.width) || height > usize::from(text_box.height))
                .then(|| self.clipped(&text_box, cell, &text, source, macro_id, (width, height)))
        })
    }

    /// Macros that change the size, wrapping or font of the box, in pool order.
    fn presentation_macros(&self, text_box: &TextBox<'_>, font: &FontAttributes) -> BTreeSet<u16> {
        let on_box = [0xA6, 0xAF]
            .into_iter()
            .flat_map(|code| self.view.commands_on(text_box.id, code));
        let on_font = [0xAA, 0xAF]
            .into_iter()
            .flat_map(|code| self.view.commands_on(font.id.value(), code));
        on_box.chain(on_font).map(|c| c.macro_id).collect()
    }

    /// The mode of a font before a Macro runs.
    fn font_mode(&self, font: &FontAttributes) -> FontMode {
        if texts::switches_font_mode(self.view, font) {
            FontMode::Unknown
        } else {
            FontMode::stored(font)
        }
    }

    /// The box and its font once every command of a Macro has run.
    fn after_macro<'b>(
        &'b self,
        text_box: &TextBox<'b>,
        font: &'b FontAttributes,
        macro_id: Option<u16>,
    ) -> Presentation<'b> {
        let fixed = |font: &FontAttributes| match font.font_size {
            FontSize::NonProportional(cell) => Some(cell),
            FontSize::Proportional(_) => None,
        };
        let mut font = font;
        let mut mode = self.font_mode(font);
        let mut result = Presentation {
            text_box: *text_box,
            cell: fixed(font),
        };
        let commands = self.view.commands().iter();
        for command in commands.filter(|command| Some(command.macro_id) == macro_id) {
            let target = command.target();
            let bytes = command.bytes;
            if target == Some(text_box.id) {
                let text_box = &mut result.text_box;
                match (bytes[0], bytes[3]) {
                    (0xA6, _) => {
                        (text_box.width, text_box.height) = (command.u16_at(3), command.u16_at(5));
                    }
                    (0xAF, TextBox::WIDTH_AID) => text_box.width = command.u16_at(4),
                    (0xAF, TextBox::HEIGHT_AID) => text_box.height = command.u16_at(4),
                    (0xAF, TextBox::FONT_AID) => {
                        match self.view.resolve(command.u16_at(4).into()) {
                            Some(Object::FontAttributes(selected)) => {
                                font = selected;
                                mode = self.font_mode(font);
                                result.cell = fixed(font);
                            }
                            _ => result.cell = None,
                        }
                    }
                    (0xAF, aid) if aid == text_box.justification_aid() => {
                        text_box.justification = Alignment::from(bytes[4]);
                    }
                    (0xAF, aid) if aid == text_box.options_aid() => {
                        if let Content::Text {
                            wrap,
                            wrap_on_hyphen,
                            ..
                        } = &mut text_box.content
                        {
                            *wrap = bytes[4] & texts::AUTO_WRAP != 0;
                            *wrap_on_hyphen = bytes[4] & texts::WRAP_ON_HYPHEN != 0;
                        }
                    }
                    _ => {}
                }
            } else if target == Some(font.id.value()) {
                if let Some(style) = style_set_by(bytes) {
                    let new_mode = FontMode::from_style(style);
                    if mode == FontMode::Proportional || new_mode == FontMode::Proportional {
                        // The stored size does not count in the other mode.
                        result.cell = None;
                    }
                    mode = new_mode;
                }
                if bytes[0] == 0xAA || (bytes[0], bytes[3]) == (0xAF, 2) {
                    result.cell = texts::size_in_mode(mode, bytes[4]);
                }
            }
        }
        result
    }

    fn clipped(
        &self,
        text_box: &TextBox<'_>,
        cell: NonProportionalFontSize,
        text: &str,
        source: Source,
        macro_id: Option<u16>,
        (width, height): (usize, usize),
    ) -> TerminalDiagnostic {
        // Text after NUL is not shown, and padding is not what clips, except
        // for blank lines that move the text.
        let shown = text.split('\0').next().unwrap_or_default();
        let trimmed = shown.trim_end();
        let shown = if trimmed.lines().count() * usize::from(cell.height()) < height {
            shown.trim_end_matches(' ')
        } else {
            trimmed
        };
        let excerpt: String = shown.chars().take(TEXT_EXCERPT).collect();
        let origin = match (source, macro_id) {
            (Source::Current, Some(id)) => format!("After {}, text", self.macro_name(id)),
            (Source::Current, None) => "Text".to_owned(),
            (Source::Macro(id), _) => format!("{} sets text", self.macro_name(id)),
            (Source::Minimum, _) => "The minimum value".to_owned(),
            (Source::Maximum, _) => "The maximum value".to_owned(),
        };
        let verb = if matches!(source, Source::Macro(_)) {
            "that needs"
        } else {
            "needs"
        };
        let mut diagnostic = self
            .text_diagnostic(
                "TERMINAL_TEXT_CLIPPED",
                text_box,
                cell,
                (width, height),
                format!(
                    "{origin} {excerpt:?} {verb} {width}×{height} in font {}, but its box is {}×{}",
                    font_size_name(cell),
                    text_box.width,
                    text_box.height
                ),
            )
            .measure("text", excerpt.as_str());
        if let Some(id) = macro_id {
            diagnostic = diagnostic.object(self.design.identity(id));
        }
        diagnostic
    }

    /// Report a Macro's text that is longer than the string it is meant for.
    /// A string keeps the length it is stored with.
    fn string_length(&self, id: u16, value: &VtString) -> Option<TerminalDiagnostic> {
        // Older versions do not know Unicode text at all, which validation
        // reports.
        let known = self.view.commands_on(id, 0xB3).filter(|command| {
            self.version >= VtVersion::Version4 || !texts::is_wide(command.string_bytes())
        });
        let command = known.max_by_key(|command| {
            (
                command.string_bytes().len(),
                std::cmp::Reverse(command.macro_id),
            )
        })?;
        let length = command.string_bytes().len();
        let stored = texts::stored_length(value, self.version);
        if length <= stored {
            return None;
        }
        let stored_as_8_bit =
            matches!(value, VtString::Encoded { encoded_bytes } if !texts::is_wide(encoded_bytes));
        let guidance = if stored_as_8_bit && texts::is_wide(command.string_bytes()) {
            "This string is stored as 8-bit text, but the macro writes Unicode, which takes two \
             bytes per character. Enter the string again in the reference design to store it as \
             Unicode, and fill it up with spaces to the length of its longest text."
        } else {
            "In the reference design, fill up the string with spaces to the length of its longest \
             text."
        };
        let version = u8::from(self.version);
        let bytes = |count| format!("{count} byte{}", if count == 1 { "" } else { "s" });
        Some(
            self.warning(
                "TERMINAL_STRING_TOO_LONG",
                DiagnosticCategory::Text,
                format!(
                    "{} sets {} of text, but on VT{version} this string holds {}, so the terminal \
                     can reject the command",
                    self.macro_name(command.macro_id),
                    bytes(length),
                    bytes(stored)
                ),
            )
            .object(self.design.identity(id))
            .object(self.design.identity(command.macro_id))
            .measure("text_length", length)
            .measure("string_length", stored)
            .guidance(guidance),
        )
    }

    /// Text the ECU can send later is only known by its maximum length, so
    /// this is an estimate with every character in use.
    fn capacity(
        &self,
        text_box: &TextBox<'_>,
        cell: NonProportionalFontSize,
        font_type: FontType,
    ) -> Option<TerminalDiagnostic> {
        let Content::Text { wrap, .. } = text_box.content else {
            return None;
        };
        if !text_box.changes_at_runtime() {
            return None;
        }
        let value = texts::shown_value(self.view, text_box)?;
        let capacity = texts::capacity(value, self.version);
        let current = value.decode(font_type).ok()?;
        let used = current.trim_end_matches([' ', '\0']).chars().count();
        if capacity == 0 || used >= capacity {
            return None;
        }
        let columns = usize::from(text_box.width) / usize::from(cell.width());
        let (columns, rows) = if wrap && columns > 0 {
            (capacity.min(columns), capacity.div_ceil(columns))
        } else if wrap {
            (1, capacity)
        } else {
            (capacity, 1)
        };
        let width = columns * usize::from(cell.width());
        let height = rows * usize::from(cell.height());
        if width <= usize::from(text_box.width) && height <= usize::from(text_box.height) {
            return None;
        }
        Some(
            self.text_diagnostic(
                "TERMINAL_TEXT_CAPACITY",
                text_box,
                cell,
                (width, height),
                format!(
                    "Runtime text may be clipped: the string can hold {capacity} character{}, \
                     which need {width}×{height} in font {}, but its box is {}×{}",
                    if capacity == 1 { "" } else { "s" },
                    font_size_name(cell),
                    text_box.width,
                    text_box.height
                ),
            )
            .measure("capacity", capacity)
            .measure("estimate", true),
        )
    }

    fn text_diagnostic(
        &self,
        code: &str,
        text_box: &TextBox<'_>,
        cell: NonProportionalFontSize,
        (width, height): (usize, usize),
        message: String,
    ) -> TerminalDiagnostic {
        self.warning(code, DiagnosticCategory::Text, message)
            .object(self.design.identity(text_box.id))
            .measure("text_width", width)
            .measure("text_height", height)
            .measure("box_width", text_box.width)
            .measure("box_height", text_box.height)
            .measure("font", font_size_name(cell))
            .guidance(if cell == NonProportionalFontSize::Px6x8 {
                "Enlarge the box or shorten the text in the reference design; 6x8 is the smallest \
                 font, so the font cannot get smaller."
            } else {
                "Enlarge the box, shorten the text or choose a smaller font in the reference \
                 design."
            })
    }

    /// Report items larger than the list that shows them. Items that a Macro
    /// puts in the list count as well.
    fn list(
        &self,
        list_id: u16,
        (width, height): (u16, u16),
        items: &[NullableObjectId],
        diagnostics: &mut Vec<TerminalDiagnostic>,
    ) {
        let from_macros = self
            .view
            .commands_on(list_id, 0xB1)
            .map(|command| command.u16_at(4));
        let items: BTreeSet<u16> = items
            .iter()
            .filter_map(|item| item.0.map(|id| id.value()))
            .chain(from_macros)
            .collect();
        for id in items {
            let Some(item) = self.view.get(id) else {
                continue;
            };
            let size = bounds_for_object_with_soft_key_size(self.view.pool, item, None);
            if size.width <= i32::from(width) && size.height <= i32::from(height) {
                continue;
            }
            diagnostics.push(
                self.warning(
                    "TERMINAL_LIST_ITEM_CLIPPED",
                    DiagnosticCategory::Layout,
                    format!(
                        "List item of {}×{} is larger than its {width}×{height} list",
                        size.width, size.height
                    ),
                )
                .object(self.design.identity(id))
                .object(self.design.identity(list_id))
                .measure("item_width", size.width)
                .measure("item_height", size.height)
                .measure("list_width", width)
                .measure("list_height", height)
                .guidance("Enlarge the list or shrink the item in the reference design."),
            );
        }
    }

    fn warning(
        &self,
        code: &str,
        category: DiagnosticCategory,
        message: String,
    ) -> TerminalDiagnostic {
        TerminalDiagnostic::new(
            code,
            ValidationSeverity::Warning,
            category,
            self.stage,
            message,
        )
    }

    fn macro_name(&self, id: u16) -> String {
        object_name("Macro", id, self.design)
    }
}

/// `Macro 12`, or `Macro "Name" (12)` when the object has a name.
pub(super) fn object_name(kind: &str, id: u16, design: &ReferenceDesign<'_>) -> String {
    match design.names.get(&id).filter(|name| !name.trim().is_empty()) {
        Some(name) => format!("{kind} {name:?} ({id})"),
        None => format!("{kind} {id}"),
    }
}

fn lines(text_box: &TextBox<'_>, text: &str, cell: NonProportionalFontSize) -> Vec<Vec<char>> {
    let (wrap, wrap_on_hyphen) = match text_box.content {
        Content::Text {
            wrap,
            wrap_on_hyphen,
            ..
        } => (wrap, wrap_on_hyphen),
        Content::Number { .. } => (false, false),
    };
    fixed_lines(
        text,
        text_box.width,
        cell.width(),
        wrap,
        wrap_on_hyphen,
        text_box.justification.horizontal,
    )
}
