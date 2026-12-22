//! Macro operands and the references macros create.

use super::*;
use crate::{
    macro_authoring::{decode_macro_commands, encode_macro_instruction},
    terminal::report::{ChangeKind, Exactness},
};
use ag_iso_stack::object_pool::object_attributes::NonProportionalFontSize as Font;

pub(super) fn commands(instructions: &[&str]) -> Vec<u8> {
    instructions
        .iter()
        .flat_map(|instruction| {
            let mut words = instruction.split(' ').map(str::to_owned);
            let name = words.next().unwrap();
            let arguments: Vec<_> = words.collect();
            encode_macro_instruction(&name, &arguments, VtVersion::Version6).unwrap()
        })
        .collect()
}

/// The commands of a converted macro, as written by [`commands`].
fn decoded(adapted: &AdaptedPool, id: u16) -> Vec<String> {
    decode_macro_commands(&converted!(adapted, Macro id).commands, VtVersion::Version6)
        .unwrap()
        .into_iter()
        .map(|instruction| format!("{} {}", instruction.name, instruction.arguments.join(" ")))
        .collect()
}

/// Convert macro 50 on a mask that shows objects 10 and up.
fn convert(
    objects: impl IntoIterator<Item = Object>,
    instructions: &[&str],
    profile: &TerminalProfile,
) -> AdaptedPool {
    let objects: Vec<_> = objects.into_iter().collect();
    let refs: Vec<_> = objects
        .iter()
        .map(|object| (object.id().value(), 0, 0))
        .collect();
    let mut all = vec![object!(DataMask 1, object_refs: children(&refs))];
    all.extend(objects);
    all.push(object!(Macro 50, commands: commands(instructions)));
    let design = Design::new(all);
    let adapted = design.scale(profile);
    let length = |pool: &ObjectPool| match pool.object_by_id(id(50)) {
        Some(Object::Macro(object)) => object.commands.len(),
        _ => unreachable!(),
    };
    assert_eq!(length(&adapted.pool), length(&design.pool));
    adapted
}

/// Macro changes as `(property, original, adapted, exactness)`.
fn macro_changes(adapted: &AdaptedPool) -> Vec<(&str, Value, Value, Exactness)> {
    adapted
        .changes
        .iter()
        .filter(|change| change.object.id == 50)
        .map(|change| {
            assert_eq!(change.kind, ChangeKind::Macro);
            (
                change.property.as_str(),
                change.original.clone(),
                change.adapted.clone(),
                change.exactness,
            )
        })
        .collect()
}

