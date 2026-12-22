use super::{fixtures::*, *};
use ag_iso_stack::object_pool::{
    object::VtString,
    object_attributes::{FormatType, HorizontalAlignment, NonProportionalFontSize},
};
use serde_json::json;

const TEXT: u16 = 10;
const CLIPPED: &str = "TERMINAL_TEXT_CLIPPED";
const CAPACITY: &str = "TERMINAL_TEXT_CAPACITY";
const LIST_ITEM: &str = "TERMINAL_LIST_ITEM_CLIPPED";
const TOO_LONG: &str = "TERMINAL_STRING_TOO_LONG";
const FONT_SIZE: &str = "TERMINAL_FONT_SIZE_UNSUPPORTED";

fn diagnose(fixture: &Fixture) -> Vec<TerminalDiagnostic> {
    text_diagnostics(
        &fixture.pool,
        &fixture.design(),
        &fixture.profile,
        DesignStage::Unscaled,
    )
}

#[track_caller]
fn only(fixture: &Fixture, code: &str) -> TerminalDiagnostic {
    let mut diagnostics = diagnose(fixture);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");
    let diagnostic = diagnostics.remove(0);
    assert_eq!(diagnostic.code, code);
    assert_eq!(diagnostic.severity, ValidationSeverity::Warning);
    assert_eq!(diagnostic.stage, DesignStage::Unscaled);
    diagnostic
}

fn with_code(fixture: &Fixture, code: &str) -> Vec<TerminalDiagnostic> {
    let mut diagnostics = diagnose(fixture);
    diagnostics.retain(|diagnostic| diagnostic.code == code);
    diagnostics
}

#[track_caller]
fn assert_fits(fixture: &Fixture) {
    let diagnostics = diagnose(fixture);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
}

/// An Output String in the 12x16 font.
fn text(size: (u16, u16), value: &str) -> Object {
    output_string(TEXT, |o| {
        (o.width, o.height) = size;
        o.font_attributes = FONT.into();
        o.value = value.into();
    })
}

fn measured(diagnostic: &TerminalDiagnostic, name: &str) -> serde_json::Value {
    diagnostic.measurements[name].clone()
}

#[test]
fn text_wider_or_higher_than_its_box_is_clipped() {
    assert_fits(&Fixture::new([text((60, 16), "Hello")]));

    let wide = only(&Fixture::new([text((59, 16), "Hello")]), CLIPPED);
    assert_eq!(wide.category, DiagnosticCategory::Text);
    assert_eq!(
        serde_json::to_value(&wide.measurements).unwrap(),
        json!({
            "text": "Hello", "text_width": 60, "text_height": 16,
            "box_width": 59, "box_height": 16, "font": "12x16",
        })
    );
    assert_eq!(
        wide.message,
        "Text \"Hello\" needs 60×16 in font 12x16, but its box is 59×16"
    );
    assert!(wide.guidance.contains("choose a smaller font"));

    let high = only(&Fixture::new([text((60, 31), "one\ntwo")]), CLIPPED);
    assert_eq!(measured(&high, "text_height"), json!(32));
    assert_fits(&Fixture::new([text((60, 32), "one\ntwo")]));
}

#[test]
fn the_smallest_font_cannot_get_smaller() {
    let mut fixture = Fixture::new([
        text((29, 8), "Hello"),
        font(3, NonProportionalFontSize::Px6x8),
    ]);
    if let Object::OutputString(o) = &mut fixture.pool.objects_mut()[1] {
        o.font_attributes = 3.into();
    }
    let clipped = only(&fixture, CLIPPED);
    assert_eq!(measured(&clipped, "text_width"), json!(30));
    assert_eq!(measured(&clipped, "font"), json!("6x8"));
    assert!(clipped.guidance.contains("cannot get smaller"));
}

#[test]
fn wrapping_text_is_measured_as_it_is_laid_out() {
    let wrapped = |size, value: &str| {
        let mut object = text(size, value);
        if let Object::OutputString(o) = &mut object {
            o.options.auto_wrap = true;
        }
        Fixture::new([object])
    };
    assert_fits(&wrapped((60, 32), "Hello world"));
    let clipped = only(&wrapped((60, 32), "Hello big world"), CLIPPED);
    assert_eq!(measured(&clipped, "text_width"), json!(60));
    assert_eq!(measured(&clipped, "text_height"), json!(48));
    // A word that is wider than the box breaks anywhere.
    assert_fits(&wrapped((48, 48), "abcdefghijkl"));
}

