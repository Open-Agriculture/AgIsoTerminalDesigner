//! Scaling of Macro command operands. Commands are edited in place, so their
//! number, order and length never change.

use super::{
    adaptation,
    contexts::{reference, Contexts, Reference, Role},
    fonts,
    form::{Form, Recorder},
    in_each_kind, label,
    objects::{self, I16_RANGE, U16_RANGE},
    shared_scale_conflict, Axes, Axis, Conversion, Kind, ObjectScale,
};
use crate::{
    object_properties::PropertyKey,
    pool_validation::ValidationSeverity,
    preview_commands::attribute_key,
    terminal::{
        font_mode::{style_set_by, switches_mode, FontMode, PROPORTIONAL_STYLE, SMALLEST_HEIGHT},
        report::{Exactness, Ratio},
    },
    vt_macro_commands::macro_command_ranges,
};
use ag_iso_stack::object_pool::{
    object::Object,
    object_attributes::{FontSize, NonProportionalFontSize},
    vt_version::VtVersion,
    ObjectId, ObjectPool, ObjectType,
};
use std::collections::HashMap;

/// Every command this tool knows; validation checks the terminal's version.
const DECODED_AS: VtVersion = VtVersion::Version6;
/// Change Child Location stores a move of -127 to 128 pixels as 0 to 255.
const MOVE_BIAS: i64 = 127;

fn read_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn object(pool: &ObjectPool, id: u16) -> Option<&Object> {
    pool.object_by_id(ObjectId::new(id).ok()?)
}

/// Commands of a stream, or nothing when it cannot be decoded. Validation
/// reports such streams.
fn commands(bytes: &[u8]) -> Vec<std::ops::Range<usize>> {
    macro_command_ranges(bytes, DECODED_AS).unwrap_or_default()
}

/// References that a macro's commands can create, with the object that gets
/// them. A replaced target is drawn just like the one stored in the pool.
pub(super) fn references(bytes: &[u8], pool: &ObjectPool) -> Vec<(u16, Reference)> {
    commands(bytes)
        .into_iter()
        .filter_map(|range| created_reference(&bytes[range], pool))
        .collect()
}

/// Fonts these commands make proportional while the design's are fixed, or the
/// reverse.
pub(super) fn switched_fonts(bytes: &[u8], pool: &ObjectPool) -> Vec<u16> {
    commands(bytes)
        .into_iter()
        .filter_map(|range| {
            let command = &bytes[range];
            style_set_by(command)?;
            let id = read_u16(command, 1);
            match object(pool, id)? {
                Object::FontAttributes(font) if switches_mode(command, font) => Some(id),
                _ => None,
            }
        })
        .collect()
}

fn created_reference(command: &[u8], pool: &ObjectPool) -> Option<(u16, Reference)> {
    let owner = read_u16(command, 1);
    let owner_type = object(pool, owner).map(Object::object_type);
    let (target, role) = match command[0] {
        // Change Numeric Value. An External Object Pointer's value refers to
        // another Working Set's pool.
        0xA8 => match owner_type? {
            ObjectType::ObjectPointer => (read_u16(command, 4), Role::Content),
            ObjectType::ScaledGraphic => (read_u16(command, 4), Role::Pattern),
            _ => return None,
        },
        // Change Fill Attributes.
        0xAC => (read_u16(command, 5), Role::Pattern),
        0xAF => (
            read_u16(command, 4),
            attribute_role(owner_type?, command[3])?,
        ),
        // Change List Item.
        0xB1 => (
            read_u16(command, 4),
            match owner_type? {
                ObjectType::InputList | ObjectType::OutputList | ObjectType::Animation => {
                    Role::Content
                }
                ObjectType::ExternalObjectDefinition => Role::Fallback(Kind::Mask),
                _ => return None,
            },
        ),
        // Change Object Label.
        0xB5 => (read_u16(command, 6), Role::Fallback(Kind::Designator)),
        // Graphics Context: Set Line or Font Attributes, Draw VT Object.
        0xB8 => match command[3] {
            4 | 6 => (read_u16(command, 4), Role::Attribute),
            18 => (read_u16(command, 4), Role::Content),
            _ => return None,
        },
        _ => return None,
    };
    Some((owner, reference(target, role)?))
}

