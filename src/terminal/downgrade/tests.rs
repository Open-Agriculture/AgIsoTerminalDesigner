use super::*;
use crate::terminal::{text_fit::fixtures::*, ObjectIdentity};
use ag_iso_stack::object_pool::{
    object::VtString,
    object_attributes::{
        FontType, FormatType, HorizontalAlignment, NonProportionalFontSize, VerticalAlignment,
    },
    ObjectId,
};
use serde_json::json;

const TEXT: u16 = 10;
const REPLACED: &str = "TERMINAL_PRESENTATION_REPLACED";
const APPROXIMATED: &str = "TERMINAL_PRESENTATION_APPROXIMATED";
const REFUSED: &str = "TERMINAL_DOWNGRADE_REFUSED";

fn child_y(pool: &ObjectPool, owner: u16, position: usize) -> i16 {
    crate::operations::object_refs(get(pool, owner)).unwrap()[position]
        .offset
        .y
}

/// Vertical justification and height of a text object.
fn shape(pool: &ObjectPool, id: u16) -> (VerticalAlignment, u16) {
    let text_box = crate::terminal::text_fit::texts::TextBox::of(get(pool, id)).unwrap();
    (text_box.justification.vertical, text_box.height)
}

fn macro_bytes(pool: &ObjectPool, id: u16) -> &[u8] {
    match get(pool, id) {
        Object::Macro(object) => &object.commands,
        _ => panic!("object {id} is not a macro"),
    }
}

fn codes(adapted: &AdaptedPool, id: u16) -> Vec<&str> {
    adapted
        .diagnostics
        .iter()
        .filter(|d| d.objects[0].id == id)
        .map(|d| d.code.as_str())
        .collect()
}

/// The text object was replaced exactly, approximately or refused.
#[track_caller]
fn assert_code(fixture: &Fixture, code: &str) -> AdaptedPool {
    let adapted = fixture.downgraded();
    assert_eq!(codes(&adapted, TEXT), [code], "{:#?}", adapted.diagnostics);
    adapted
}

#[track_caller]
fn assert_refused(fixture: &Fixture, reason: &str) {
    let adapted = assert_code(fixture, REFUSED);
    let message = &messages(&adapted.diagnostics, REFUSED, TEXT)[0];
    assert!(message.contains(reason), "{message}");
    assert!(adapted.diagnostics[0].blocks_export());
    assert!(!adapted.diagnostics[0].guidance.is_empty());
    assert_eq!(adapted.pool, fixture.pool);
    assert!(adapted.changes.is_empty());
}

fn justification_errors(pool: &ObjectPool) -> usize {
    crate::vt_compatibility::validate_pool_compatibility(pool, VtVersion::Version3)
        .iter()
        .filter(|d| d.message.contains("justification"))
        .count()
}

#[test]
fn middle_text_moves_down_by_half_the_free_height() {
    let fixture = Fixture::new([mask(&[(TEXT, 10, 20)]), middle(TEXT, (100, 40), "Hello")]);
    assert_eq!(justification_errors(&fixture.pool), 1);

    let adapted = assert_code(&fixture, REPLACED);

    // (40 − 16) / 2 = 12: the bottom edge stays at 60.
    assert_eq!(shape(&adapted.pool, TEXT), (VerticalAlignment::Top, 28));
    assert_eq!(child_y(&adapted.pool, MASK, 0), 32);
    assert_eq!(justification_errors(&adapted.pool), 0);
    let changes: Vec<_> = adapted
        .changes
        .iter()
        .map(|c| {
            (
                c.object.id,
                c.property.as_str(),
                c.original.clone(),
                c.adapted.clone(),
            )
        })
        .collect();
    assert_eq!(
        changes,
        [
            (
                TEXT,
                "justification.vertical",
                json!("Middle"),
                json!("Top")
            ),
            (TEXT, "height", json!(40), json!(28)),
            (MASK, "object_refs[0].offset.y", json!(20), json!(32)),
        ]
    );
    assert!(adapted
        .changes
        .iter()
        .all(|c| { c.kind == ChangeKind::Presentation && c.exactness == Exactness::Exact }));
    assert_eq!(adapted.diagnostics[0].severity, ValidationSeverity::Info);
}

#[test]
fn bottom_text_moves_down_by_the_free_height_for_every_text_object() {
    for object_type in [
        "output string",
        "input string",
        "output number",
        "input number",
    ] {
        macro_rules! bottom {
            ($builder:ident) => {
                $builder(TEXT, |o| {
                    (o.width, o.height) = (100, 41);
                    o.font_attributes = FONT.into();
                    o.options.transparent = true;
                    o.justification.vertical = VerticalAlignment::Bottom;
                    o.justification.horizontal = HorizontalAlignment::Right;
                })
            };
        }
        let object = match object_type {
            "output string" => bottom!(output_string),
            "input string" => bottom!(input_string),
            "output number" => bottom!(output_number),
            _ => bottom!(input_number),
        };
        let fixture = Fixture::new([mask(&[(TEXT, 0, -5)]), object]);
        let input = object_type.starts_with("input");
        let adapted = assert_code(&fixture, if input { APPROXIMATED } else { REPLACED });
        assert_eq!(shape(&adapted.pool, TEXT), (VerticalAlignment::Top, 16));
        assert_eq!(child_y(&adapted.pool, MASK, 0), 20, "{object_type}");
        assert_eq!(justification_errors(&adapted.pool), 0);
    }
}

#[test]
fn every_placement_in_every_parent_moves() {
    let fixture = Fixture::new([
        mask(&[(TEXT, 0, 0), (20, 0, 100), (TEXT, 100, 7)]),
        container(20, |c| {
            (c.width, c.height) = (100, 60);
            c.object_refs = children(&[(TEXT, 0, 3)]);
        }),
        middle(TEXT, (100, 40), "Hello"),
    ]);
    let adapted = assert_code(&fixture, REPLACED);
    assert_eq!(child_y(&adapted.pool, MASK, 0), 12);
    assert_eq!(child_y(&adapted.pool, MASK, 1), 100);
    assert_eq!(child_y(&adapted.pool, MASK, 2), 19);
    assert_eq!(child_y(&adapted.pool, 20, 0), 15);
    assert_eq!(shape(&adapted.pool, TEXT).1, 28);
}

