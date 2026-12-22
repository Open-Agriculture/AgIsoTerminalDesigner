//! Font sizes for a terminal: the largest one that fits the scaled cell.

use super::{adaptation, form::Recorder, Axes, ObjectScale};
use crate::{
    pool_validation::ValidationSeverity,
    terminal::{
        font_mode::SMALLEST_HEIGHT,
        profile::{font_size_name, FIXED_FONT_SIZES},
        report::{ChangeKind, DiagnosticCategory, Exactness, Ratio},
    },
};
use ag_iso_stack::object_pool::{
    object_attributes::{FontSize, NonProportionalFontSize},
    vt_version::VtVersion,
};

/// ISO 11783-6 defines no smaller fixed font.
const SMALLEST: NonProportionalFontSize = NonProportionalFontSize::Px6x8;

/// The replacement for one font size.
#[derive(Debug, PartialEq)]
struct Choice {
    size: FontSize,
    exactness: Exactness,
    /// Why the terminal gets this size; `None` when it is only scaled.
    reason: Option<String>,
    /// The size is larger than the scaled text because nothing smaller exists.
    too_large: bool,
}

/// `12x16` or `proportional 24`.
pub(super) fn name(size: FontSize) -> String {
    match size {
        FontSize::NonProportional(size) => font_size_name(size),
        FontSize::Proportional(height) => format!("proportional {height}"),
    }
}

/// Record the font size to use for `size` on this terminal and return it.
pub(super) fn convert(out: &mut Recorder, size: FontSize, scale: &ObjectScale<'_>) -> FontSize {
    let (root, version) = (scale.root(), scale.conversion.version);
    let choice = match size {
        FontSize::NonProportional(size) => fixed(size, root, &scale.conversion.fonts),
        FontSize::Proportional(height)
            if crate::vt_compatibility::supported_font_size(size, version) =>
        {
            match proportional(height, root.min()) {
                Ok(choice) => choice,
                Err(scaled) => {
                    out.out_of_range(
                        "font_size",
                        height.into(),
                        scaled,
                        SMALLEST_HEIGHT.into()..=u8::MAX.into(),
                    );
                    return size;
                }
            }
        }
        FontSize::Proportional(height) => {
            proportional_to_fixed(height, root.min(), &scale.conversion.fonts, version)
        }
    };
    let replaced = matches!(size, FontSize::Proportional(_))
        && matches!(choice.size, FontSize::NonProportional(_));
    if choice.size != size {
        out.change(
            "font_size",
            name(size),
            name(choice.size),
            if replaced {
                ChangeKind::Presentation
            } else {
                ChangeKind::Font
            },
            choice.exactness,
            choice.reason.as_deref().unwrap_or(scale.root_reason()),
        );
    }
    if replaced {
        out.report(
            adaptation(
                "TERMINAL_PRESENTATION_APPROXIMATED",
                ValidationSeverity::Warning,
                format!(
                    "{} is replaced by {}: VT{} has no proportional fonts",
                    name(size),
                    name(choice.size),
                    u8::from(version)
                ),
            )
            .guidance(
                "Check the width of the text, or use a fixed font size in the reference design.",
            ),
        );
    }
    if choice.too_large {
        report_minimum(out, size, choice.size, root);
    }
    choice.size
}

/// Record that the style bit follows a proportional font's replacement.
pub(super) fn clear_proportional_style(out: &mut Recorder, scale: &ObjectScale<'_>) {
    out.change(
        "font_style.proportional",
        true,
        false,
        ChangeKind::Presentation,
        Exactness::Approximate,
        &no_proportional_fonts(scale.conversion.version),
    );
}

pub(super) fn no_proportional_fonts(version: VtVersion) -> String {
    format!("VT{} has no proportional fonts", u8::from(version))
}

fn report_minimum(out: &mut Recorder, original: FontSize, chosen: FontSize, root: Axes) {
    let (wanted, message) = match original {
        FontSize::NonProportional(size) => {
            let (width, height) = (scaled(size.width(), root.x), scaled(size.height(), root.y));
            (
                (Some(width), height),
                format!("{width}×{height} pixels per character"),
            )
        }
        FontSize::Proportional(size) => {
            let height = scaled(size, root.min());
            ((None, height), format!("a height of {height} pixels"))
        }
    };
    let mut diagnostic = adaptation(
        "TERMINAL_FONT_MINIMUM",
        ValidationSeverity::Warning,
        format!(
            "Scaling {} needs {message}, but {} is the smallest font",
            name(original),
            name(chosen)
        ),
    )
    .measure("wanted_height", wanted.1)
    .measure("chosen_size", name(chosen))
    .guidance(
        "Text in this font may clip or overlap here. Use a larger font and box in the reference \
         design, or shorten the text.",
    );
    if let Some(width) = wanted.0 {
        diagnostic = diagnostic.measure("wanted_width", width);
    }
    diagnostic.category = DiagnosticCategory::Text;
    out.report(diagnostic);
}