#[test]
fn padding_and_hidden_text_do_not_clip() {
    assert_fits(&Fixture::new([text((24, 16), "Hi      ")]));
    assert_fits(&Fixture::new([text((24, 16), "Hi\0 hidden rest")]));
    assert_fits(&Fixture::new([text((24, 16), "Hi\r\n")]));
    assert_fits(&Fixture::new([text((1, 1), "   ")]));
    let clipped = only(&Fixture::new([text((24, 16), "Hey     ")]), CLIPPED);
    assert_eq!(measured(&clipped, "text"), json!("Hey"));
    assert_eq!(measured(&clipped, "text_width"), json!(36));
}

#[test]
fn blank_last_lines_count_where_they_push_text_out_of_the_box() {
    use VerticalAlignment::{Bottom, Middle, Top};
    let aligned = |alignment, height, value: &str, version| {
        let mut object = text((100, height), value);
        if let Object::OutputString(object) = &mut object {
            object.justification.vertical = alignment;
        }
        let mut fixture = Fixture::new([object]);
        fixture.profile.vt_version = version;
        fixture
    };
    for (alignment, value, needed) in [
        (Bottom, "Speed\n", 32),
        (Middle, "Speed\n", 32),
        (Middle, "Speed\n\n", 48),
    ] {
        let clipped = only(&aligned(alignment, 16, value, 4), CLIPPED);
        assert_eq!(measured(&clipped, "text_height"), json!(needed));
        assert_eq!(measured(&clipped, "text"), json!(value));
        assert_fits(&aligned(alignment, needed, value, 4));
    }
    assert_fits(&aligned(Top, 16, "Speed\n", 4));
    // One blank line above and one below: the text is where the box is.
    assert_fits(&aligned(Middle, 16, "\nSpeed\n", 4));
    // VT3 shows every text at the top.
    assert_fits(&aligned(Bottom, 16, "Speed\n", 3));
}

#[test]
fn text_is_checked_after_macros_that_change_the_box_or_font() {
    let id = TEXT as u8;
    let resize = |width: u8| [0xA6, id, 0, width, 0, 16, 0, 255];
    let shown = |macros: Vec<Object>| {
        let mut objects = vec![
            text((150, 16), "Off         "),
            font(3, NonProportionalFontSize::Px32x32),
        ];
        objects.extend(macros);
        Fixture::new(objects)
    };
    assert_fits(&shown(vec![commands(30, &[&resize(36)])]));
    let clipped = only(&shown(vec![commands(30, &[&resize(24)])]), CLIPPED);
    assert_eq!(
        clipped.message,
        "After Macro 30, text \"Off\" needs 36×16 in font 12x16, but its box is 24×16"
    );
    let ids: Vec<_> = clipped.objects.iter().map(|o| o.id).collect();
    assert_eq!(ids, [TEXT, 30]);
    let width = [0xAF, id, 0, 1, 24, 0, 0, 0];
    only(&shown(vec![commands(30, &[&width])]), CLIPPED);

    // Another font, a larger size of the same font, and Change Font Attributes.
    for command in [
        [0xAF, id, 0, 4, 3, 0, 0, 0],
        [0xAF, FONT as u8, 0, 2, 7, 0, 0, 0],
        [0xAA, FONT as u8, 0, 0, 7, 0, 0, 255],
    ] {
        let clipped = only(&shown(vec![commands(30, &[&command])]), CLIPPED);
        assert_eq!(measured(&clipped, "font"), json!("32x32"), "{command:?}");
        assert_eq!(measured(&clipped, "text_height"), json!(32));
    }

    // A macro's own text is shown in the box that macro leaves.
    let long = change_string(id, b"Long message");
    let mut fixture = shown(vec![commands(30, &[&resize(144), &long])]);
    assert_fits(&fixture);
    fixture = shown(vec![commands(30, &[&long, &resize(100)])]);
    let clipped = only(&fixture, CLIPPED);
    assert_eq!(measured(&clipped, "text"), json!("Long message"));
    assert_eq!(measured(&clipped, "box_width"), json!(100));
}