/// How the object in a reference attribute is used, for Change Attribute.
fn attribute_role(object_type: ObjectType, aid: u8) -> Option<Role> {
    use PropertyKey as K;
    match (object_type, aid) {
        // `attribute_key` does not list these.
        (ObjectType::ExternalObjectPointer, 1) => return Some(Role::Content),
        (ObjectType::WindowMask, 3) | (ObjectType::KeyGroup, 2) => {
            return Some(Role::Fallback(Kind::Designator));
        }
        _ => {}
    }
    match attribute_key(object_type, aid)? {
        K::FontAttributes
        | K::LineAttributes
        | K::FontAttributesObject
        | K::LineAttributesObject => Some(Role::Attribute),
        K::ForegroundColour if object_type == ObjectType::InputBoolean => Some(Role::Colour),
        K::Value if object_type == ObjectType::ScaledGraphic => Some(Role::Pattern),
        K::FillPattern => Some(Role::Pattern),
        _ => None,
    }
}

/// Scale the operands of every command by the scale of the object it changes.
pub(super) fn scale(
    conversion: &Conversion<'_>,
    contexts: &Contexts,
    source: usize,
    bytes: &mut [u8],
) -> Form {
    let mut result = Form::default();
    let identity = conversion.identity(source);
    // The mode of each font after the commands so far.
    let mut modes = HashMap::new();
    for (number, range) in commands(bytes).into_iter().enumerate() {
        let command = &mut bytes[range];
        if !scales_with_target(command[0]) {
            continue;
        }
        let Some(target) = contexts.index_of(read_u16(command, 1)) else {
            continue;
        };
        let object = &conversion.objects()[target];
        let target_identity = conversion.identity(target);
        let font_mode = match object {
            Object::FontAttributes(font) => Some(match modes.get(&target) {
                Some(mode) => *mode,
                None if contexts.switches_font_mode(target) => FontMode::Unknown,
                None => FontMode::stored(font),
            }),
            _ => None,
        };
        if let (Some(_), Some(style)) = (font_mode, style_set_by(command)) {
            modes.insert(target, FontMode::from_style(style));
        }
        let pictures = contexts.pictures(conversion, target);
        let mut converted = command.to_vec();
        let (mut form, differences) = in_each_kind(
            &mut converted,
            contexts.scales(conversion, target),
            |bytes, scale| {
                let mut operands = Operands {
                    bytes,
                    out: Recorder::command(&identity, &target_identity, number),
                    reason: scale.reason(scale.own),
                    scale,
                    object,
                    font_mode,
                    pictures: &pictures,
                };
                operands.convert();
                operands.out.finish()
            },
        );
        command.copy_from_slice(&converted);
        contexts.drop_findings_about_unused_text(target, &mut form);
        result.append(form);
        if let Some(differences) = differences {
            result.diagnostics.push(shared_scale_conflict(
                conversion,
                contexts,
                Some(source),
                target,
                differences,
            ));
        }
    }
    result
}

/// Commands with geometry; all of them name the changed object first.
fn scales_with_target(command: u8) -> bool {
    matches!(
        command,
        0xA5 | 0xA6 | 0xA9 | 0xAA | 0xAB | 0xAF | 0xB4 | 0xB6 | 0xB7 | 0xB8
    )
}

/// One command being converted at one scale of the object it changes.
struct Operands<'a> {
    bytes: &'a mut Vec<u8>,
    out: Recorder,
    /// Why geometry in this command changes.
    reason: &'a str,
    scale: &'a ObjectScale<'a>,
    /// The changed object in the reference design.
    object: &'a Object,
    /// How the font's size is read when this command runs; `None` when the
    /// object is not a font.
    font_mode: Option<FontMode>,
    /// The pictures the object can show when it is a Scaled Graphic.
    pictures: &'a [&'a Object],
}