/// A scaled length rounded to hundredths, for display only.
fn scaled(length: u8, ratio: Ratio) -> f64 {
    (f64::from(length) * ratio.as_f64() * 100.0).round() / 100.0
}

/// Whether `length` pixels fit in `reference` scaled by `ratio`, exactly.
fn fits(length: u8, reference: u8, ratio: Ratio) -> bool {
    u64::from(length) * u64::from(ratio.denominator)
        <= u64::from(reference) * u64::from(ratio.numerator)
}

fn equals(length: u8, reference: u8, ratio: Ratio) -> bool {
    u64::from(length) * u64::from(ratio.denominator)
        == u64::from(reference) * u64::from(ratio.numerator)
}

fn fixed(
    size: NonProportionalFontSize,
    scale: Axes,
    supported: &[NonProportionalFontSize],
) -> Choice {
    let largest = |sizes: &[NonProportionalFontSize]| {
        sizes
            .iter()
            .copied()
            .filter(|candidate| {
                fits(candidate.width(), size.width(), scale.x)
                    && fits(candidate.height(), size.height(), scale.y)
            })
            .max_by_key(|candidate| {
                let (width, height) = (candidate.width(), candidate.height());
                (u16::from(width) * u16::from(height), height)
            })
    };
    let best = largest(&FIXED_FONT_SIZES);
    let Some(chosen) = largest(supported) else {
        return Choice {
            size: FontSize::NonProportional(SMALLEST),
            exactness: Exactness::Approximate,
            reason: Some(format!(
                "{} is the smallest fixed font size",
                font_size_name(SMALLEST)
            )),
            too_large: true,
        };
    };
    let exact = equals(chosen.width(), size.width(), scale.x)
        && equals(chosen.height(), size.height(), scale.y);
    Choice {
        size: FontSize::NonProportional(chosen),
        exactness: if exact {
            Exactness::Exact
        } else {
            Exactness::Approximate
        },
        reason: (!exact).then(|| match best {
            Some(best) if best != chosen => format!(
                "The terminal does not support {}; {} is the largest supported size that fits",
                font_size_name(best),
                font_size_name(chosen)
            ),
            _ => format!(
                "No fixed font size is {}×{}; {} is the largest that fits",
                scaled(size.width(), scale.x),
                scaled(size.height(), scale.y),
                font_size_name(chosen)
            ),
        }),
        too_large: false,
    }
}

/// Glyphs keep their proportions, so `ratio` is the smaller of both axes.
/// Fails with a height that does not fit the font size field.
fn proportional(height: u8, ratio: Ratio) -> Result<Choice, i64> {
    let scaled = ratio.position(height.into());
    let too_large = scaled < SMALLEST_HEIGHT.into() && !ratio.is_one();
    let size = if too_large {
        SMALLEST_HEIGHT
    } else {
        u8::try_from(scaled).map_err(|_| scaled)?
    };
    let exact = equals(size, height, ratio);
    Ok(Choice {
        size: FontSize::Proportional(size),
        exactness: if exact {
            Exactness::Exact
        } else {
            Exactness::Approximate
        },
        reason: (!exact).then(|| {
            if too_large {
                format!("{SMALLEST_HEIGHT} pixels is the smallest proportional font height")
            } else {
                "Proportional font heights are whole pixels".into()
            }
        }),
        too_large,
    })
}

fn proportional_to_fixed(
    height: u8,
    ratio: Ratio,
    supported: &[NonProportionalFontSize],
    version: VtVersion,
) -> Choice {
    let chosen = supported
        .iter()
        .copied()
        .filter(|candidate| fits(candidate.height(), height, ratio))
        .max_by_key(|candidate| (candidate.height(), std::cmp::Reverse(candidate.width())));
    let size = chosen.unwrap_or(SMALLEST);
    Choice {
        size: FontSize::NonProportional(size),
        exactness: Exactness::Approximate,
        reason: Some(format!(
            "{}; {} is the closest fixed size",
            no_proportional_fonts(version),
            font_size_name(size)
        )),
        too_large: chosen.is_none(),
    }
}