#[test]
fn text_in_a_font_that_a_macro_makes_proportional_is_not_measured() {
    let style = |style: u8| [0xAF, FONT as u8, 0, 4, style, 0, 0, 0];
    let size = |size: u8| [0xAF, FONT as u8, 0, 2, size, 0, 0, 0];
    let shown = |macros: Vec<Object>| {
        let mut objects = vec![text((60, 16), "Speed")];
        objects.extend(macros);
        let mut fixture = Fixture::new(objects);
        fixture.profile.vt_version = 4;
        fixture
    };
    for height in [8, 12, 14, 24] {
        assert_fits(&shown(vec![commands(30, &[&style(0x80), &size(height)])]));
        let (first, second) = (style(0x80), size(height));
        let split = vec![commands(30, &[&first]), commands(31, &[&second])];
        assert_fits(&shown(split));
    }
    let clipped = only(&shown(vec![commands(30, &[&size(12)])]), CLIPPED);
    assert_eq!(measured(&clipped, "font"), json!("96x128"));
    // Heights start at 8, so this is a fixed size whatever ran before.
    let split = vec![commands(30, &[&style(0x80)]), commands(31, &[&size(7)])];
    assert_eq!(
        measured(&only(&shown(split), CLIPPED), "font"),
        json!("32x32")
    );
    // Fixed again, with a new size.
    let back = [&style(0x80)[..], &size(24), &style(0), &size(7)];
    let clipped = only(&shown(vec![commands(30, &back)]), CLIPPED);
    assert_eq!(measured(&clipped, "font"), json!("32x32"));
    assert_fits(&shown(vec![commands(30, &back[..3])]));
}

#[test]
fn right_justified_text_loses_only_its_first_blanks() {
    let justified = |horizontal, value: &str| {
        let mut object = text((60, 16), value);
        if let Object::OutputString(object) = &mut object {
            object.justification.horizontal = horizontal;
        }
        Fixture::new([object])
    };
    use HorizontalAlignment::{Left, Right};
    assert_fits(&justified(Right, "     12"));
    for (horizontal, value, width) in [(Right, "  123456", 72), (Left, "     12", 84)] {
        let clipped = only(&justified(horizontal, value), CLIPPED);
        assert_eq!(measured(&clipped, "text_width"), json!(width));
    }
}

#[test]
fn text_of_macros_has_to_fit_the_stored_string() {
    let stop = commands(30, &[&change_string(TEXT as u8, b"STOP")]);
    let mut fixture = Fixture::new([text((100, 16), "OK"), stop]);
    let too_long = only(&fixture, TOO_LONG);
    assert_eq!(
        too_long.message,
        "Macro 30 sets 4 bytes of text, but on VT3 this string holds 2 bytes, so the terminal can \
         reject the command"
    );
    // VT4 stores the same text with two bytes per character and a mark.
    fixture.profile.vt_version = 4;
    assert_fits(&fixture);

    // Unicode text becomes shorter for VT3.
    let distance = commands(30, &[&change_string(TEXT as u8, b"Distance")]);
    let mut wide = text((100, 16), "");
    if let Object::OutputString(object) = &mut wide {
        object.value = utf16("Speed");
    }
    let mut fixture = Fixture::new([wide, distance]);
    assert_fits(&fixture);
    fixture.pool = fixture.downgraded().pool;
    let too_long = only(&fixture, TOO_LONG);
    assert_eq!(measured(&too_long, "string_length"), json!(5));

    // VT3 does not know the Unicode command, so only the other one counts.
    let stop = change_string(TEXT as u8, &utf16("Stop!").wire_bytes());
    let mut fixture = Fixture::new([text((200, 16), "Speed     "), commands(30, &[&stop])]);
    assert_fits(&fixture);
    let long = change_string(TEXT as u8, b"Eleven char");
    fixture.pool.add(commands(31, &[&long]));
    let too_long = only(&fixture, TOO_LONG);
    assert!(too_long.message.starts_with("Macro 31 sets 11 bytes"));
    assert!(too_long.guidance.contains("fill up the string"));
    // Ten characters are enough, but not when they are stored as 8-bit text.
    let mut stored = text((200, 16), "");
    if let Object::OutputString(object) = &mut stored {
        let encoded_bytes = b"Speed     ".to_vec();
        object.value = VtString::Encoded { encoded_bytes };
    }
    let mut fixture = Fixture::new([stored, commands(30, &[&stop])]);
    fixture.profile.vt_version = 4;
    let too_long = only(&fixture, TOO_LONG);
    assert!(too_long.guidance.contains("store it as Unicode"));

    // An own text behind a variable is not stored at all.
    let mut hidden = showing((200, 16), "OK".into(), false);
    let command = change_string(TEXT as u8, b"STOP");
    hidden.pool.add(commands(30, &[&command]));
    assert_eq!(with_code(&hidden, TOO_LONG), []);
}