#[test]
fn moves_scale_with_the_parent_and_never_disappear() {
    use Exactness::{Approximate, Exact};
    let adapted = convert(
        [
            object!(Container 10, object_refs: children(&[(11, 0, 0)])),
            object!(OutputRectangle 11),
        ],
        &[
            "execute-macro 9",
            "change-child-location 10 11 24 -12",
            "change-child-location 10 11 -1 25",
            "change-child-location 10 11 0 128",
        ],
        &small(),
    );
    assert_eq!(
        decoded(&adapted, 50),
        [
            "execute-macro 9",
            "change-child-location 10 11 10 -5",
            "change-child-location 10 11 -1 10",
            "change-child-location 10 11 0 53",
        ]
    );
    assert_eq!(
        macro_changes(&adapted),
        [
            ("commands[1].x", json!(24), json!(10), Exact),
            ("commands[1].y", json!(-12), json!(-5), Exact),
            // A move of -1 stays -1, so nothing is recorded for it.
            ("commands[2].y", json!(25), json!(10), Approximate),
            ("commands[3].y", json!(128), json!(53), Approximate),
        ]
    );
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn positions_scale_like_the_child_offsets_they_replace() {
    let adapted = convert(
        [
            object!(Container 10, width: 100, height: 100, object_refs: children(&[(12, 0, 0)])),
            object!(Button 11, width: 100, height: 40, object_refs: children(&[(12, 46, 16)])),
            object!(OutputRectangle 12, width: 0, height: 0),
        ],
        &[
            "change-child-position 10 12 99 -300",
            "change-child-position 11 12 46 16",
            "change-child-position 1 12 479 240",
        ],
        &small(),
    );
    assert_eq!(
        decoded(&adapted, 50),
        [
            "change-child-position 10 12 40 -125",
            // The button's face is 33×8 of 92×32.
            "change-child-position 11 12 16 4",
            "change-child-position 1 12 199 100",
        ]
    );
    assert_eq!(
        offsets(&converted!(adapted, Button 11).object_refs),
        [(16, 4)]
    );
    assert_eq!(
        change(&adapted, 50, "commands[1].x").reason,
        "Scaled with the content area of its button"
    );
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn sizes_scale_like_the_objects_they_resize() {
    let adapted = convert(
        [
            object!(OutputRectangle 10),
            object!(OutputLine 11),
            object!(OutputPolygon 12, width: 100, height: 100),
        ],
        &[
            "change-size 10 100 0",
            "change-end-point 11 480 1 1",
            "change-polygon-point 12 1 99 50",
            "change-polygon-scale 12 200 120",
        ],
        &small(),
    );
    assert_eq!(
        decoded(&adapted, 50),
        [
            "change-size 10 41 0",
            "change-end-point 11 200 1 1",
            "change-polygon-point 12 1 40 20",
            "change-polygon-scale 12 83 50",
        ]
    );
    assert_eq!(
        macro_changes(&adapted)
            .iter()
            .map(|change| change.0)
            .collect::<Vec<_>>(),
        [
            "commands[0].width",
            "commands[1].width",
            "commands[2].x",
            "commands[2].y",
            "commands[3].width",
            "commands[3].height",
        ]
    );
}

#[test]
fn square_objects_are_resized_in_proportion() {
    let design = Design::new([
        object!(Key 1, object_refs: children(&[(10, 0, 0)])),
        object!(OutputMeter 10, width: 30),
        object!(Macro 50, commands: commands(&["change-size 10 30 30", "change-attribute 10 1 30"])),
    ]);
    let adapted = design.scale(&terminal(4, 480, (120, 47)));
    assert_eq!(converted!(adapted, OutputMeter 10).width, 23);
    assert_eq!(
        decoded(&adapted, 50),
        ["change-size 10 23 23", "change-attribute 10 1 23"]
    );
}

#[test]
fn attributes_with_geometry_scale() {
    let adapted = convert(
        [
            object!(Button 10),
            object!(OutputArchedBarGraph 11),
            object!(PictureGraphic 12),
            object!(GraphicsContext 13, canvas_width: 100, canvas_height: 100),
            object!(OutputLine 14, line_attributes: null_or(20)),
            object!(LineAttributes 20),
        ],
        &[
            "change-attribute 10 1 120",
            "change-attribute 10 2 60",
            // Key code and background colour are not geometry.
            "change-attribute 10 5 120",
            "change-attribute 10 3 12",
            "change-attribute 11 8 24",
            "change-attribute 12 1 48",
            "change-attribute 13 1 24",
            // Viewport X of -24, sign-extended and padded with zeros.
            "change-attribute 13 3 4294967272",
            "change-attribute 13 3 65512",
            "change-attribute 13 9 99",
            "change-attribute 20 2 24",
        ],
        &small(),
    );
    assert_eq!(
        decoded(&adapted, 50),
        [
            "change-attribute 10 1 50",
            "change-attribute 10 2 25",
            "change-attribute 10 5 120",
            "change-attribute 10 3 12",
            "change-attribute 11 8 10",
            "change-attribute 12 1 20",
            "change-attribute 13 1 10",
            "change-attribute 13 3 4294967286",
            "change-attribute 13 3 65526",
            "change-attribute 13 9 40",
            "change-attribute 20 2 10",
        ]
    );
    let property = |property| change(&adapted, 50, property).original.clone();
    assert_eq!(property("commands[0].width"), json!(120));
    assert_eq!(property("commands[4].bar_graph_width"), json!(24));
    assert_eq!(property("commands[7].viewport_x"), json!(-24));
    assert_eq!(property("commands[8].viewport_x"), json!(-24));
    assert_eq!(property("commands[10].line_width"), json!(24));
}

#[test]
fn line_and_font_commands_scale() {
    let objects = || {
        [
            object!(OutputLine 10, line_attributes: null_or(20)),
            object!(OutputString 11, font_attributes: null_or(21)),
            object!(OutputString 12, font_attributes: null_or(22)),
            object!(OutputString 13, font_attributes: null_or(23)),
            object!(LineAttributes 20),
            object!(FontAttributes 21, font_size: fixed(Font::Px24x32)),
            object!(FontAttributes 22, font_size: FontSize::Proportional(48)),
            object!(FontAttributes 23, font_size: fixed(Font::Px24x32)),
        ]
    };
    let instructions = [
        "change-line-attributes 20 7 12 65535",
        // 32×48 to 13.3×20: 12×16.
        "change-font-attributes 21 1 8 0 1",
        // Proportional 48 to 20, by the style in the command.
        "change-font-attributes 21 1 48 0 129",
        // Font size attributes follow the mode of the font.
        "change-attribute 23 2 6",
        "change-attribute 22 2 48",
        "change-attribute 22 4 129",
    ];
    let adapted = convert(objects(), &instructions, &small());
    assert_eq!(
        decoded(&adapted, 50),
        [
            "change-line-attributes 20 7 5 65535",
            "change-font-attributes 21 1 3 0 1",
            "change-font-attributes 21 1 20 0 129",
            "change-attribute 23 2 2",
            "change-attribute 22 2 20",
            "change-attribute 22 4 129",
        ]
    );
    let sizes: Vec<_> = macro_changes(&adapted)
        .into_iter()
        .filter(|(property, ..)| property.ends_with("font_size"))
        .map(|(_, original, adapted, exactness)| (original, adapted, exactness))
        .collect();
    use Exactness::{Approximate, Exact};
    assert_eq!(
        sizes,
        [
            (json!("32x48"), json!("12x16"), Approximate),
            (json!("proportional 48"), json!("proportional 20"), Exact),
            (json!("24x32"), json!("8x12"), Approximate),
            (json!("proportional 48"), json!("proportional 20"), Exact),
        ]
    );
    assert_eq!(adapted.diagnostics, []);

    // Without proportional fonts every one of them is a fixed size.
    let adapted = convert(objects(), &instructions, &terminal(3, 200, (60, 60)));
    assert_eq!(
        decoded(&adapted, 50),
        [
            "change-line-attributes 20 7 5 65535",
            "change-font-attributes 21 1 3 0 1",
            // The highest size within 20 pixels, and the narrowest of those.
            "change-font-attributes 21 1 3 0 1",
            "change-attribute 23 2 2",
            "change-attribute 22 2 3",
            "change-attribute 22 4 1",
        ]
    );
    assert_eq!(
        converted!(adapted, FontAttributes 22).font_size,
        fixed(Font::Px12x16)
    );
    let approximated: Vec<_> = codes(&adapted);
    assert_eq!(
        approximated,
        [
            ("TERMINAL_PRESENTATION_APPROXIMATED", vec![22]),
            ("TERMINAL_PRESENTATION_APPROXIMATED", vec![50, 21]),
            ("TERMINAL_PRESENTATION_APPROXIMATED", vec![50, 22]),
            ("TERMINAL_PRESENTATION_APPROXIMATED", vec![50, 22]),
        ]
    );
}

#[test]
fn a_font_size_is_read_in_the_mode_the_macro_has_set() {
    let run = |size, instructions: &[&str], profile| {
        let objects = [
            object!(OutputString 10, font_attributes: null_or(21)),
            object!(FontAttributes 21, font_size: size),
        ];
        let adapted = convert(objects, instructions, &profile);
        (decoded(&adapted, 50).pop().unwrap(), blocked(&adapted))
    };
    let half = |vt| terminal(vt, 240, (60, 60));
    let (large, tall) = (fixed(Font::Px24x32), FontSize::Proportional(48));
    // Fixed to proportional: 24 is a height, also after Change Font Attributes.
    let style = "change-attribute 21 4 128";
    let size = "change-attribute 21 2 24";
    let (last, blocks) = run(large, &[style, size], half(4));
    assert_eq!((last.as_str(), blocks), ("change-attribute 21 2 12", false));
    let both = "change-font-attributes 21 1 40 0 128";
    let (last, blocks) = run(large, &[both, size], half(4));
    assert_eq!((last.as_str(), blocks), ("change-attribute 21 2 12", false));
    // Without proportional fonts, 24 becomes a fixed size of up to 12 pixels.
    let (last, blocks) = run(large, &[style, size], half(3));
    assert_eq!((last.as_str(), blocks), ("change-attribute 21 2 2", false));
    // Proportional to fixed: 6 is 24×32, not six pixels.
    let (last, blocks) = run(
        tall,
        &["change-attribute 21 4 0", "change-attribute 21 2 6"],
        half(4),
    );
    assert_eq!((last.as_str(), blocks), ("change-attribute 21 2 3", false));
}

/// Macro 50 writes only a size to a font that Macro 51 can switch.
fn size_after_switch(font_size: FontSize, size: &str, first: &str) -> Design {
    let size = format!("change-attribute 21 2 {size}");
    Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(OutputString 10, font_attributes: null_or(21)),
        object!(FontAttributes 21, font_size: font_size),
        object!(Macro 50, commands: commands(&[size.as_str()])),
        object!(Macro 51, commands: commands(&[first])),
    ])
}