#[test]
fn text_that_fills_its_box_only_changes_its_justification() {
    let height = |height| Fixture::new([mask(&[(TEXT, 0, 9)]), middle(TEXT, (100, height), "Hi")]);
    // One free pixel cannot be halved, so nothing moves.
    for (box_height, code) in [(16, REPLACED), (17, REPLACED), (12, APPROXIMATED)] {
        let adapted = assert_code(&height(box_height), code);
        assert_eq!(
            shape(&adapted.pool, TEXT),
            (VerticalAlignment::Top, box_height)
        );
        assert_eq!(child_y(&adapted.pool, MASK, 0), 9);
        assert_eq!(adapted.changes.len(), 1);
    }
    let cut = height(12).downgraded();
    assert!(cut.diagnostics[0].message.contains("cut off"));
}

#[test]
fn wrapped_lines_count_towards_the_text_height() {
    // Five 12 px cells per line: "Hello" and "world".
    let wrapped = |edit: fn(&mut ag_iso_stack::object_pool::object::OutputString)| {
        let mut text = middle(TEXT, (60, 52), "Hello world");
        if let Object::OutputString(text) = &mut text {
            text.options.auto_wrap = true;
            edit(text);
        }
        let variable = string_variable(11, |v| v.value = "Hello world".into());
        Fixture::new([mask(&[(TEXT, 0, 0)]), text, variable])
    };
    // 11 characters could take three lines, so other text may be off-centre.
    let adapted = assert_code(&wrapped(|_| {}), APPROXIMATED);
    assert_eq!(shape(&adapted.pool, TEXT).1, 42);
    assert_eq!(child_y(&adapted.pool, MASK, 0), 10);
    // Ten characters fill at most the two lines they already use.
    let adapted = assert_code(&wrapped(|t| t.value = "Hello worl".into()), REPLACED);
    assert_eq!(child_y(&adapted.pool, MASK, 0), 10);
    let adapted = assert_code(&wrapped(|t| t.variable_reference = 11.into()), APPROXIMATED);
    assert_eq!(child_y(&adapted.pool, MASK, 0), 10);
    // Without wrapping, a variable keeps one line.
    let adapted = assert_code(
        &wrapped(|t| {
            t.options.auto_wrap = false;
            t.variable_reference = 11.into();
        }),
        REPLACED,
    );
    assert_eq!(child_y(&adapted.pool, MASK, 0), 18);
}

#[test]
fn placements_without_a_position_are_refused() {
    let text = || middle(TEXT, (100, 40), "Hello");
    let shown_by_value = Fixture::new([
        mask(&[(TEXT, 0, 0), (20, 0, 50)]),
        object_pointer(20, |p| p.value = TEXT.into()),
        text(),
    ]);
    assert_refused(&shown_by_value, "Object Pointer 20 shows the object");

    let mut allowed = Fixture::new([
        mask(&[(TEXT, 0, 0), (20, 0, 50)]),
        object_pointer(20, |_| {}),
        text(),
    ]);
    allowed.allowed_references.insert(20, vec![TEXT]);
    allowed.names.insert(20, "Selector".into());
    assert_refused(&allowed, "Object Pointer \"Selector\" (20) shows");

    let set_by_macro = Fixture::new([
        mask(&[(TEXT, 0, 0), (20, 0, 50)]),
        object_pointer(20, |_| {}),
        commands(30, &[&[0xA8, 20, 0, 0xFF, TEXT as u8, 0, 0, 0]]),
        text(),
    ]);
    assert_refused(&set_by_macro, "Object Pointer 20");

    let list = |items: Vec<u16>, bytes: &[u8]| {
        Fixture::new([
            mask(&[(20, 0, 0)]),
            input_list(20, |l| {
                l.list_items = items.into_iter().map(Into::into).collect()
            }),
            commands(30, &[bytes]),
            text(),
        ])
    };
    assert_refused(&list(vec![TEXT], &[]), "Input List 20");
    let by_macro = [0xB1, 20, 0, 0, TEXT as u8, 0, 0xFF, 0xFF];
    assert_refused(&list(vec![FONT], &by_macro), "Input List 20");

    // A box that its text fills has nothing to move, so a pointer is fine.
    let filled = Fixture::new([
        mask(&[(20, 0, 50)]),
        object_pointer(20, |p| p.value = TEXT.into()),
        middle(TEXT, (100, 16), "Hello"),
    ]);
    assert_code(&filled, REPLACED);
}

#[test]
fn an_unplaced_object_keeps_its_box() {
    let fixture = Fixture::new([middle(TEXT, (100, 40), "Hello")]);
    let adapted = assert_code(&fixture, APPROXIMATED);
    assert_eq!(shape(&adapted.pool, TEXT), (VerticalAlignment::Top, 40));
}

#[test]
fn inputs_only_move_where_nobody_touches_them() {
    let mut fixture = Fixture::new([
        mask(&[(TEXT, 0, 0)]),
        input_number(TEXT, |o| {
            (o.width, o.height) = (100, 40);
            o.font_attributes = FONT.into();
            o.justification.vertical = VerticalAlignment::Middle;
        }),
    ]);
    let adapted = assert_code(&fixture, APPROXIMATED);
    assert_eq!(shape(&adapted.pool, TEXT), (VerticalAlignment::Top, 28));
    assert_eq!(child_y(&adapted.pool, MASK, 0), 12);

    fixture.profile.touchscreen = Some(true);
    assert_refused(&fixture, "move the area that operators touch");
    fixture.profile.touchscreen = None;
    assert_refused(
        &fixture,
        "not known whether this terminal has a touchscreen",
    );
}

#[test]
fn known_runtime_text_must_have_the_same_number_of_lines() {
    let with_text = |text: &[u8]| {
        Fixture::new([
            mask(&[(TEXT, 0, 0)]),
            middle(TEXT, (100, 40), "Hello"),
            commands(30, &[&change_string(TEXT as u8, text)]),
        ])
    };
    assert_code(&with_text(b"Bye"), REPLACED);
    assert_refused(
        &with_text(b"Hello\nyou"),
        "Macro 30 sets text with 2 lines instead of 1 line",
    );

    // The same through a String Variable.
    let variable = Fixture::new([
        mask(&[(TEXT, 0, 0)]),
        output_string(TEXT, |o| {
            (o.width, o.height) = (100, 40);
            o.font_attributes = FONT.into();
            o.justification.vertical = VerticalAlignment::Middle;
            o.variable_reference = 11.into();
        }),
        string_variable(11, |v| v.value = "Hello".into()),
        commands(30, &[&change_string(11, b"a\r\nb\r\nc")]),
    ]);
    assert_refused(&variable, "3 lines instead of 1 line");
    // A second variable that a Macro selects.
    let selected = Fixture::new([
        mask(&[(TEXT, 0, 0)]),
        middle(TEXT, (100, 40), "Hello"),
        string_variable(11, |v| v.value = "a\nb".into()),
        commands(30, &[&[0xAF, TEXT as u8, 0, 6, 11, 0, 0, 0]]),
    ]);
    assert_refused(&selected, "Macro 30 sets text with 2 lines");
}