#[test]
fn long_texts_are_shortened_in_the_report() {
    let clipped = only(&Fixture::new([text((60, 16), &"é".repeat(100))]), CLIPPED);
    assert_eq!(measured(&clipped, "text"), json!("é".repeat(80)));
    assert_eq!(measured(&clipped, "text_width"), json!(1200));
}

#[test]
fn text_set_by_macros_is_checked() {
    let mut fixture = Fixture::new([
        text((60, 16), "Hello         "),
        commands(30, &[&change_string(TEXT as u8, b"Hi")]),
        commands(
            31,
            &[
                &change_string(99, b"Unrelated text"),
                &change_string(TEXT as u8, &utf16("Hello!").wire_bytes()),
            ],
        ),
    ]);
    fixture.names.insert(31, "Greet".into());
    let clipped = only(&fixture, CLIPPED);
    assert_eq!(
        clipped.message,
        "Macro \"Greet\" (31) sets text \"Hello!\" that needs 72×16 in font 12x16, but its box is \
         60×16"
    );
    let ids: Vec<_> = clipped.objects.iter().map(|o| o.id).collect();
    assert_eq!(ids, [TEXT, 31]);
}

/// An Output String showing variable 11.
fn showing(size: (u16, u16), variable: VtString, wrap: bool) -> Fixture {
    Fixture::new([
        output_string(TEXT, |o| {
            (o.width, o.height) = size;
            o.font_attributes = FONT.into();
            o.variable_reference = 11.into();
            o.options.auto_wrap = wrap;
            // Never shown.
            o.value = "a much longer own value".into();
        }),
        string_variable(11, |v| v.value = variable),
    ])
}

#[test]
fn variables_and_macros_on_them_are_checked() {
    let mut fixture = showing((60, 16), "Hello!".into(), false);
    let clipped = only(&fixture, CLIPPED);
    assert_eq!(measured(&clipped, "text"), json!("Hello!"));

    fixture = showing((60, 16), "Hello".into(), false);
    assert_fits(&fixture);
    fixture
        .pool
        .add(commands(30, &[&change_string(11, b"Hello?")]));
    let clipped = &with_code(&fixture, CLIPPED)[0];
    assert_eq!(measured(clipped, "text"), json!("Hello?"));
    // The terminal also keeps the variable's length of five characters.
    let too_long = &with_code(&fixture, TOO_LONG)[0];
    assert_eq!(measured(too_long, "string_length"), json!(5));
    let ids: Vec<_> = too_long.objects.iter().map(|o| o.id).collect();
    assert_eq!(ids, [11, 30]);

    // Validation reports a missing variable; its own value is not shown.
    let mut missing = showing((60, 16), "Hello!".into(), false);
    missing
        .pool
        .remove(ag_iso_stack::object_pool::ObjectId::new(11).unwrap());
    assert_fits(&missing);
}