#[test]
fn a_font_size_whose_mode_another_macro_changes_is_refused() {
    let design = |first| size_after_switch(fixed(Font::Px24x32), "12", first);
    let adapted = design("change-attribute 21 4 128").scale(&small());
    let finding = only(&adapted);
    assert_eq!(finding.code, "TERMINAL_MACRO_UNSCALABLE");
    assert_eq!(finding.severity, ValidationSeverity::Error);
    assert!(finding
        .guidance
        .contains("Set the font style before the size"));
    assert_eq!(codes(&adapted)[0].1, [50, 21]);
    assert_eq!(decoded(&adapted, 50), ["change-attribute 21 2 12"]);
    // Another style that keeps the font fixed changes nothing.
    let adapted = design("change-attribute 21 4 1").scale(&small());
    assert_eq!(adapted.diagnostics, []);
    // Nothing is converted at the same size, so nothing is unclear.
    let same = terminal(4, 480, (60, 60));
    let adapted = design("change-attribute 21 4 128").scale(&same);
    assert_eq!(adapted.diagnostics, []);
    // Unless the terminal lacks the fixed size, or every proportional font.
    let limited = TerminalProfile {
        font_sizes: Some(vec![Font::Px8x12]),
        ..same
    };
    for lacking in [limited, terminal(3, 480, (60, 60))] {
        let adapted = design("change-attribute 21 4 128").scale(&lacking);
        assert!(codes(&adapted).contains(&("TERMINAL_MACRO_UNSCALABLE", vec![50, 21])));
        assert!(blocked(&adapted));
    }
}