#[test]
fn macros_that_place_or_resize_the_box_follow_it() {
    let text = TEXT as u8;
    // Same height, another width; relative moves need no change.
    let fixture = Fixture::new([
        mask(&[(TEXT, 0, 0)]),
        middle(TEXT, (100, 40), "Hello"),
        commands(
            30,
            &[
                &[0xA5, 1, 0, text, 0, 130, 120, 0xFF],
                &[0xB4, 1, 0, text, 0, 5, 0, 0xFE, 0xFF],
                &[0xB4, 1, 0, 99, 0, 5, 0, 6, 0],
                &[0xA6, text, 0, 120, 0, 40, 0, 0xFF],
                &[0xAF, text, 0, 2, 40, 0, 0, 0],
            ],
        ),
    ]);
    // Relative moves can end anywhere, so only a transparent box is safe.
    assert_refused(&fixture, "background");
    let mut fixture = fixture;
    if let Object::OutputString(o) = &mut fixture.pool.objects_mut()[2] {
        o.options.transparent = true;
    }
    let adapted = assert_code(&fixture, REPLACED);
    assert_eq!(
        macro_bytes(&adapted.pool, 30),
        [
            [0xA5, 1, 0, text, 0, 130, 120, 0xFF].as_slice(),
            // −2 + 12 = 10
            &[0xB4, 1, 0, text, 0, 5, 0, 10, 0],
            &[0xB4, 1, 0, 99, 0, 5, 0, 6, 0],
            &[0xA6, text, 0, 120, 0, 28, 0, 0xFF],
            &[0xAF, text, 0, 2, 28, 0, 0, 0],
        ]
        .concat()
    );
    let operands: Vec<_> = adapted
        .changes
        .iter()
        .filter(|c| c.kind == ChangeKind::Macro)
        .map(|c| (c.object.id, c.property.as_str(), &c.original, &c.adapted))
        .collect();
    assert_eq!(
        operands,
        [
            (30, "commands[1].y", &json!(-2), &json!(10)),
            (30, "commands[3].height", &json!(40), &json!(28)),
            (30, "commands[4].value", &json!(40), &json!(28)),
        ]
    );
}

#[test]
fn macros_that_change_where_the_text_belongs_are_refused() {
    let text = TEXT as u8;
    let with = |command: &[u8]| {
        Fixture::new([
            mask(&[(TEXT, 0, 0)]),
            middle(TEXT, (100, 40), "Hello"),
            font(3, NonProportionalFontSize::Px8x12),
            font(4, NonProportionalFontSize::Px16x16),
            commands(30, &[command]),
        ])
    };
    assert_refused(
        &with(&[0xA6, text, 0, 100, 0, 60, 0, 0xFF]),
        "Macro 30 changes the size to 100×60",
    );
    assert_refused(
        &with(&[0xAF, text, 0, 2, 60, 0, 0, 0]),
        "changes the size to 100×60",
    );
    assert_refused(
        &with(&[0xAF, text, 0, 4, 3, 0, 0, 0]),
        "Macro 30 changes the font",
    );
    // 8x12 through Change Font Attributes and through Change Attribute.
    assert_refused(
        &with(&[0xAA, FONT as u8, 0, 0, 2, 0, 0, 0xFF]),
        "Macro 30 changes the font",
    );
    assert_refused(
        &with(&[0xAF, FONT as u8, 0, 2, 2, 0, 0, 0]),
        "Macro 30 changes the font",
    );
    // A proportional style, and an undefined size.
    assert_refused(
        &with(&[0xAA, FONT as u8, 0, 0, 3, 0, 0x80, 0xFF]),
        "height is unknown",
    );
    assert_refused(
        &with(&[0xAF, FONT as u8, 0, 2, 99, 0, 0, 0]),
        "height is unknown",
    );
    // Other fonts of the same height keep the text in place.
    assert_code(&with(&[0xAF, text, 0, 4, 4, 0, 0, 0]), REPLACED);
    assert_code(&with(&[0xAA, FONT as u8, 0, 9, 4, 0, 1, 0xFF]), REPLACED);
}

#[test]
fn macros_that_set_vertical_justification_are_adapted_or_refused() {
    let with = |value: u8, object: Object| {
        Fixture::new([
            mask(&[(TEXT, 0, 0)]),
            object,
            commands(30, &[&[0xAF, TEXT as u8, 0, 7, value, 0, 0, 0]]),
        ])
    };
    // Horizontal right (2) and vertical middle (1 << 2) again.
    let same = with(0b0110, middle(TEXT, (100, 40), "Hello"));
    let adapted = assert_code(&same, REPLACED);
    assert_eq!(macro_bytes(&adapted.pool, 30)[4], 0b0010);
    assert_refused(
        &with(0b1000, middle(TEXT, (100, 40), "Hello")),
        "Macro 30 changes the vertical justification",
    );
    let top = output_string(TEXT, |o| o.font_attributes = FONT.into());
    assert_refused(&with(0b0100, top), "Macro 30 changes the vertical");
}

#[test]
fn positions_that_do_not_fit_are_refused() {
    let placed = |y| Fixture::new([mask(&[(TEXT, 0, y)]), middle(TEXT, (100, 40), "Hello")]);
    assert_refused(&placed(i16::MAX - 11), "exceeds the largest position");
    let y = (i16::MAX - 11).to_le_bytes();
    let mut by_macro = Fixture::new([
        mask(&[(TEXT, 0, 0)]),
        middle(TEXT, (100, 40), "Hello"),
        commands(30, &[&[0xB4, 1, 0, TEXT as u8, 0, 0, 0, y[0], y[1]]]),
    ]);
    if let Object::OutputString(o) = &mut by_macro.pool.objects_mut()[2] {
        o.options.transparent = true;
    }
    assert_refused(&by_macro, "exceeds the largest position");
}