#[test]
fn unused_capacity_that_does_not_fit_is_an_estimate() {
    let padded = |length: usize| VtString::Text(format!("{:<length$}", "Hi"));
    assert_fits(&showing((120, 16), padded(10), false));
    let estimate = only(&showing((119, 16), padded(10), false), CAPACITY);
    assert_eq!(estimate.category, DiagnosticCategory::Text);
    assert!(estimate.message.starts_with("Runtime text may be clipped"));
    assert_eq!(
        serde_json::to_value(&estimate.measurements).unwrap(),
        json!({
            "capacity": 10, "estimate": true, "text_width": 120, "text_height": 16,
            "box_width": 119, "box_height": 16, "font": "12x16",
        })
    );
    // Ten characters take two lines of five.
    assert_fits(&showing((60, 32), padded(10), true));
    let estimate = only(&showing((60, 32), padded(11), true), CAPACITY);
    assert_eq!(measured(&estimate, "text_height"), json!(48));
    // Text using its whole capacity on two lines fits.
    assert_fits(&showing((24, 32), "Hi\nyo".into(), false));
    assert_eq!(
        only(&showing((24, 32), "Hi\ny ".into(), false), CAPACITY).code,
        CAPACITY
    );
}

#[test]
fn capacity_counts_stored_characters() {
    // 2 bytes of byte order mark and 2 per character.
    let wide = |length: usize| utf16(&format!("{:<length$}", "Hi"));
    assert_fits(&showing((60, 16), wide(5), false));
    let estimate = only(&showing((60, 16), wide(6), false), CAPACITY);
    assert_eq!(measured(&estimate, "capacity"), json!(6));
    let bytes = VtString::Encoded {
        encoded_bytes: b"Hi    ".to_vec(),
    };
    let estimate = only(&showing((60, 16), bytes, false), CAPACITY);
    assert_eq!(measured(&estimate, "capacity"), json!(6));

    // An inline Output String has no runtime text of its own.
    assert_fits(&Fixture::new([text((60, 16), "Hi    ")]));
    let input = input_string(TEXT, |o| {
        (o.width, o.height) = (60, 16);
        o.font_attributes = FONT.into();
        o.value = "Hi    ".into();
    });
    only(&Fixture::new([input]), CAPACITY);
}

fn number(
    width: u16,
    edit: impl FnOnce(&mut ag_iso_stack::object_pool::object::OutputNumber),
) -> Object {
    output_number(TEXT, |o| {
        (o.width, o.height) = (width, 16);
        o.font_attributes = FONT.into();
        o.scale = 0.1;
        o.nr_of_decimals = 1;
        edit(o);
    })
}

#[test]
fn numbers_are_measured_as_formatted() {
    // (1250 − 10) × 0.1 = 124.0
    let formatted = |width| {
        Fixture::new([number(width, |o| {
            o.value = 1250;
            o.offset = -10;
        })])
    };
    assert_fits(&formatted(60));
    let clipped = only(&formatted(59), CLIPPED);
    assert_eq!(measured(&clipped, "text"), json!("124.0"));

    let exponential = Fixture::new([number(72, |o| {
        o.value = 1250;
        o.format = FormatType::Exponential;
    })]);
    assert_eq!(
        measured(&only(&exponential, CLIPPED), "text"),
        json!("1.3E+02")
    );

    let by_variable = |bytes: &[u8]| {
        Fixture::new([
            number(48, |o| o.variable_reference = 11.into()),
            number_variable(11, |v| v.value = 999),
            commands(30, &[bytes]),
        ])
    };
    assert_fits(&by_variable(&[0xA8, 11, 0, 0xFF, 0xE7, 3, 0, 0]));
    let clipped = only(&by_variable(&[0xA8, 11, 0, 0xFF, 0xE8, 3, 0, 0]), CLIPPED);
    assert_eq!(measured(&clipped, "text"), json!("100.0"));
    assert_eq!(clipped.objects[1].id, 30);
}

#[test]
fn input_number_limits_are_checked() {
    let input = |minimum, maximum| {
        Fixture::new([input_number(TEXT, |o| {
            (o.width, o.height) = (36, 16);
            o.font_attributes = FONT.into();
            o.offset = -100;
            o.value = 100;
            o.min_value = minimum;
            o.max_value = maximum;
        })])
    };
    assert_fits(&input(1, 1099));
    let clipped = only(&input(1, 1100), CLIPPED);
    assert_eq!(
        clipped.message,
        "The maximum value \"1000\" needs 48×16 in font 12x16, but its box is 36×16"
    );
    let clipped = only(&input(0, 1100), CLIPPED);
    assert!(clipped.message.starts_with("The minimum value \"-100\""));
}