#[test]
fn a_font_size_with_one_meaning_needs_no_mode() {
    let switch = "change-attribute 21 4 128";
    // Fixed sizes end at 14, so 24 is a height: 24 × 5/12 = 10.
    let adapted = size_after_switch(fixed(Font::Px24x32), "24", switch).scale(&small());
    assert!(!blocked(&adapted), "{:#?}", adapted.diagnostics);
    assert_eq!(decoded(&adapted, 50), ["change-attribute 21 2 10"]);
    // Heights start at 8, so 6 is 24x32: at most 10×13.33 pixels.
    let adapted = size_after_switch(fixed(Font::Px24x32), "6", switch).scale(&small());
    assert!(!blocked(&adapted), "{:#?}", adapted.diagnostics);
    assert_eq!(decoded(&adapted, 50), ["change-attribute 21 2 2"]);
    // VT3 only has fixed sizes, also at the same mask size.
    let first = "change-font-attributes 21 1 3 0 0";
    let design = size_after_switch(FontSize::Proportional(16), "24", first);
    let adapted = design.scale(&terminal(3, 480, (60, 60)));
    assert!(!blocked(&adapted), "{:#?}", adapted.diagnostics);
    assert_eq!(decoded(&adapted, 50), ["change-attribute 21 2 5"]);
}