#[test]
fn a_missing_font_leaves_the_text_height_unknown() {
    let fixture = Fixture::new([
        mask(&[(TEXT, 0, 0)]),
        output_string(TEXT, |o| {
            o.font_attributes = 99.into();
            o.justification.vertical = VerticalAlignment::Middle;
        }),
    ]);
    assert_refused(&fixture, "height of its text is unknown");
}

/// A mask of colour 5 with other objects and a middle text of `background`.
fn on_colour_5(
    background: u8,
    refs: &[(u16, i16, i16)],
    others: impl IntoIterator<Item = Object>,
) -> Fixture {
    let mut text = middle(TEXT, (100, 40), "Hello");
    if let Object::OutputString(text) = &mut text {
        text.background_colour = background;
    }
    let mut fixture = Fixture::new([
        data_mask(MASK, |mask| {
            mask.background_colour = 5;
            mask.object_refs = children(refs);
        }),
        text,
    ]);
    for object in others {
        fixture.pool.add(object);
    }
    fixture
}

fn box_of(id: u16, size: (u16, u16)) -> Object {
    rectangle(id, |r| (r.width, r.height) = size)
}

#[test]
fn an_opaque_background_must_match_what_it_uncovers() {
    let placed = [(TEXT, 0, 50)];
    assert_code(&on_colour_5(5, &placed, []), REPLACED);
    assert_refused(&on_colour_5(6, &placed, []), "background");

    // Uncovered: y 50–62. A sibling below it does not matter, one behind the
    // strip does, and one painted later stays on top either way.
    let sibling = |y| [(20, 0, y), (TEXT, 0, 50)];
    let box_20 = || [box_of(20, (30, 30))];
    assert_code(&on_colour_5(5, &sibling(62), box_20()), REPLACED);
    assert_refused(&on_colour_5(5, &sibling(61), box_20()), "background");
    assert_code(&on_colour_5(5, &sibling(20), box_20()), REPLACED);
    assert_refused(&on_colour_5(5, &sibling(21), box_20()), "background");
    let later = [(TEXT, 0, 50), (20, 0, 50)];
    assert_code(&on_colour_5(5, &later, box_20()), REPLACED);

    // Containers are transparent: only their contents count.
    let cousin = |y| {
        [
            container(21, |c| {
                (c.width, c.height) = (200, 200);
                c.object_refs = children(&[(20, 0, y)]);
            }),
            box_of(20, (30, 30)),
        ]
    };
    let behind_container = [(21, 0, 0), (TEXT, 0, 50)];
    assert_code(&on_colour_5(5, &behind_container, cousin(100)), REPLACED);
    assert_refused(&on_colour_5(5, &behind_container, cousin(40)), "background");

    // Outside the mask, and outside the container that holds the text.
    assert_refused(&on_colour_5(5, &[(TEXT, 101, 50)], []), "background");
    let holder = container(21, |c| {
        (c.width, c.height) = (90, 90);
        c.object_refs = children(&[(TEXT, 0, 0)]);
    });
    assert_refused(&on_colour_5(5, &[(21, 0, 0)], [holder]), "background");
}

#[test]
fn an_opaque_background_must_match_in_every_placement() {
    let second_mask = |colour| {
        [data_mask(40, |mask| {
            mask.background_colour = colour;
            mask.object_refs = children(&[(TEXT, 0, 0)]);
        })]
    };
    let placed = [(TEXT, 0, 50)];
    assert_code(&on_colour_5(5, &placed, second_mask(5)), REPLACED);
    assert_refused(&on_colour_5(5, &placed, second_mask(6)), "background");
    // Keys have their own background and size.
    let key = |x| {
        [key(40, |key| {
            key.background_colour = 5;
            key.object_refs = children(&[(TEXT, x, 0)]);
        })]
    };
    assert_refused(&on_colour_5(5, &placed, key(0)), "background");
    let mut wide = on_colour_5(5, &placed, key(0));
    wide.profile.designator_width = 100;
    assert_code(&wide, REPLACED);
}

#[test]
fn macros_can_make_a_background_unknown() {
    let text = TEXT as u8;
    let refs = [(20, 0, 100), (TEXT, 0, 50)];
    let with =
        |command: &[u8]| on_colour_5(5, &refs, [box_of(20, (30, 30)), commands(30, &[command])]);
    // The mask's or the box's own colour changes, or is set to the same one.
    assert_refused(&with(&[0xA7, 1, 0, 7, 255, 255, 255, 255]), "background");
    assert_refused(&with(&[0xAF, 1, 0, 1, 7, 0, 0, 0]), "background");
    assert_refused(&with(&[0xA7, text, 0, 7, 255, 255, 255, 255]), "background");
    assert_refused(&with(&[0xAF, text, 0, 3, 7, 0, 0, 0]), "background");
    assert_code(&with(&[0xA7, 1, 0, 5, 255, 255, 255, 255]), REPLACED);
    // The box or the sibling (30×30 at 0, 100) moves at runtime.
    let place = |id: u8, y: u8| with(&[0xB4, 1, 0, id, 0, 0, 0, y, 0]);
    assert_code(&place(text, 130), REPLACED);
    assert_refused(&place(text, 129), "background");
    assert_code(&place(20, 62), REPLACED);
    assert_refused(&place(20, 50), "background");
    // Another parent's child does not move here.
    assert_code(&with(&[0xB4, 9, 0, 20, 0, 0, 0, 50, 0]), REPLACED);
    assert_refused(&with(&[0xA5, 1, 0, 20, 0, 127, 128, 255]), "background");
    assert_refused(&with(&[0xA6, 20, 0, 90, 0, 90, 0, 255]), "background");
    // An inverted font paints the font colour (0) behind the text.
    assert_refused(
        &with(&[0xAF, FONT as u8, 0, 4, 0x10, 0, 0, 0]),
        "background",
    );

    // A pointer may show any of its targets behind the strip.
    let mut pointer = on_colour_5(5, &refs, [object_pointer(20, |_| {}), box_of(21, (30, 30))]);
    assert_refused(&pointer, "background");
    pointer.allowed_references.insert(20, vec![21]);
    assert_code(&pointer, REPLACED);
    // A transparent box uncovers nothing, whatever is behind it.
    let mut clear = with(&[0xA7, 1, 0, 7, 255, 255, 255, 255]);
    if let Object::OutputString(o) = &mut clear.pool.objects_mut()[2] {
        o.options.transparent = true;
    }
    assert_code(&clear, REPLACED);
}

