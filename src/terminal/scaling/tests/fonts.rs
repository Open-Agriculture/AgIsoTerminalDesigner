//! Font size selection.

use super::*;
use crate::terminal::report::{ChangeKind, DiagnosticCategory, Exactness};
use ag_iso_stack::object_pool::object_attributes::NonProportionalFontSize as Font;

fn on_mask(size: FontSize) -> Design {
    let mut font = object!(FontAttributes 3, font_size: size);
    if let Object::FontAttributes(font) = &mut font {
        font.font_style.proportional = matches!(size, FontSize::Proportional(_));
        font.font_style.bold = true;
    }
    Design::new([
        object!(DataMask 1, object_refs: children(&[(2, 0, 0)])),
        object!(OutputString 2, width: 0, height: 0, font_attributes: null_or(3)),
        font,
    ])
}

fn with_fonts(mut profile: TerminalProfile, sizes: &[Font]) -> TerminalProfile {
    profile.font_sizes = Some(sizes.to_vec());
    profile
}

#[test]
fn fixed_fonts_use_the_largest_size_inside_the_scaled_cell() {
    for (size, mask, expected, exactness) in [
        // 8×10.67: 8×8, because 8×12 is too high.
        (Font::Px12x16, 320, Font::Px8x8, Exactness::Approximate),
        // 6×8 exactly.
        (Font::Px12x16, 240, Font::Px6x8, Exactness::Exact),
        // 24×32 exactly.
        (Font::Px12x16, 960, Font::Px24x32, Exactness::Exact),
        // 20×26.67: 16×24.
        (Font::Px12x16, 800, Font::Px16x24, Exactness::Approximate),
        // 40×40: 32×32.
        (Font::Px16x16, 1200, Font::Px32x32, Exactness::Approximate),
        // 213×320: nothing larger exists.
        (
            Font::Px128x192,
            800,
            Font::Px128x192,
            Exactness::Approximate,
        ),
    ] {
        let adapted = on_mask(fixed(size)).scale(&terminal(4, mask, (60, 60)));
        let font = converted!(adapted, FontAttributes 3);
        assert_eq!(font.font_size, fixed(expected), "{size:?} at {mask}");
        assert!(font.font_style.bold);
        assert_eq!(adapted.diagnostics, []);
        if size != expected {
            let change = change(&adapted, 3, "font_size");
            assert_eq!(
                (change.kind, change.exactness),
                (ChangeKind::Font, exactness)
            );
        }
    }
}

#[test]
fn font_changes_say_why() {
    let reason = |design: &Design, profile: &TerminalProfile| {
        let adapted = design.scale(profile);
        let change = change(&adapted, 3, "font_size").clone();
        (change.adapted, change.exactness, change.reason)
    };
    let design = on_mask(fixed(Font::Px12x16));
    assert_eq!(
        reason(&design, &terminal(4, 320, (60, 60))),
        (
            json!("8x8"),
            Exactness::Approximate,
            "No fixed font size is 8×10.67; 8x8 is the largest that fits".into()
        )
    );
    assert_eq!(
        reason(&design, &terminal(4, 240, (60, 60))),
        (
            json!("6x8"),
            Exactness::Exact,
            "Scaled with the data mask (from 480 to 240 pixels)".into()
        )
    );
    // Nothing scales, but the terminal lacks the size.
    let limited = with_fonts(terminal(4, 480, (60, 60)), &[Font::Px8x12, Font::Px16x16]);
    assert_eq!(
        reason(&design, &limited),
        (
            json!("8x12"),
            Exactness::Approximate,
            "The terminal does not support 12x16; 8x12 is the largest supported size that fits"
                .into()
        )
    );
}

#[test]
fn text_smaller_than_the_smallest_font_is_reported() {
    let adapted = on_mask(fixed(Font::Px12x16)).scale(&small());
    assert_eq!(
        converted!(adapted, FontAttributes 3).font_size,
        fixed(Font::Px6x8)
    );
    let warning = only(&adapted);
    assert_eq!(warning.code, "TERMINAL_FONT_MINIMUM");
    assert_eq!(warning.severity, ValidationSeverity::Warning);
    assert_eq!(warning.category, DiagnosticCategory::Text);
    assert_eq!(
        warning.measurements,
        [
            ("wanted_width".to_owned(), json!(5.0)),
            ("wanted_height".to_owned(), json!(6.67)),
            ("chosen_size".to_owned(), json!("6x8")),
        ]
        .into()
    );
    assert_eq!(
        change(&adapted, 3, "font_size").exactness,
        Exactness::Approximate
    );

    // The smallest font cannot shrink: nothing changes, but it is reported.
    let design = on_mask(fixed(Font::Px6x8));
    let adapted = design.scale(&small());
    assert_eq!(adapted.changes, []);
    assert_eq!(codes(&adapted), [("TERMINAL_FONT_MINIMUM", vec![3])]);
}

#[test]
fn one_warning_covers_both_uses_of_a_font() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(2, 0, 0)])),
        object!(Key 4, object_refs: children(&[(2, 0, 0)])),
        object!(OutputString 2, width: 0, height: 0, font_attributes: null_or(3)),
        object!(FontAttributes 3),
    ]);
    let adapted = design.scale(&terminal(4, 200, (60, 32)));
    assert_eq!(codes(&adapted), [("TERMINAL_FONT_MINIMUM", vec![3])]);
}

