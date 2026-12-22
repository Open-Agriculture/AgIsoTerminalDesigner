//! Whether a font size is one of the fixed sizes or a height in pixels.
//!
//! Change Attribute writes a font size without saying which of the two it is.
//! That follows from the style the font has when the command runs, and another
//! Macro may have changed that style before.

use super::profile::FIXED_FONT_SIZES;
use ag_iso_stack::object_pool::{object::FontAttributes, object_attributes::FontSize};

/// The Font Style bit that makes the font size a height in pixels.
pub(super) const PROPORTIONAL_STYLE: u8 = 0x80;
/// Proportional heights start here.
pub(super) const SMALLEST_HEIGHT: u8 = 8;

/// How a font's size is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FontMode {
    Fixed,
    Proportional,
    /// Depends on which Macro ran before.
    Unknown,
}

impl FontMode {
    /// The mode of a font as the pool stores it.
    pub fn stored(font: &FontAttributes) -> Self {
        match font.font_size {
            FontSize::NonProportional(_) => Self::Fixed,
            FontSize::Proportional(_) => Self::Proportional,
        }
    }

    pub fn from_style(style: u8) -> Self {
        if style & PROPORTIONAL_STYLE == 0 {
            Self::Fixed
        } else {
            Self::Proportional
        }
    }

    /// The mode in which a Macro's `size` is read. A value that only one of
    /// the two defines decides for itself.
    pub fn for_size(self, size: u32) -> Self {
        let largest_fixed = FIXED_FONT_SIZES.map(u8::from).into_iter().max();
        match self {
            Self::Unknown if size < SMALLEST_HEIGHT.into() => Self::Fixed,
            Self::Unknown if largest_fixed.is_some_and(|largest| size > largest.into()) => {
                Self::Proportional
            }
            mode => mode,
        }
    }
}

/// The Font Style a command gives a Font Attributes object, if any.
pub(super) fn style_set_by(command: &[u8]) -> Option<u8> {
    match command[0] {
        // Change Font Attributes.
        0xAA => Some(command[6]),
        // Change Attribute.
        0xAF if command[3] == 4 => Some(command[4]),
        _ => None,
    }
}

/// Whether the command makes a fixed font proportional, or the reverse.
pub(super) fn switches_mode(command: &[u8], font: &FontAttributes) -> bool {
    style_set_by(command).is_some_and(|style| FontMode::from_style(style) != FontMode::stored(font))
}