/// A mask of colour 5 with a transparent 60×40 button of colour 9, holding a
/// 40×28 middle text of colour 5.
fn transparent_button(
    refs: &[(u16, i16, i16)],
    others: impl IntoIterator<Item = Object>,
) -> Fixture {
    let mut label = middle(12, (40, 28), "OK");
    if let Object::OutputString(label) = &mut label {
        label.background_colour = 5;
    }
    let mut fixture = Fixture::new([
        data_mask(MASK, |mask| {
            mask.background_colour = 5;
            mask.object_refs = children(refs);
        }),
        button(TEXT, |b| {
            (b.width, b.height) = (60, 40);
            b.background_colour = 9;
            b.options.transparent_background = true;
            b.object_refs = children(&[(12, 2, 2)]);
        }),
        label,
    ]);
    for object in others {
        fixture.pool.add(object);
    }
    fixture
}

fn button_of(pool: &ObjectPool) -> &ag_iso_stack::object_pool::object::Button {
    match get(pool, TEXT) {
        Object::Button(button) => button,
        _ => panic!("not a button"),
    }
}

#[test]
fn transparent_buttons_take_the_colour_behind_them() {
    let fixture = transparent_button(&[(TEXT, 10, 10)], []);
    let adapted = assert_code(&fixture, REPLACED);
    let button = button_of(&adapted.pool);
    assert!(!button.options.transparent_background);
    assert_eq!(button.background_colour, 5);
    let changes: Vec<_> = adapted
        .changes
        .iter()
        .filter(|c| c.object.id == TEXT && c.exactness == Exactness::Exact)
        .map(|c| (c.property.as_str(), &c.original, &c.adapted))
        .collect();
    assert_eq!(
        changes,
        [
            (
                "options.transparent_background",
                &json!(true),
                &json!(false)
            ),
            ("background_colour", &json!(9), &json!(5)),
            ("object_refs[0].offset.y", &json!(2), &json!(8)),
        ]
    );
    // The text inside now stands on the button's own colour: (28 − 16) / 2.
    assert_eq!(shape(&adapted.pool, 12), (VerticalAlignment::Top, 22));

    // The same in a transparent container and beside other objects.
    let nested = transparent_button(
        &[(20, 0, 0), (21, 10, 10)],
        [
            box_of(20, (30, 10)),
            container(21, |c| {
                (c.width, c.height) = (60, 40);
                c.object_refs = children(&[(TEXT, 0, 0)]);
            }),
        ],
    );
    assert_eq!(
        button_of(&assert_code(&nested, REPLACED).pool).background_colour,
        5
    );
}

#[test]
fn transparent_buttons_without_one_known_colour_are_refused() {
    let refused = |fixture: &Fixture| {
        let adapted = assert_code(fixture, REFUSED);
        let button = button_of(&adapted.pool);
        assert!(button.options.transparent_background);
        assert_eq!(button.background_colour, 9);
        assert!(!adapted
            .changes
            .iter()
            .any(|c| c.property.starts_with("options")));
    };
    let box_20 = |x| {
        let refs = [(20, x, 0), (TEXT, 10, 10)];
        transparent_button(&refs, [box_of(20, (30, 30))])
    };
    refused(&box_20(0));
    assert_code(&box_20(70), REPLACED);
    // Not placed, or not entirely on the mask.
    refused(&transparent_button(&[], []));
    refused(&transparent_button(&[(TEXT, 141, 10)], []));
    // Macros change the button's colour or size.
    let with = |command: &[u8]| transparent_button(&[(TEXT, 10, 10)], [commands(30, &[command])]);
    let button = TEXT as u8;
    refused(&with(&[0xA7, button, 0, 9, 255, 255, 255, 255]));
    assert_code(&with(&[0xA7, button, 0, 5, 255, 255, 255, 255]), REPLACED);
    refused(&with(&[0xA6, button, 0, 90, 0, 90, 0, 255]));
    refused(&with(&[0xA5, 1, 0, button, 0, 130, 127, 255]));
}

#[test]
fn a_refused_transparent_button_names_the_macro_in_the_way() {
    let button = TEXT as u8;
    for (command, reason) in [
        (
            [0xA6, button, 0, 90, 0, 90, 0, 255],
            "can change the button's size",
        ),
        (
            [0xA7, button, 0, 9, 255, 255, 255, 255],
            "can change the button's background colour",
        ),
    ] {
        let fixture = transparent_button(&[(TEXT, 10, 10)], [commands(30, &[&command])]);
        let adapted = assert_code(&fixture, REFUSED);
        let refusal = adapted.diagnostics.iter().find(|d| d.code == REFUSED);
        let refusal = refusal.unwrap();
        let expected = format!("Transparent background cannot be replaced: Macro 30 {reason}");
        assert_eq!(refusal.message, expected);
        assert!(refusal.guidance.contains("macro"), "{}", refusal.guidance);
        assert_eq!(macro_bytes(&adapted.pool, 30), command);
    }
}

#[test]
fn macros_that_write_button_options_are_left_to_the_version_check() {
    let button = TEXT as u8;
    for options in [0x2A, 0] {
        let write = [0xAF, button, 0, 6, options, 0, 0, 0];
        let fixture = transparent_button(&[(TEXT, 10, 10)], [commands(30, &[&write])]);
        let adapted = assert_code(&fixture, REPLACED);
        assert_eq!(macro_bytes(&adapted.pool, 30), write);
    }
}

#[test]
fn hidden_button_borders_become_normal_borders() {
    let bordered = |no_border, suppress_border| {
        Fixture::new([
            mask(&[(TEXT, 0, 0)]),
            button(TEXT, |b| {
                b.options.no_border = no_border;
                b.options.suppress_border = suppress_border;
                b.options.disabled = true;
            }),
        ])
    };
    for (no_border, suppress_border, changes) in
        [(true, false, 1), (false, true, 1), (true, true, 2)]
    {
        let adapted = assert_code(&bordered(no_border, suppress_border), APPROXIMATED);
        let options = button_of(&adapted.pool).options;
        assert!(!options.no_border && !options.suppress_border);
        // Disabling is behaviour: validation reports it.
        assert!(options.disabled);
        assert_eq!(adapted.changes.len(), changes);
        assert_eq!(adapted.changes[0].exactness, Exactness::Approximate);
        assert_eq!(adapted.diagnostics[0].severity, ValidationSeverity::Warning);
    }
    let plain = bordered(false, false).downgraded();
    assert!(plain.changes.is_empty() && plain.diagnostics.is_empty());
}