#[test]
fn text_that_cannot_be_measured_is_skipped() {
    let with = |edit: fn(&mut ag_iso_stack::object_pool::object::OutputString)| {
        let mut object = text((1, 1), "Hello");
        if let Object::OutputString(o) = &mut object {
            edit(o);
        }
        Fixture::new([
            object,
            font_attributes(3, |font| font.font_size = FontSize::Proportional(20)),
            font_attributes(4, |font| font.font_type = FontType::Proprietary(255)),
        ])
    };
    only(&with(|_| {}), CLIPPED);
    assert_fits(&with(|o| o.font_attributes = 3.into()));
    assert_fits(&with(|o| o.font_attributes = 99.into()));
    assert_fits(&with(|o| o.font_attributes = NullableObjectId::NULL));
    assert_fits(&with(|o| {
        o.justification.horizontal = HorizontalAlignment::Reserved
    }));
    assert_fits(&with(|o| {
        o.font_attributes = 4.into();
        o.value = VtString::Encoded {
            encoded_bytes: b"Hello".to_vec(),
        };
    }));
}

#[test]
fn list_items_larger_than_their_list_are_clipped() {
    let list = |size: (u16, u16), items: &[u16], bytes: &[u8]| {
        Fixture::new([
            input_list(20, |l| {
                (l.width, l.height) = size;
                l.list_items = items.iter().map(|id| (*id).into()).collect();
                l.list_items.push(NullableObjectId::NULL);
            }),
            rectangle(21, |r| (r.width, r.height) = (50, 20)),
            object_pointer(22, |p| p.value = 21.into()),
            commands(30, &[bytes]),
        ])
    };
    assert_fits(&list((50, 20), &[21, 22, 99], &[]));
    let clipped = only(&list((49, 20), &[21, 21], &[]), LIST_ITEM);
    assert_eq!(clipped.category, DiagnosticCategory::Layout);
    let ids: Vec<_> = clipped.objects.iter().map(|o| o.id).collect();
    assert_eq!(ids, [21, 20]);
    assert_eq!(measured(&clipped, "item_width"), json!(50));
    assert_eq!(measured(&clipped, "list_width"), json!(49));
    // Through a pointer, and put in the list by a Macro.
    only(&list((50, 19), &[22], &[]), LIST_ITEM);
    let put = [0xB1, 20, 0, 0, 21, 0, 0xFF, 0xFF];
    only(&list((50, 19), &[], &put), LIST_ITEM);
}

#[test]
fn fixed_sizes_the_terminal_lacks_are_reported() {
    let change = |size, style| [0xAA, FONT as u8, 0, 0, size, 0, style, 255];
    let mut fixture = Fixture::new([
        text((200, 40), "Hi"),
        // 16x16 and 24x32, then 6x8 and a height of 12 pixels.
        commands(3, &[&change(4, 0)]),
        commands(4, &[&[0xAF, FONT as u8, 0, 2, 6, 0, 0, 0]]),
        commands(5, &[&change(0, 0)]),
        commands(6, &[&change(12, 0x80)]),
    ]);
    // Unknown font support assumes every size.
    assert!(with_code(&fixture, FONT_SIZE).is_empty());

    fixture.profile.font_sizes = Some(vec![NonProportionalFontSize::Px16x16]);
    let found = with_code(&fixture, FONT_SIZE);
    let objects: Vec<Vec<u16>> = found
        .iter()
        .map(|finding| finding.objects.iter().map(|object| object.id).collect())
        .collect();
    // Macro 6 makes the font proportional, so only sizes that cannot be a
    // height count for Macro 4.
    assert_eq!(objects, [vec![FONT], vec![FONT, 4]]);
    assert_eq!(
        found[0].message,
        "This terminal does not have font size 12x16"
    );
    assert_eq!(
        found[1].message,
        "Macro 4 sets font size 24x32, which this terminal does not have"
    );
    assert!(found
        .iter()
        .all(|finding| finding.severity == ValidationSeverity::Warning));
}