#[test]
fn an_approximation_in_either_place_makes_the_shared_font_approximate() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(2, 0, 0)])),
        object!(Key 4, object_refs: children(&[(2, 0, 0)])),
        object!(OutputString 2, width: 0, height: 0, font_attributes: null_or(3)),
        object!(FontAttributes 3, font_size: fixed(Font::Px16x24)),
    ]);
    // Exactly 8×12 on masks, 16×12.8 in designators.
    let adapted = design.scale(&terminal(4, 240, (60, 32)));
    assert_eq!(adapted.diagnostics, []);
    let change = change(&adapted, 3, "font_size");
    assert_eq!(change.adapted, json!("8x12"));
    assert_eq!(change.exactness, Exactness::Approximate);
}

#[test]
fn proportional_fonts_scale_their_height() {
    for (height, mask, expected, exactness) in [
        (24, 200, 10, Exactness::Exact),
        (25, 200, 10, Exactness::Approximate),
        (24, 800, 40, Exactness::Exact),
    ] {
        let adapted = on_mask(FontSize::Proportional(height)).scale(&terminal(4, mask, (60, 60)));
        let font = converted!(adapted, FontAttributes 3);
        assert_eq!(font.font_size, FontSize::Proportional(expected));
        assert!(font.font_style.proportional);
        assert_eq!(adapted.diagnostics, []);
        let change = change(&adapted, 3, "font_size");
        assert_eq!(change.original, json!(format!("proportional {height}")));
        assert_eq!(change.adapted, json!(format!("proportional {expected}")));
        assert_eq!(
            (change.kind, change.exactness),
            (ChangeKind::Font, exactness)
        );
    }
}

#[test]
fn proportional_fonts_stay_readable_and_in_range() {
    // 16 × 5/12 = 6.67.
    let adapted = on_mask(FontSize::Proportional(16)).scale(&small());
    assert_eq!(
        converted!(adapted, FontAttributes 3).font_size,
        FontSize::Proportional(8)
    );
    let warning = only(&adapted);
    assert_eq!(warning.code, "TERMINAL_FONT_MINIMUM");
    assert_eq!(warning.measurements["wanted_height"], json!(6.67));
    assert_eq!(warning.measurements["chosen_size"], json!("proportional 8"));

    let adapted = on_mask(FontSize::Proportional(192)).scale(&terminal(4, 960, (60, 60)));
    assert_eq!(
        converted!(adapted, FontAttributes 3).font_size,
        FontSize::Proportional(192)
    );
    let error = only(&adapted);
    assert_eq!(error.code, "TERMINAL_GEOMETRY_OUT_OF_RANGE");
    assert_eq!(error.measurements["value"], json!(384));
}

#[test]
fn proportional_text_fits_the_narrower_axis() {
    let mut design = Design::new([
        object!(Key 1, object_refs: children(&[(2, 0, 0)])),
        object!(OutputString 2, width: 0, height: 0, font_attributes: null_or(3)),
        object!(FontAttributes 3, font_size: FontSize::Proportional(32)),
    ]);
    design.designator = (120, 80);
    // Half the width and three quarters of the height.
    let adapted = design.scale(&terminal(4, 480, (60, 60)));
    assert_eq!(
        converted!(adapted, FontAttributes 3).font_size,
        FontSize::Proportional(16)
    );
}

#[test]
fn proportional_fonts_become_fixed_on_older_terminals() {
    for (height, mask, expected, minimum) in [
        // 24 pixels: 16×24.
        (24, 480, Font::Px16x24, false),
        // 16 pixels: the narrower of 12×16 and 16×16.
        (16, 480, Font::Px12x16, false),
        // 10 pixels: the narrower of 6×8 and 8×8.
        (24, 200, Font::Px6x8, false),
        // 6.67 pixels.
        (16, 200, Font::Px6x8, true),
    ] {
        let adapted = on_mask(FontSize::Proportional(height)).scale(&terminal(3, mask, (60, 60)));
        let font = converted!(adapted, FontAttributes 3);
        assert_eq!(font.font_size, fixed(expected), "{height} at {mask}");
        assert!(!font.font_style.proportional);
        assert!(font.font_style.bold);
        for property in ["font_size", "font_style.proportional"] {
            let change = change(&adapted, 3, property);
            assert_eq!(
                (change.kind, change.exactness),
                (ChangeKind::Presentation, Exactness::Approximate)
            );
        }
        let mut expected = vec![("TERMINAL_PRESENTATION_APPROXIMATED", vec![3])];
        if minimum {
            expected.push(("TERMINAL_FONT_MINIMUM", vec![3]));
        }
        assert_eq!(codes(&adapted), expected);
        assert_eq!(adapted.diagnostics[0].severity, ValidationSeverity::Warning);
    }
    // The replacement is a size the terminal supports.
    let limited = with_fonts(terminal(2, 480, (60, 60)), &[Font::Px16x16]);
    let adapted = on_mask(FontSize::Proportional(24)).scale(&limited);
    assert_eq!(
        converted!(adapted, FontAttributes 3).font_size,
        fixed(Font::Px16x16)
    );
}