fn hyphenated(text: &str, width: u16, others: impl IntoIterator<Item = Object>) -> Fixture {
    let mut fixture = Fixture::new([
        mask(&[(TEXT, 0, 0)]),
        output_string(TEXT, |o| {
            (o.width, o.height) = (width, 48);
            o.font_attributes = FONT.into();
            o.options.auto_wrap = true;
            o.options.wrap_on_hyphen = true;
            o.value = text.into();
        }),
    ]);
    for object in others {
        fixture.pool.add(object);
    }
    fixture
}

fn wraps_on_hyphen(pool: &ObjectPool) -> bool {
    match get(pool, TEXT) {
        Object::OutputString(o) => o.options.wrap_on_hyphen,
        _ => panic!("not an output string"),
    }
}

#[test]
fn hyphen_wrapping_is_exact_when_known_text_wraps_the_same() {
    // Six cells: "on-off" fits one line, "semi-dry" breaks after its hyphen.
    let exact = hyphenated("on-off", 72, []);
    let adapted = assert_code(&exact, REPLACED);
    assert!(!wraps_on_hyphen(&adapted.pool));
    assert_eq!(adapted.changes[0].property, "options.wrap_on_hyphen");

    let adapted = assert_code(&hyphenated("semi-dry", 72, []), APPROXIMATED);
    assert!(!wraps_on_hyphen(&adapted.pool));

    // Without wrapping the option has no effect, whatever the font.
    let mut single_line = hyphenated("semi-dry", 72, []);
    if let Object::OutputString(o) = &mut single_line.pool.objects_mut()[2] {
        o.options.auto_wrap = false;
        o.font_attributes = 99.into();
    }
    assert_code(&single_line, REPLACED);

    let semi_dry = commands(30, &[&change_string(TEXT as u8, b"semi-dry")]);
    assert_code(&hyphenated("on-off", 72, [semi_dry]), APPROXIMATED);
    // Four cells: "on-" and "off", or "on-o" and "ff".
    let narrower = commands(30, &[&[0xA6, TEXT as u8, 0, 48, 0, 48, 0, 255]]);
    assert_code(&hyphenated("on-off", 72, [narrower]), APPROXIMATED);
}

#[test]
fn hyphen_wrapping_of_runtime_text_is_exact_on_one_line_only() {
    let shown = |length: usize| {
        let blanks = string_variable(11, |v| v.value = " ".repeat(length).as_str().into());
        let mut fixture = hyphenated("", 72, [blanks]);
        if let Object::OutputString(o) = &mut fixture.pool.objects_mut()[2] {
            o.variable_reference = 11.into();
        }
        fixture
    };
    assert_code(&shown(6), REPLACED);
    assert_code(&shown(7), APPROXIMATED);
    // A smaller box leaves less room.
    let mut narrower = shown(6);
    let resize = commands(30, &[&[0xA6, TEXT as u8, 0, 60, 0, 48, 0, 255]]);
    narrower.pool.add(resize);
    assert_code(&narrower, APPROXIMATED);
}

#[test]
fn runtime_text_with_line_breaks_can_have_another_number_of_lines() {
    let shown = |text: &str| {
        let mut object = middle(TEXT, (100, 64), "");
        if let Object::OutputString(object) = &mut object {
            object.variable_reference = 11.into();
        }
        let variable = string_variable(11, |v| v.value = text.into());
        Fixture::new([mask(&[(TEXT, 0, 0)]), object, variable])
    };
    assert_code(&shown("Speed"), REPLACED);
    let adapted = assert_code(&shown("Two\nlines"), APPROXIMATED);
    assert!(adapted.diagnostics[0]
        .message
        .contains("another number of lines"));
}

#[test]
fn hyphen_wrapping_is_replaced_before_vertical_alignment() {
    // With hyphens "a semi-dry" is "a semi-" and "dry" (2 lines); without,
    // "a", "semi-dr" and "y" (3 lines).
    let mut fixture = hyphenated("a semi-dry", 84, []);
    if let Object::OutputString(o) = &mut fixture.pool.objects_mut()[2] {
        o.height = 100;
        o.justification.vertical = VerticalAlignment::Bottom;
    }
    let adapted = assert_code(&fixture, APPROXIMATED);
    assert_eq!(shape(&adapted.pool, TEXT), (VerticalAlignment::Top, 48));
    assert_eq!(child_y(&adapted.pool, MASK, 0), 52);
}

#[test]
fn macros_no_longer_turn_on_undefined_options() {
    let set = |value| commands(30, &[&[0xAF, TEXT as u8, 0, 5, value, 0, 0, 0]]);
    let adapted = assert_code(&hyphenated("on-off", 72, [set(0b111)]), REPLACED);
    assert_eq!(macro_bytes(&adapted.pool, 30)[4], 0b011);

    let number = |scale| {
        Fixture::new([
            mask(&[(TEXT, 0, 0)]),
            output_number(TEXT, |o| o.scale = scale),
            set(0b1001),
        ])
    };
    let adapted = assert_code(&number(2.0), REPLACED);
    assert_eq!(macro_bytes(&adapted.pool, 30)[4], 0b0001);
    assert_refused(&number(0.5), "Macro 30 turns it on");
    let advice = &number(0.5).downgraded().diagnostics[0].guidance;
    assert!(advice.contains("whole scale and fixed decimal"), "{advice}");
}

#[test]
fn truncation_is_only_dropped_for_whole_values() {
    let number = |scale, format, command: &[u8]| {
        Fixture::new([
            mask(&[(TEXT, 0, 0)]),
            output_number(TEXT, |o| {
                o.scale = scale;
                o.format = format;
                o.nr_of_decimals = 2;
                o.options.truncate = true;
            }),
            commands(30, &[command]),
        ])
    };
    let truncates = |pool: &ObjectPool| match get(pool, TEXT) {
        Object::OutputNumber(o) => o.options.truncate,
        _ => panic!("not an output number"),
    };
    let adapted = assert_code(&number(10.0, FormatType::Decimal, &[]), REPLACED);
    assert!(!truncates(&adapted.pool));
    assert_eq!(adapted.changes[0].exactness, Exactness::Exact);

    let scale = [0xAF, TEXT as u8, 0, 8, 0, 0, 0, 0x3F];
    for kept in [
        number(0.1, FormatType::Decimal, &[]),
        number(f32::NAN, FormatType::Decimal, &[]),
        number(10.0, FormatType::Exponential, &[]),
        number(10.0, FormatType::Decimal, &scale),
    ] {
        let adapted = kept.downgraded();
        assert!(truncates(&adapted.pool));
        // Validation reports the option.
        assert!(adapted.diagnostics.is_empty() && adapted.changes.is_empty());
    }
}