impl Operands<'_> {
    fn convert(&mut self) {
        let own = self.scale.own;
        match (self.bytes[0], self.object) {
            // Change Child Location.
            (0xA5, _) if self.has_children() => {
                let [x, y] = self.children();
                self.move_by_u8(5, "x", x.ratio);
                self.move_by_u8(6, "y", y.ratio);
            }
            // Change Child Position.
            (0xB4, _) if self.has_children() => {
                let [x, y] = self.children();
                self.position(5, "x", x);
                self.position(7, "y", y);
            }
            // Change Size, Change End Point, Change Polygon Scale.
            (0xA6, _) => {
                let (x, y) = if objects::keeps_proportions(self.object) {
                    (own.min(), own.min())
                } else {
                    (own.x, own.y)
                };
                self.size(3, "width", x);
                self.size(5, "height", y);
            }
            (0xA9, Object::OutputLine(_)) | (0xB7, Object::OutputPolygon(_)) => {
                self.size(3, "width", own.x);
                self.size(5, "height", own.y);
            }
            // Change Polygon Point.
            (0xB6, Object::OutputPolygon(_)) => {
                let interior = self.scale.interior(self.object);
                for (at, name, axis) in [(4, "x", interior[0]), (6, "y", interior[1])] {
                    let value = i64::from(read_u16(self.bytes, at));
                    let scaled = self.number(name, value, axis.position(value), U16_RANGE);
                    self.write_u16(at, scaled as u16);
                }
            }
            // Change Font Attributes.
            (0xAA, Object::FontAttributes(_)) => self.font(),
            // Change Line Attributes.
            (0xAB, Object::LineAttributes(_)) => {
                let width = self.line_width(self.bytes[4].into());
                self.bytes[4] = width as u8;
            }
            (0xAF, _) => self.attribute(),
            (0xB8, Object::GraphicsContext(_)) => self.graphics_context(),
            _ => {}
        }
    }

    fn has_children(&self) -> bool {
        crate::operations::object_refs(self.object).is_some()
    }

    /// The scale of child positions, which also becomes the reason.
    fn children(&mut self) -> [Axis; 2] {
        let [x, y] = self.scale.interior(self.object);
        self.reason = self.scale.reason(Axes {
            x: x.ratio,
            y: y.ratio,
        });
        [x, y]
    }

    fn write_u16(&mut self, at: usize, value: u16) {
        self.bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn read_i16(&self, at: usize) -> i64 {
        i64::from(read_u16(self.bytes, at) as i16)
    }

    fn number(
        &mut self,
        name: &str,
        original: i64,
        scaled: i64,
        range: std::ops::RangeInclusive<i64>,
    ) -> i64 {
        self.out
            .number(name, original, scaled, range, Exactness::Exact, self.reason)
    }

    fn size(&mut self, at: usize, name: &str, ratio: Ratio) {
        let value = read_u16(self.bytes, at);
        let scaled = self.number(
            name,
            value.into(),
            ratio.size(value.into()) as i64,
            U16_RANGE,
        );
        self.write_u16(at, scaled as u16);
    }

    fn position(&mut self, at: usize, name: &str, axis: Axis) {
        let value = self.read_i16(at);
        let scaled = self.number(name, value, axis.position(value), I16_RANGE);
        self.write_u16(at, scaled as i16 as u16);
    }

    /// Scale a relative move. A move never disappears or turns around, but
    /// rounding adds up when it is repeated.
    fn move_by(
        &mut self,
        name: &str,
        value: i64,
        ratio: Ratio,
        range: std::ops::RangeInclusive<i64>,
    ) -> i64 {
        let truncated = ratio.position(value);
        let scaled = if truncated == 0 {
            value.signum()
        } else {
            truncated
        };
        let exact = i128::from(scaled) * i128::from(ratio.denominator)
            == i128::from(value) * i128::from(ratio.numerator);
        if exact {
            return self.number(name, value, scaled, range);
        }
        let reason = format!(
            "{}, rounded to whole pixels; repeating it adds up the difference",
            self.reason
        );
        self.out
            .number(name, value, scaled, range, Exactness::Approximate, &reason)
    }

    fn move_by_u8(&mut self, at: usize, name: &str, ratio: Ratio) {
        let value = i64::from(self.bytes[at]) - MOVE_BIAS;
        let range = -MOVE_BIAS..=i64::from(u8::MAX) - MOVE_BIAS;
        let scaled = self.move_by(name, value, ratio, range);
        self.bytes[at] = (scaled + MOVE_BIAS) as u8;
    }

    fn move_by_i16(&mut self, at: usize, name: &str, ratio: Ratio) {
        let scaled = self.move_by(name, self.read_i16(at), ratio, I16_RANGE);
        self.write_u16(at, scaled as i16 as u16);
    }

    fn line_width(&mut self, width: i64) -> i64 {
        let scaled = self.scale.root().min().size(width as u32) as i64;
        self.out.number(
            "line_width",
            width,
            scaled,
            0..=u8::MAX.into(),
            Exactness::Exact,
            self.scale.root_reason(),
        )
    }

    /// Change Font Attributes carries its own style, so its size does not
    /// depend on the font's current mode.
    fn font(&mut self) {
        let proportional = self.bytes[6] & PROPORTIONAL_STYLE != 0;
        let Some(size) = self.font_size(self.bytes[4].into(), proportional) else {
            return;
        };
        self.bytes[4] = encoded(size);
        if proportional && matches!(size, FontSize::NonProportional(_)) {
            fonts::clear_proportional_style(&mut self.out, self.scale);
            self.bytes[6] &= !PROPORTIONAL_STYLE;
        }
    }

    /// Change Attribute only stores a size; its meaning follows from the font.
    fn font_size_in_current_mode(&mut self, raw: u32) -> Option<FontSize> {
        let proportional = match self.font_mode?.for_size(raw) {
            FontMode::Fixed => false,
            FontMode::Proportional => true,
            FontMode::Unknown => {
                if !self.keeps_font_size(raw) {
                    let property = self.out.property("font_size");
                    self.out.report(
                        adaptation(
                            "TERMINAL_MACRO_UNSCALABLE",
                            ValidationSeverity::Error,
                            format!(
                                "{property} is {raw}, which is a fixed size or a height in \
                                 pixels, depending on which macro ran before"
                            ),
                        )
                        .measure("property", property)
                        .measure("value", raw)
                        .guidance(
                            "Set the font style before the size in the same macro, or use Change \
                             Font Attributes.",
                        ),
                    );
                }
                return None;
            }
        };
        self.font_size(raw, proportional)
    }

    /// Whether the terminal shows this size as the design does, both as a
    /// fixed size and as a height.
    fn keeps_font_size(&self, raw: u32) -> bool {
        let fonts = &self.scale.conversion.fonts;
        self.scale.root().is_one()
            && self.has_proportional_fonts()
            && fonts.iter().any(|size| u32::from(u8::from(*size)) == raw)
    }

    fn has_proportional_fonts(&self) -> bool {
        crate::vt_compatibility::supported_font_size(
            FontSize::Proportional(SMALLEST_HEIGHT),
            self.scale.conversion.version,
        )
    }

    /// The converted font size, or `None` when the operand is not a size.
    fn font_size(&mut self, raw: u32, proportional: bool) -> Option<FontSize> {
        let size = u8::try_from(raw).ok().and_then(|raw| {
            if proportional {
                Some(FontSize::Proportional(raw))
            } else {
                // The conversion from `u8` panics for undefined sizes.
                crate::terminal::profile::FIXED_FONT_SIZES
                    .into_iter()
                    .find(|size| u8::from(*size) == raw)
                    .map(FontSize::NonProportional)
            }
        });
        match size {
            Some(size) => Some(fonts::convert(&mut self.out, size, self.scale)),
            None => {
                if !self.scale.root().is_one() {
                    let property = self.out.property("font_size");
                    self.out.report(
                        adaptation(
                            "TERMINAL_MACRO_UNSCALABLE",
                            ValidationSeverity::Error,
                            format!("{property} is {raw}, which is not a fixed font size"),
                        )
                        .measure("property", property)
                        .measure("value", raw)
                        .guidance("Set a font size that ISO 11783-6 defines in the macro."),
                    );
                }
                None
            }
        }
    }

    /// Change Attribute stores every value in four bytes.
    fn attribute(&mut self) {
        use PropertyKey as K;
        let Some(key) = attribute_key(self.object.object_type(), self.bytes[3]) else {
            return;
        };
        let raw = u32::from_le_bytes([self.bytes[4], self.bytes[5], self.bytes[6], self.bytes[7]]);
        let own = self.scale.own;
        let dimension = |ratio: Ratio| Some(ratio.size(raw) as i64);
        let scaled = match key {
            K::Width if objects::keeps_proportions(self.object) => dimension(own.min()),
            K::Width | K::ViewportWidth | K::CanvasWidth => dimension(own.x),
            K::Height | K::ViewportHeight | K::CanvasHeight => dimension(own.y),
            K::BarGraphWidth => dimension(own.min()),
            _ => None,
        };
        let value = if let Some(scaled) = scaled {
            self.number(key.as_str(), raw.into(), scaled, U16_RANGE) as u32
        } else {
            let interior = self.scale.interior(self.object);
            match key {
                K::ViewportX => self.signed_attribute(key, raw, Axis::unbounded(own.x)),
                K::ViewportY => self.signed_attribute(key, raw, Axis::unbounded(own.y)),
                K::GraphicsCursorX => self.signed_attribute(key, raw, interior[0]),
                K::GraphicsCursorY => self.signed_attribute(key, raw, interior[1]),
                K::LineWidth => self.line_width(raw.into()) as u32,
                K::FontSize => match self.font_size_in_current_mode(raw) {
                    Some(size) => encoded(size).into(),
                    None => return,
                },
                K::ScaleType => match (self.object, u8::try_from(raw)) {
                    (Object::ScaledGraphic(graphic), Ok(raw)) => {
                        objects::scale_type(&mut self.out, graphic, raw, self.pictures, self.scale)
                            .into()
                    }
                    _ => return,
                },
                K::FontStyle => self.font_style(raw),
                _ => return,
            }
        };
        self.bytes[4..8].copy_from_slice(&value.to_le_bytes());
    }

    /// A 16-bit signed value is stored either sign-extended or padded with
    /// zeros; keep the form the macro uses.
    fn signed_attribute(&mut self, key: PropertyKey, raw: u32, axis: Axis) -> u32 {
        let extended = raw > u16::MAX.into();
        let value = if extended {
            i64::from(raw as i32)
        } else {
            i64::from(raw as u16 as i16)
        };
        let scaled = self.number(key.as_str(), value, axis.position(value), I16_RANGE);
        if extended {
            scaled as i32 as u32
        } else {
            (scaled as i16 as u16).into()
        }
    }

    /// Fonts on terminals without proportional fonts stay fixed.
    fn font_style(&mut self, raw: u32) -> u32 {
        let version = self.scale.conversion.version;
        if raw & u32::from(PROPORTIONAL_STYLE) == 0 || self.has_proportional_fonts() {
            return raw;
        }
        fonts::clear_proportional_style(&mut self.out, self.scale);
        let property = self.out.property("font_style.proportional");
        self.out.report(
            adaptation(
                "TERMINAL_PRESENTATION_APPROXIMATED",
                ValidationSeverity::Warning,
                format!(
                    "{property} is turned off: {}",
                    fonts::no_proportional_fonts(version)
                ),
            )
            .guidance("Check the width of the text, or use a fixed font in the reference design."),
        );
        raw & !u32::from(PROPORTIONAL_STYLE)
    }

    fn graphics_context(&mut self) {
        let own = self.scale.own;
        match self.bytes[3] {
            // Set Graphics Cursor.
            0 => {
                let [x, y] = self.scale.interior(self.object);
                self.position(4, "x", x);
                self.position(6, "y", y);
            }
            // Move Graphics Cursor, Draw Point and Draw Line are relative to
            // the cursor.
            1 | 8 | 9 => {
                self.move_by_i16(4, "x", own.x);
                self.move_by_i16(6, "y", own.y);
            }
            // Erase Rectangle, Draw Rectangle, Draw Closed Ellipse and Change
            // Viewport Size.
            7 | 10 | 11 | 17 => {
                self.size(4, "width", own.x);
                self.size(6, "height", own.y);
            }
            // Draw Polygon. Points are relative to the cursor too: one that
            // became zero would close, and so fill, an open polygon.
            12 => {
                for point in 0..usize::from(self.bytes[4]) {
                    let at = 5 + 4 * point;
                    self.move_by_i16(at, &format!("points[{point}].x"), own.x);
                    self.move_by_i16(at + 2, &format!("points[{point}].y"), own.y);
                }
            }
            // Pan Viewport, Pan and Zoom Viewport. The zoom is a factor.
            14 | 16 => {
                self.position(4, "x", Axis::unbounded(own.x));
                self.position(6, "y", Axis::unbounded(own.y));
            }
            // Copy Canvas or Viewport to Picture Graphic.
            19 | 20 if !own.is_one() => self.report_copy(),
            _ => {}
        }
    }

    fn report_copy(&mut self) {
        let picture = self
            .scale
            .conversion
            .design
            .identity(read_u16(self.bytes, 4));
        let property = self.out.property("copy");
        self.out.report(
            adaptation(
                "TERMINAL_MACRO_UNSCALABLE",
                ValidationSeverity::Error,
                format!(
                    "{property} copies a scaled drawing into {}, which keeps its resolution",
                    label(&picture)
                ),
            )
            .object(picture)
            .guidance(
                "Show the Graphics Context itself instead of the copied picture, or send the copy \
                 from the ECU for this terminal.",
            ),
        );
    }
}

fn encoded(size: FontSize) -> u8 {
    match size {
        FontSize::NonProportional(size) => NonProportionalFontSize::into(size),
        FontSize::Proportional(height) => height,
    }
}