#[test]
fn font_sizes_the_standard_does_not_define_are_reported() {
    let objects = [
        object!(OutputString 10, font_attributes: null_or(20)),
        object!(FontAttributes 20, font_size: fixed(Font::Px24x32)),
    ];
    let instructions = [
        "change-font-attributes 20 1 99 0 0",
        "change-attribute 20 2 300",
    ];
    let adapted = convert(objects.clone(), &instructions, &small());
    assert_eq!(
        codes(&adapted),
        [
            ("TERMINAL_MACRO_UNSCALABLE", vec![50, 20]),
            ("TERMINAL_MACRO_UNSCALABLE", vec![50, 20]),
        ]
    );
    assert_eq!(adapted.diagnostics[1].measurements["value"], json!(300));
    assert_eq!(macro_changes(&adapted), []);
    // Nothing needs scaling, so nothing is wrong with the conversion.
    let adapted = convert(objects, &instructions, &terminal(4, 480, (60, 60)));
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn drawing_commands_scale() {
    let adapted = convert(
        [object!(GraphicsContext 10, canvas_width: 240, canvas_height: 240)],
        &[
            "graphics-context 10 set-cursor 120 239",
            "graphics-context 10 move-cursor -24 1",
            "graphics-context 10 set-foreground-colour 120",
            "graphics-context 10 erase-rectangle 120 60",
            "graphics-context 10 draw-point 24 0",
            "graphics-context 10 draw-line 25 -1",
            "graphics-context 10 draw-rectangle 48 24",
            "graphics-context 10 draw-closed-ellipse 48 0",
            "graphics-context 10 draw-polygon 3 24 0 24 24 1 0",
            "graphics-context 10 draw-text opaque Speed",
            "graphics-context 10 pan-viewport -120 24",
            "graphics-context 10 zoom-viewport 2",
            "graphics-context 10 pan-and-zoom-viewport 24 48 2",
            "graphics-context 10 change-viewport-size 240 120",
        ],
        &small(),
    );
    assert_eq!(
        decoded(&adapted, 50),
        [
            "graphics-context 10 set-cursor 50 99",
            "graphics-context 10 move-cursor -10 1",
            "graphics-context 10 set-foreground-colour 120",
            "graphics-context 10 erase-rectangle 50 25",
            "graphics-context 10 draw-point 10 0",
            "graphics-context 10 draw-line 10 -1",
            "graphics-context 10 draw-rectangle 20 10",
            "graphics-context 10 draw-closed-ellipse 20 0",
            // The last point does not close the shape in the design either.
            "graphics-context 10 draw-polygon 3 10 0 10 10 1 0",
            "graphics-context 10 draw-text opaque Speed",
            "graphics-context 10 pan-viewport -50 10",
            "graphics-context 10 zoom-viewport 2",
            "graphics-context 10 pan-and-zoom-viewport 10 20 2",
            "graphics-context 10 change-viewport-size 100 50",
        ]
    );
    assert_eq!(
        change(&adapted, 50, "commands[5].x").exactness,
        Exactness::Approximate
    );
    assert_eq!(
        change(&adapted, 50, "commands[8].points[1].y").adapted,
        json!(10)
    );
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn copying_a_scaled_drawing_into_a_picture_is_refused() {
    let objects = [
        object!(GraphicsContext 10),
        object!(PictureGraphic 11, width: 0),
    ];
    let instructions = [
        "graphics-context 10 copy-canvas-to-picture-graphic 11",
        "graphics-context 10 copy-viewport-to-picture-graphic 11",
    ];
    let adapted = convert(objects.clone(), &instructions, &small());
    assert_eq!(
        codes(&adapted),
        [
            ("TERMINAL_MACRO_UNSCALABLE", vec![50, 10, 11]),
            ("TERMINAL_MACRO_UNSCALABLE", vec![50, 10, 11]),
        ]
    );
    assert!(adapted
        .diagnostics
        .iter()
        .all(
            |diagnostic| diagnostic.severity == ValidationSeverity::Error
                && !diagnostic.guidance.is_empty()
        ));
    let adapted = convert(objects, &instructions, &terminal(4, 480, (120, 80)));
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn operands_that_do_not_fit_are_reported_and_kept() {
    let adapted = convert(
        [
            object!(Container 10, object_refs: children(&[(11, 0, 0)])),
            object!(OutputRectangle 11),
        ],
        &[
            "change-child-location 10 11 100 -60",
            "change-size 11 40000 10",
        ],
        &terminal(4, 960, (60, 60)),
    );
    assert_eq!(
        decoded(&adapted, 50),
        [
            "change-child-location 10 11 100 -120",
            "change-size 11 40000 20",
        ]
    );
    let errors: Vec<_> = adapted
        .diagnostics
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.code, "TERMINAL_GEOMETRY_OUT_OF_RANGE");
            let measured = |name| diagnostic.measurements[name].clone();
            (measured("property"), measured("value"), measured("maximum"))
        })
        .collect();
    assert_eq!(
        errors,
        [
            (json!("commands[0].x"), json!(200), json!(128)),
            (json!("commands[1].width"), json!(80_000), json!(65_535)),
        ]
    );
}