fn value_of(pool: &ObjectPool, id: u16) -> &VtString {
    match get(pool, id) {
        Object::StringVariable(o) => &o.value,
        Object::OutputString(o) => &o.value,
        Object::InputString(o) => &o.value,
        _ => panic!("object {id} has no string"),
    }
}

/// An Output String showing variable 11 in the given character set.
fn showing_variable(id: u16, font_id: u16) -> Object {
    output_string(id, |o| {
        o.font_attributes = font_id.into();
        o.variable_reference = 11.into();
    })
}

fn latin9(id: u16) -> Object {
    font_attributes(id, |font| font.font_type = FontType::Latin9)
}

#[test]
fn unicode_text_becomes_8_bit_when_every_font_can_show_it() {
    let own = |text| {
        Fixture::new([
            output_string(TEXT, |o| {
                o.font_attributes = 3.into();
                o.value = utf16(text);
            }),
            latin9(3),
        ])
    };
    let adapted = assert_code(&own("5 €"), REPLACED);
    assert_eq!(value_of(&adapted.pool, TEXT), &VtString::Text("5 €".into()));
    let change = &adapted.changes[0];
    assert_eq!(change.property, "value.encoding");
    assert_eq!(change.adapted, json!("ISO 8859-15"));
    let kept = own("Ω").downgraded();
    assert_eq!(value_of(&kept.pool, TEXT), &utf16("Ω"));
    assert!(kept.diagnostics.is_empty());

    // € exists in ISO 8859-15 only, and ¤ has another code there.
    let shared = |text, fonts: &[u16]| {
        let mut fixture = Fixture::new([string_variable(11, |v| v.value = utf16(text)), latin9(3)]);
        for (index, font) in fonts.iter().enumerate() {
            fixture.pool.add(showing_variable(20 + index as u16, *font));
        }
        fixture
    };
    let converted = |fixture: &Fixture| {
        let adapted = fixture.downgraded();
        assert_eq!(adapted.changes.len(), adapted.diagnostics.len());
        !matches!(value_of(&adapted.pool, 11), VtString::Encoded { .. })
    };
    assert!(converted(&shared("5 €", &[3])));
    assert!(!converted(&shared("5 €", &[3, FONT])));
    assert!(converted(&shared("Öl", &[3, FONT])));
    assert!(!converted(&shared("Öl", &[3, 99])));
    // Nothing shows it, so it is exported as ISO 8859-1.
    assert!(converted(&shared("Öl", &[])));
    assert!(!converted(&shared("5 €", &[])));
    // A Macro can switch the text to another character set.
    let mut switching = shared("5 €", &[3]);
    switching
        .pool
        .add(commands(30, &[&[0xAF, 3, 0, 3, 0, 0, 0, 0]]));
    assert!(!converted(&switching));
    // A variable that only a Macro shows is exported as ISO 8859-1, where §
    // has another code than in ISO 8859-5.
    let selected = |text| {
        Fixture::new([
            string_variable(11, |v| v.value = utf16(text)),
            output_string(TEXT, |o| o.font_attributes = 3.into()),
            font_attributes(3, |font| font.font_type = FontType::Cyrillic),
            commands(30, &[&[0xAF, TEXT as u8, 0, 6, 11, 0, 0, 0]]),
        ])
    };
    assert!(converted(&selected("5 A")));
    assert!(!converted(&selected("§ 5")));
}

#[test]
fn unicode_text_in_macros_becomes_shorter_commands() {
    let wide = |target, text: &str| change_string(target, &utf16(text).wire_bytes());
    let hide = [0xA0, TEXT as u8, 0, 0, 255, 255, 255, 255];
    let fixture = Fixture::new([
        showing_variable(TEXT, 3),
        latin9(3),
        string_variable(11, |_| {}),
        commands(
            30,
            &[&wide(11, "€"), &hide, &wide(11, "Größe €"), &wide(11, "Ω")],
        ),
    ]);
    let adapted = fixture.downgraded();
    assert_eq!(
        macro_bytes(&adapted.pool, 30),
        [
            [0xB3, 11, 0, 1, 0, 0xA4, 0xFF, 0xFF].as_slice(),
            &hide,
            &[0xB3, 11, 0, 7, 0, b'G', b'r', 0xF6, 0xDF, b'e', b' ', 0xA4],
            &wide(11, "Ω"),
        ]
        .concat()
    );
    let properties: Vec<_> = adapted
        .changes
        .iter()
        .map(|c| c.property.as_str())
        .collect();
    assert_eq!(
        properties,
        ["commands[0].value.encoding", "commands[2].value.encoding"]
    );
    assert!(adapted
        .changes
        .iter()
        .all(|c| c.object.id == 30 && c.kind == ChangeKind::Presentation));
    assert_eq!(codes(&adapted, 30), [REPLACED]);

    // Without the character that ISO 8859-15 lacks, VT3 accepts the Macro.
    let error =
        |bytes| crate::vt_macro_commands::validate_macro_commands(bytes, VtVersion::Version3);
    assert!(error(macro_bytes(&adapted.pool, 30)).is_err());
    let accepted = &macro_bytes(&adapted.pool, 30)[..28];
    assert_eq!(error(accepted), Ok(()));
}

/// Every kind of replacement at once.
fn everything_replaceable() -> Fixture {
    let mut fixture = transparent_button(
        &[(TEXT, 10, 10), (13, 0, 60), (14, 100, 60)],
        [
            input_number(13, |o| {
                (o.width, o.height) = (90, 41);
                o.font_attributes = FONT.into();
                o.background_colour = 5;
                o.justification.vertical = VerticalAlignment::Bottom;
                o.options.truncate = true;
            }),
            input_string(14, |o| {
                (o.width, o.height) = (90, 41);
                o.font_attributes = FONT.into();
                o.background_colour = 5;
                o.options.wrap_on_hyphen = true;
                o.value = utf16("Öl");
            }),
            commands(30, &[&change_string(14, &utf16("ß").wire_bytes())]),
            // Refused: its background differs.
            middle(15, (90, 40), "No"),
            data_mask(40, |m| {
                m.background_colour = 3;
                m.object_refs = children(&[(15, 0, 0)]);
            }),
        ],
    );
    if let Object::Button(button) = &mut fixture.pool.objects_mut()[2] {
        button.options.no_border = true;
    }
    fixture
}

#[test]
fn vt4_and_later_are_left_alone() {
    let mut fixture = everything_replaceable();
    for version in 4..=6 {
        fixture.profile.vt_version = version;
        let adapted = fixture.downgraded();
        assert_eq!(adapted.pool, fixture.pool);
        assert!(adapted.changes.is_empty() && adapted.diagnostics.is_empty());
    }
}

#[test]
fn downgrading_twice_changes_nothing_more() {
    for version in [2, 3] {
        let mut fixture = everything_replaceable();
        fixture.profile.vt_version = version;
        let once = fixture.downgraded();
        let again = fixture.downgraded();
        assert_eq!(once.pool, again.pool);
        assert_eq!(once.changes, again.changes);
        assert_eq!(once.diagnostics, again.diagnostics);
        assert!(once.changes.len() >= 10);

        let ids = |pool: &ObjectPool| pool.objects().iter().map(|o| o.id()).collect::<Vec<_>>();
        assert_eq!(ids(&once.pool), ids(&fixture.pool));

        fixture.pool = once.pool.clone();
        let twice = fixture.downgraded();
        assert_eq!(twice.pool, once.pool);
        assert!(twice.changes.is_empty());
        let codes: Vec<_> = twice.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, [REFUSED]);
        // Only the refused object still needs VT4.
        let errors = crate::vt_compatibility::validate_pool_compatibility(
            &once.pool,
            fixture.profile.vt_version(),
        );
        let affected: Vec<_> = errors
            .iter()
            .map(|e| (&e.code, &e.affected_objects))
            .collect();
        assert_eq!(
            affected,
            [(&"VT_ATTRIBUTE_UNSUPPORTED".to_owned(), &Some(vec![15]))]
        );
    }
}

#[test]
fn diagnostics_name_the_changed_object() {
    let mut fixture = Fixture::new([mask(&[(TEXT, 0, 0)]), middle(TEXT, (100, 40), "Hello")]);
    fixture.names.insert(TEXT, "Speed".into());
    let adapted = fixture.downgraded();
    assert_eq!(
        adapted.diagnostics[0].objects,
        [ObjectIdentity {
            id: TEXT,
            name: Some("Speed".into())
        }]
    );
    assert_eq!(
        adapted.diagnostics[0].message,
        "Vertical middle justification is replaced by top justification: the box starts 12 px \
         lower, where the text is"
    );
}

#[test]
fn exact_replacements_look_the_same() {
    let raster = |pool: &ObjectPool, version| {
        crate::graphics_context_raster::rasterize(
            pool,
            get(pool, MASK),
            120,
            80,
            version,
            (60, 60),
            120 * 80,
        )
        .unwrap()
    };
    let mut fixture = Fixture::new([
        data_mask(MASK, |mask| {
            mask.background_colour = 5;
            mask.object_refs = children(&[(TEXT, 4, 6), (11, 60, 30)]);
        }),
        middle(TEXT, (50, 40), "Go"),
        middle(11, (50, 40), "1\n2"),
    ]);
    for object in &mut fixture.pool.objects_mut()[2..] {
        if let Object::OutputString(o) = object {
            o.background_colour = 5;
            o.justification.horizontal = HorizontalAlignment::Middle;
        }
    }
    if let Object::OutputString(o) = &mut fixture.pool.objects_mut()[3] {
        o.options.transparent = true;
        o.justification.vertical = VerticalAlignment::Bottom;
    }
    let designed = raster(&fixture.pool, VtVersion::Version4);
    let adapted = fixture.downgraded();
    assert_eq!(codes(&adapted, TEXT), [REPLACED]);
    assert_eq!(codes(&adapted, 11), [REPLACED]);
    let shown = raster(&adapted.pool, VtVersion::Version3);
    assert!(designed.pixels == shown.pixels, "the pictures differ");
    // Without the replacement VT3 shows the text elsewhere.
    let unadapted = raster(&fixture.pool, VtVersion::Version3);
    assert!(designed.pixels != unadapted.pixels);
    assert!(designed.pixels.iter().any(|p| *p != designed.pixels[0]));
}

#[test]
fn the_downgraded_pool_exports_for_vt3() {
    let evaluated = |background| {
        let mut fixture = everything_replaceable();
        let working_set = working_set(50, |ws| {
            ws.active_mask = ObjectId::new(MASK).unwrap();
            ws.object_refs = children(&[(16, 0, 0)]);
        });
        fixture.pool.add(working_set);
        fixture.pool.add(middle(16, (60, 16), "Name"));
        for object in fixture.pool.objects_mut() {
            if let Object::OutputString(o) = object {
                o.background_colour = if o.id.value() == 15 { background } else { 5 };
            }
        }
        let terminal = crate::terminal::TerminalEntry {
            id: "test".into(),
            builtin: false,
            profile: fixture.profile.clone(),
        };
        crate::terminal::evaluate(&fixture.design(), &terminal, &[])
    };
    let blocked = evaluated(9);
    let errors: Vec<_> = blocked
        .report()
        .diagnostics
        .iter()
        .filter(|d| d.blocks_export())
        .map(|d| (d.code.as_str(), d.objects[0].id))
        .collect();
    assert_eq!(errors, [("VT_ATTRIBUTE_UNSUPPORTED", 15), (REFUSED, 15)]);

    let evaluation = evaluated(3);
    assert!(
        evaluation.report().export_ready,
        "{:#?}",
        evaluation.report().diagnostics
    );
    let iop = evaluation.export_iop().unwrap();
    let read = ObjectPool::try_from_iop_for_version(iop, VtVersion::Version3).unwrap();
    assert_eq!(shape(&read, 15), (VerticalAlignment::Top, 28));
    assert_eq!(child_y(&read, 40, 0), 12);
    assert_eq!(
        value_of(&read, 14).decode(FontType::Latin1),
        Ok("Öl".to_owned())
    );
}