#[test]
fn macros_that_change_a_shared_object_conflict() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0), (11, 0, 0)])),
        object!(Key 2, object_refs: children(&[(10, 0, 0), (12, 0, 0)])),
        // Equal in both places until a macro resizes it.
        object!(OutputRectangle 10, width: 0, height: 0),
        object!(OutputRectangle 11, width: 48, height: 24),
        object!(OutputRectangle 12, width: 48, height: 24),
        object!(Macro 50, commands: commands(&[
            "change-size 11 48 24",
            "change-size 12 48 24",
            "change-size 10 48 0",
        ])),
    ]);
    let adapted = design.scale(&terminal(4, 200, (120, 80)));
    let conflict = only(&adapted);
    assert_conflict(conflict, &[50, 10, 1, 2]);
    assert_eq!(
        conflict.measurements,
        [("commands[2].width".to_owned(), needs(20, 96))].into()
    );
    assert_eq!(
        decoded(&adapted, 50),
        [
            "change-size 11 20 10",
            "change-size 12 96 32",
            "change-size 10 20 0",
        ]
    );
}

#[test]
fn macros_place_the_objects_they_refer_to() {
    let rectangle = |id| object!(OutputRectangle id, width: 48, height: 24);
    let font = |id| object!(FontAttributes id, font_size: fixed(Font::Px12x16));
    let design = Design::new([
        object!(DataMask 1),
        object!(Key 2, object_refs: children(&[
            (10, 0, 0), (11, 0, 0), (12, 0, 0), (13, 0, 0), (14, 0, 0), (15, 0, 0), (16, 0, 0),
        ])),
        object!(ObjectPointer 10),
        object!(OutputList 11, list_items: vec![NullableObjectId::NULL]),
        object!(OutputString 12, font_attributes: null_or(30)),
        object!(GraphicsContext 13),
        object!(OutputLine 14),
        object!(ScaledGraphic 15),
        object!(ExternalObjectPointer 16),
        object!(FillAttributes 17),
        rectangle(20),
        rectangle(21),
        rectangle(22),
        object!(PictureGraphic 23, width: 30),
        rectangle(24),
        object!(PictureGraphic 25, width: 30),
        object!(PictureGraphic 26, width: 30),
        font(30),
        font(31),
        font(32),
        object!(LineAttributes 33, line_width: 3),
        object!(LineAttributes 34, line_width: 3),
        object!(Macro 50, commands: commands(&[
            "change-numeric-value 10 20",
            "change-list-item 11 0 21",
            "change-list-item 11 0 null",
            "graphics-context 13 draw-vt-object 22",
            "change-attribute 15 5 23",
            "change-attribute 16 1 24",
            "change-fill-attributes 17 3 1 25",
            "change-attribute 17 3 26",
            "change-attribute 12 4 31",
            "graphics-context 13 set-font-attributes 32",
            "change-attribute 14 1 33",
            "graphics-context 13 set-line-attributes 34",
            // Not a reference to this pool.
            "change-numeric-value 16 1",
        ])),
    ]);
    let adapted = design.scale(&terminal(4, 200, (120, 80)));
    // Everything has a place, and it is the key.
    assert_eq!(adapted.diagnostics, []);
    for id in [20, 21, 22, 24] {
        let rectangle = converted!(adapted, OutputRectangle id);
        assert_eq!((rectangle.width, rectangle.height), (96, 32), "object {id}");
    }
    // Fill patterns and the pictures of Scaled Graphics keep their resolution.
    assert_eq!(converted!(adapted, PictureGraphic 23).width, 30);
    assert_eq!(converted!(adapted, PictureGraphic 25).width, 30);
    assert_eq!(converted!(adapted, PictureGraphic 26).width, 30);
    for id in [30, 31, 32] {
        let font = converted!(adapted, FontAttributes id);
        assert_eq!(font.font_size, fixed(Font::Px16x16), "font {id}");
    }
    for id in [33, 34] {
        assert_eq!(converted!(adapted, LineAttributes id).line_width, 4);
    }
}

#[test]
fn a_font_only_a_macro_uses_on_the_other_side_conflicts() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(Key 2, object_refs: children(&[(11, 0, 0)])),
        object!(OutputString 10, width: 0, height: 0, font_attributes: null_or(20)),
        object!(OutputString 11, width: 0, height: 0),
        object!(FontAttributes 20, font_size: fixed(Font::Px24x32)),
        object!(Macro 50, commands: commands(&["change-attribute 11 4 20"])),
    ]);
    let adapted = design.scale(&terminal(4, 200, (120, 80)));
    assert_conflict(only(&adapted), &[20, 10, 11]);
}

#[test]
fn streams_that_cannot_be_decoded_are_left_alone() {
    let mut bytes = commands(&["change-size 10 100 100"]);
    bytes.extend([0xA6, 10, 0, 100]);
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(OutputRectangle 10),
        object!(Macro 50, commands: bytes.clone()),
        // Commands on missing objects and objects without this geometry.
        object!(Macro 51, commands: commands(&[
            "change-size 999 100 100",
            "change-child-position 10 1 100 100",
            "change-end-point 10 100 100 0",
            "change-font-attributes 10 1 5 0 0",
            "change-polygon-point 10 0 100 100",
            "graphics-context 10 draw-line 100 100",
        ])),
    ]);
    let adapted = design.scale(&small());
    assert_eq!(converted!(adapted, Macro 50).commands, bytes);
    assert_eq!(adapted.pool.objects()[3], design.pool.objects()[3]);
    assert_eq!(adapted.diagnostics, []);
}
