//! The failures reported in issue #37, checked through the public API: a
//! 480×480 VT4 design evaluated, previewed and exported for real terminals.

use ag_iso_stack::object_pool::{
    object::{Macro, Object, VtString},
    object_attributes::{
        FontSize, NonProportionalFontSize, ObjectRef, PictureGraphicFormat, Point,
        VerticalAlignment,
    },
    vt_version::VtVersion,
    NullableObjectId, ObjectId, ObjectPool, ObjectType,
};
use ag_iso_terminal_designer::{
    default_object,
    pool_validation::validate_complete_pool_state_for_version,
    terminal::{
        builtin_terminals, DesignStage, DiagnosticCategory, Exactness, TerminalEntry,
        TerminalEvaluation, TerminalProfile,
    },
    EditorProject, ValidationSeverity,
};
use std::sync::Arc;

fn id(value: u16) -> ObjectId {
    ObjectId::new(value).unwrap()
}

fn object(object_type: ObjectType, value: u16) -> Object {
    let mut object = default_object(object_type);
    object.mut_id().set_value(value).unwrap();
    object
}

macro_rules! edit {
    ($pool:expr, $variant:ident, $id:expr, |$value:ident| $body:block) => {
        match $pool.object_mut_by_id(id($id)) {
            Some(Object::$variant($value)) => $body,
            other => panic!("object {} is {other:?}", $id),
        }
    };
}

macro_rules! get {
    ($pool:expr, $variant:ident, $id:expr) => {
        match $pool.object_by_id(id($id)) {
            Some(Object::$variant(value)) => value.clone(),
            other => panic!("object {} is {other:?}", $id),
        }
    };
}

fn at(child: u16, x: i16, y: i16) -> ObjectRef {
    ObjectRef {
        id: id(child),
        offset: Point { x, y },
    }
}

const WORKING_SET: u16 = 1;
const MASK: u16 = 2;
const SOFT_KEYS: u16 = 3;
const KEY: u16 = 4;
const LABEL: u16 = 11;
const BUTTON: u16 = 12;
const PICTURE: u16 = 13;
const KEY_LABEL: u16 = 31;
const MASK_FONT: u16 = 40;
const KEY_FONT: u16 = 41;

/// A complete design that every built-in terminal can show after adaptation.
fn pool() -> ObjectPool {
    let mut pool = ObjectPool::new();
    for (object_type, value) in [
        (ObjectType::WorkingSet, WORKING_SET),
        (ObjectType::DataMask, MASK),
        (ObjectType::SoftKeyMask, SOFT_KEYS),
        (ObjectType::Key, KEY),
        (ObjectType::OutputString, LABEL),
        (ObjectType::Button, BUTTON),
        (ObjectType::PictureGraphic, PICTURE),
        (ObjectType::OutputString, KEY_LABEL),
        (ObjectType::FontAttributes, MASK_FONT),
        (ObjectType::FontAttributes, KEY_FONT),
    ] {
        pool.add(object(object_type, value));
    }
    edit!(pool, WorkingSet, WORKING_SET, |set| {
        set.active_mask = id(MASK);
        set.selectable = true;
        set.object_refs = vec![at(KEY_LABEL, 0, 20)];
    });
    edit!(pool, DataMask, MASK, |mask| {
        mask.soft_key_mask = NullableObjectId(Some(id(SOFT_KEYS)));
        mask.object_refs = vec![at(LABEL, 24, 120), at(BUTTON, 240, 360), at(PICTURE, 0, 0)];
    });
    edit!(pool, SoftKeyMask, SOFT_KEYS, |keys| {
        keys.objects = vec![id(KEY)];
    });
    edit!(pool, Key, KEY, |key| {
        key.object_refs = vec![at(KEY_LABEL, 0, 20)];
    });
    edit!(pool, OutputString, LABEL, |label| {
        label.width = 240;
        label.height = 48;
        label.font_attributes = NullableObjectId(Some(id(MASK_FONT)));
        label.variable_reference = NullableObjectId::NULL;
        label.options.transparent = true;
        label.justification.vertical = VerticalAlignment::Top;
        label.value = VtString::Text("Speed".into());
    });
    edit!(pool, Button, BUTTON, |button| {
        button.width = 120;
        button.height = 60;
        button.object_refs.clear();
    });
    edit!(pool, PictureGraphic, PICTURE, |picture| {
        picture.width = 96;
        picture.actual_width = 4;
        picture.actual_height = 2;
        picture.format = PictureGraphicFormat::EightBit;
        picture.data = vec![1, 2, 3, 4, 5, 6, 7, 8];
    });
    edit!(pool, OutputString, KEY_LABEL, |label| {
        label.width = 60;
        label.height = 16;
        label.font_attributes = NullableObjectId(Some(id(KEY_FONT)));
        label.variable_reference = NullableObjectId::NULL;
        label.options.transparent = true;
        label.justification.vertical = VerticalAlignment::Top;
        label.value = VtString::Text("Go".into());
    });
    edit!(pool, FontAttributes, MASK_FONT, |font| {
        font.font_size = FontSize::NonProportional(NonProportionalFontSize::Px16x24);
    });
    edit!(pool, FontAttributes, KEY_FONT, |font| {
        font.font_size = FontSize::NonProportional(NonProportionalFontSize::Px12x16);
    });
    pool
}

fn project(pool: ObjectPool) -> EditorProject {
    let mut project = EditorProject::from(pool);
    project
        .set_project_settings(480, (60, 60), VtVersion::Version4)
        .unwrap();
    project.mark_saved();
    project
}

fn terminal(terminal_id: &str) -> TerminalEntry {
    builtin_terminals()
        .into_iter()
        .find(|entry| entry.id == terminal_id)
        .unwrap()
}

fn custom(vt_version: u8, mask_size: u16, designator: (u16, u16)) -> TerminalEntry {
    TerminalEntry {
        id: "custom".into(),
        builtin: false,
        profile: TerminalProfile {
            name: "Custom".into(),
            vt_version,
            mask_size,
            designator_width: designator.0,
            designator_height: designator.1,
            touchscreen: Some(false),
            font_sizes: None,
        },
    }
}

fn evaluate(pool: ObjectPool, terminal: &TerminalEntry) -> Arc<TerminalEvaluation> {
    project(pool).evaluate_terminal(terminal).unwrap()
}

fn errors(evaluation: &TerminalEvaluation) -> Vec<String> {
    evaluation
        .report()
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.blocks_export())
        .map(|diagnostic| format!("{}: {}", diagnostic.code, diagnostic.message))
        .collect()
}

fn has(evaluation: &TerminalEvaluation, code: &str, stage: DesignStage, object: u16) -> bool {
    evaluation.report().diagnostics.iter().any(|diagnostic| {
        diagnostic.code == code
            && diagnostic.stage == stage
            && diagnostic.objects.iter().any(|o| o.id == object)
    })
}

#[test]
fn one_design_exports_to_every_builtin_terminal_with_stable_ids() {
    let project = project(pool());
    let before = (
        project.save_project().unwrap(),
        project.export_iop().unwrap(),
    );
    for terminal in builtin_terminals() {
        let evaluation = project.evaluate_terminal(&terminal).unwrap();
        assert_eq!(errors(&evaluation), Vec::<String>::new(), "{}", terminal.id);
        let version = terminal.profile.vt_version();
        let iop = evaluation.export_iop().unwrap();
        let parsed = ObjectPool::try_from_iop_for_version(iop.clone(), version).unwrap();

        let ids = |pool: &ObjectPool| -> Vec<_> {
            pool.objects().iter().map(|o| o.id().value()).collect()
        };
        assert_eq!(ids(&parsed), ids(project.get_pool()), "{}", terminal.id);
        // The preview draws the same geometry the terminal receives.
        for object in evaluation.adapted_pool().objects() {
            let exported = parsed.object_by_id(object.id()).unwrap();
            let size = |object: &Object| {
                object
                    .as_sized_object()
                    .map(|sized| (sized.width(), sized.height()))
            };
            assert_eq!(size(exported), size(object), "{}", object.id().value());
        }
        assert_eq!(
            get!(parsed, DataMask, MASK).object_refs,
            get!(evaluation.adapted_pool(), DataMask, MASK).object_refs
        );
        assert_eq!(
            get!(parsed, PictureGraphic, PICTURE).data_as_raw_encoded(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );

        // Repeating the work gives identical bytes and reports.
        let again = self::project(pool());
        let repeated = again.evaluate_terminal(&terminal).unwrap();
        assert_eq!(repeated.export_iop().unwrap(), iop);
        assert_eq!(
            repeated.report().to_json().unwrap(),
            evaluation.report().to_json().unwrap()
        );
    }
    assert!(!project.is_dirty());
    assert!(!project.undo_available() || project.undo_description().is_some());
    assert_eq!(
        before,
        (
            project.save_project().unwrap(),
            project.export_iop().unwrap()
        )
    );
}

#[test]
fn a_480_layout_is_scaled_to_a_200_mask_and_a_60x47_designator() {
    let evaluation = evaluate(pool(), &terminal("amazone-amatron-3"));
    let adapted = evaluation.adapted_pool();

    // 200/480 = 5/12, truncated.
    let mask = get!(adapted, DataMask, MASK);
    assert_eq!(mask.object_refs[0].offset, Point { x: 10, y: 50 });
    assert_eq!(mask.object_refs[1].offset, Point { x: 100, y: 150 });
    let label = get!(adapted, OutputString, LABEL);
    assert_eq!((label.width, label.height), (100, 20));
    let button = get!(adapted, Button, BUTTON);
    assert_eq!((button.width, button.height), (50, 25));
    let picture = get!(adapted, PictureGraphic, PICTURE);
    assert_eq!((picture.width, picture.actual_width), (40, 4));

    // 60/60 across and 47/60 down.
    let key = get!(adapted, Key, KEY);
    assert_eq!(key.object_refs[0].offset, Point { x: 0, y: 15 });
    let key_label = get!(adapted, OutputString, KEY_LABEL);
    assert_eq!((key_label.width, key_label.height), (60, 12));

    // 16×24 becomes 6.7×10 and 12×16 becomes 12×12.5: the largest that fit.
    let size = |font| get!(adapted, FontAttributes, font).font_size;
    assert_eq!(
        size(MASK_FONT),
        FontSize::NonProportional(NonProportionalFontSize::Px6x8)
    );
    assert_eq!(
        size(KEY_FONT),
        FontSize::NonProportional(NonProportionalFontSize::Px8x12)
    );

    // Unchanged, the button lies outside the smaller mask.
    let outside = "TERMINAL_OUTSIDE_PARENT";
    assert!(has(&evaluation, outside, DesignStage::Unscaled, BUTTON));
    assert!(!has(&evaluation, outside, DesignStage::Adapted, BUTTON));
}

#[test]
fn designators_scale_to_every_reported_size() {
    for (designator, offset_y, size) in [
        ((60, 32), 10, (60, 8)),
        ((60, 47), 15, (60, 12)),
        ((60, 60), 20, (60, 16)),
        ((120, 80), 26, (120, 21)),
    ] {
        let evaluation = evaluate(pool(), &custom(4, 480, designator));
        let adapted = evaluation.adapted_pool();
        for refs in [
            get!(adapted, Key, KEY).object_refs,
            get!(adapted, WorkingSet, WORKING_SET).object_refs,
        ] {
            assert_eq!(
                refs[0].offset,
                Point { x: 0, y: offset_y },
                "{designator:?}"
            );
        }
        let label = get!(adapted, OutputString, KEY_LABEL);
        assert_eq!((label.width, label.height), size, "{designator:?}");
        assert!(!has(
            &evaluation,
            "TERMINAL_OUTSIDE_PARENT",
            DesignStage::Adapted,
            KEY_LABEL
        ));
    }
}

#[test]
fn aux_n_blocks_vt2_and_passes_from_vt3() {
    let mut pool = pool();
    let mut input = object(ObjectType::AuxiliaryInputType2, 60);
    if let Object::AuxiliaryInputType2(input) = &mut input {
        input.object_refs = vec![at(KEY_LABEL, 0, 20)];
    }
    pool.add(input);
    let vt2 = evaluate(pool.clone(), &terminal("amazone-amatron-3"));
    assert!(!vt2.report().export_ready);
    assert!(vt2.export_iop().is_err());
    assert!(has(&vt2, "VT_OBJECT_UNSUPPORTED", DesignStage::Adapted, 60));
    assert_eq!(vt2.report().compatible_vt_versions, [3, 4, 5, 6]);
    assert_eq!(vt2.report().lowest_compatible_vt_version, Some(3));

    let vt3 = evaluate(pool, &terminal("mueller-basic"));
    assert_eq!(errors(&vt3), Vec::<String>::new());
    vt3.export_iop().unwrap();
}

#[test]
fn vertical_justification_is_replaced_on_vt3_and_kept_on_vt4() {
    let mut pool = pool();
    edit!(pool, OutputString, LABEL, |label| {
        label.justification.vertical = VerticalAlignment::Middle;
    });
    let vt4 = evaluate(pool.clone(), &custom(4, 480, (60, 60)));
    assert!(vt4.report().changes.is_empty());
    assert_eq!(vt4.report().lowest_compatible_vt_version, Some(4));

    let vt3 = evaluate(pool, &custom(3, 480, (60, 60)));
    assert_eq!(errors(&vt3), Vec::<String>::new());
    assert!(!vt3.report().unscaled_compatible);
    let adapted = vt3.adapted_pool();
    // One 24 px line centred in 48 px starts 12 px lower.
    let label = get!(adapted, OutputString, LABEL);
    assert_eq!(label.justification.vertical, VerticalAlignment::Top);
    assert_eq!((label.width, label.height), (240, 36));
    assert_eq!(
        get!(adapted, DataMask, MASK).object_refs[0].offset,
        Point { x: 24, y: 132 }
    );
    assert!(vt3
        .report()
        .changes
        .iter()
        .all(|change| change.exactness == Exactness::Exact));
}

#[test]
fn a_font_shared_by_a_mask_and_a_key_conflicts_only_when_the_sizes_differ() {
    let mut pool = pool();
    edit!(pool, OutputString, KEY_LABEL, |label| {
        label.font_attributes = NullableObjectId(Some(id(MASK_FONT)));
    });
    let same = evaluate(pool.clone(), &custom(4, 480, (60, 60)));
    assert_eq!(errors(&same), Vec::<String>::new());

    let conflict = evaluate(pool, &custom(4, 200, (60, 60)));
    let code = "TERMINAL_SHARED_SCALE_CONFLICT";
    assert!(has(&conflict, code, DesignStage::Adapted, MASK_FONT));
    assert!(conflict.export_iop().is_err());
    let diagnostic = conflict
        .report()
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == code)
        .unwrap();
    assert_eq!(
        diagnostic.measurements["font_size"],
        serde_json::json!({"mask": "6x8", "designator": "16x24"})
    );
    assert!(!diagnostic.guidance.is_empty());
}

#[test]
fn text_that_no_longer_fits_at_6x8_is_reported() {
    let mut pool = pool();
    edit!(pool, OutputString, LABEL, |label| {
        label.width = 192;
        label.value = VtString::Text("Rate per hour".into()); // 13 × 16 > 192
    });
    // 13 characters of 6 px need 78 px; the box shrinks to 80 px.
    let fits = evaluate(pool.clone(), &custom(4, 200, (60, 60)));
    let clipped = "TERMINAL_TEXT_CLIPPED";
    assert!(has(&fits, clipped, DesignStage::Unscaled, LABEL));
    assert!(!has(&fits, clipped, DesignStage::Adapted, LABEL));

    edit!(pool, OutputString, LABEL, |label| {
        label.value = VtString::Text("Rate per hour!".into()); // 84 px
    });
    let small = evaluate(pool, &custom(4, 200, (60, 60)));
    assert!(has(&small, clipped, DesignStage::Adapted, LABEL));
    // 16×24 at 5/12 wants 6.7×10, so 6×8 is a fit, not a fallback.
    assert!(!has(
        &small,
        "TERMINAL_FONT_MINIMUM",
        DesignStage::Adapted,
        MASK_FONT
    ));
    assert!(small.report().export_ready, "clipping never blocks export");
}

#[test]
fn macros_move_and_resize_in_terminal_pixels() {
    let mut pool = pool();
    let mut commands = Vec::new();
    // Change Child Position: mask 2, label 11 to (240, -48).
    commands.extend([0xB4, 2, 0, 11, 0, 240, 0]);
    commands.extend((-48i16).to_le_bytes());
    // Change Size: button 12 to 240 × 120.
    commands.extend([0xA6, 12, 0, 240, 0, 120, 0, 0xFF]);
    pool.add(Object::Macro(Macro {
        id: id(70),
        commands,
    }));
    let evaluation = evaluate(pool, &custom(4, 200, (60, 60)));
    assert_eq!(errors(&evaluation), Vec::<String>::new());
    let mut expected = vec![0xB4, 2, 0, 11, 0, 100, 0];
    expected.extend((-20i16).to_le_bytes());
    expected.extend([0xA6, 12, 0, 100, 0, 50, 0, 0xFF]);
    assert_eq!(
        get!(evaluation.adapted_pool(), Macro, 70).commands,
        expected
    );
}

#[test]
fn buttons_on_terminals_without_touch_are_pointed_out() {
    let evaluation = evaluate(pool(), &terminal("mueller-basic"));
    let diagnostic = evaluation
        .report()
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == "TERMINAL_BUTTONS_WITHOUT_TOUCH")
        .unwrap();
    assert_eq!(diagnostic.severity, ValidationSeverity::Info);
    assert_eq!(diagnostic.objects[0].id, BUTTON);
    let touch = evaluate(pool(), &terminal("agiso-virtual-terminal"));
    assert!(!touch
        .report()
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == "TERMINAL_BUTTONS_WITHOUT_TOUCH"));
}

fn utf16(text: &str) -> VtString {
    let mut encoded_bytes = vec![0xFF, 0xFE];
    encoded_bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    VtString::Encoded { encoded_bytes }
}

/// Guidance of the compatibility findings about the unchanged design, by object.
fn unscaled_guidance(evaluation: &TerminalEvaluation, object: u16, word: &str) -> Vec<String> {
    evaluation
        .report()
        .diagnostics
        .iter()
        .filter(|finding| {
            finding.stage == DesignStage::Unscaled
                && finding.category == DiagnosticCategory::Compatibility
                && finding.objects.iter().any(|other| other.id == object)
                && finding.message.contains(word)
        })
        .map(|finding| finding.guidance.clone())
        .collect()
}

#[test]
fn findings_that_adaptation_resolves_ask_for_the_adapted_design() {
    const SOLVED: &str =
        "The adapted design replaces this. Upload the adapted pool to this terminal.";
    let vt3 = custom(3, 480, (60, 60));

    let mut middle = pool();
    edit!(middle, OutputString, LABEL, |label| {
        label.justification.vertical = VerticalAlignment::Middle;
    });
    let mut latin = pool();
    edit!(latin, OutputString, LABEL, |label| {
        label.value = utf16("Prüfung");
    });
    for design in [middle, latin] {
        let evaluation = evaluate(design, &vt3);
        assert_eq!(errors(&evaluation), Vec::<String>::new());
        assert_eq!(unscaled_guidance(&evaluation, LABEL, ""), [SOLVED]);
    }

    // The border option is replaced; a disabled button stays an error.
    let mut button = pool();
    edit!(button, Button, BUTTON, |button| {
        button.options.no_border = true;
        button.options.disabled = true;
    });
    let evaluation = evaluate(button, &vt3);
    assert_eq!(
        unscaled_guidance(&evaluation, BUTTON, "no_border"),
        [SOLVED]
    );
    let disabled = unscaled_guidance(&evaluation, BUTTON, "disabled");
    assert_eq!(disabled.len(), 1);
    assert!(disabled[0].contains("reference design"), "{disabled:?}");
    assert!(!errors(&evaluation).is_empty());

    let mut cyrillic = pool();
    edit!(cyrillic, OutputString, LABEL, |label| {
        label.value = utf16("Скорость");
    });
    let evaluation = evaluate(cyrillic, &vt3);
    assert!(!errors(&evaluation).is_empty());
    let guidance = unscaled_guidance(&evaluation, LABEL, "");
    assert!(!guidance.is_empty());
    assert!(guidance.iter().all(|text| text != SOLVED), "{guidance:?}");
}

#[test]
fn font_sizes_a_terminal_lacks_are_reported_even_when_they_scale_exactly() {
    const CODE: &str = "TERMINAL_FONT_SIZE_UNSUPPORTED";
    // Half of the mask font's 16x24 is a size this terminal has.
    let mut terminal = custom(4, 240, (60, 60));
    let evaluation = evaluate(pool(), &terminal);
    assert!(!has(&evaluation, CODE, DesignStage::Unscaled, MASK_FONT));

    terminal.profile.font_sizes = Some(vec![NonProportionalFontSize::Px8x12]);
    let evaluation = evaluate(pool(), &terminal);
    assert_eq!(errors(&evaluation), Vec::<String>::new());
    for font in [MASK_FONT, KEY_FONT] {
        assert!(has(&evaluation, CODE, DesignStage::Unscaled, font));
        assert!(!has(&evaluation, CODE, DesignStage::Adapted, font));
    }
    let guidance = unscaled_guidance(&evaluation, MASK_FONT, "16x24");
    assert_eq!(guidance.len(), 1);
    assert!(guidance[0].contains("Upload the adapted pool"));
}

#[test]
fn only_unknown_capabilities_ask_for_a_custom_profile() {
    let asks = |terminal: &TerminalEntry| {
        let evaluation = evaluate(pool(), terminal);
        let unknown = evaluation
            .report()
            .diagnostics
            .iter()
            .filter(|finding| finding.code == "TERMINAL_CAPABILITY_UNKNOWN")
            .map(|finding| finding.guidance.contains("custom profile"))
            .collect::<Vec<_>>();
        assert!(!unknown.is_empty());
        unknown.contains(&true)
    };
    let mut terminal = custom(4, 480, (60, 60));
    assert!(asks(&terminal), "font sizes are unknown");
    terminal.profile.font_sizes = Some(vec![
        NonProportionalFontSize::Px12x16,
        NonProportionalFontSize::Px16x24,
    ]);
    assert!(!asks(&terminal), "everything a profile can hold is known");
    terminal.profile.touchscreen = None;
    assert!(asks(&terminal), "the touchscreen is unknown");
}

const MACRO: u16 = 60;
const OPERAND: &str = "TERMINAL_MACRO_OPERAND_UNSUPPORTED";

fn with_macro(mut pool: ObjectPool, commands: &[[u8; 8]]) -> ObjectPool {
    let mut object = object(ObjectType::Macro, MACRO);
    if let Object::Macro(object) = &mut object {
        object.commands = commands.concat();
    }
    pool.add(object);
    pool
}

#[test]
fn macros_cannot_set_what_the_terminal_does_not_know() {
    let checkbox = 14;
    let mut design = pool();
    design.add(object(ObjectType::InputBoolean, checkbox));
    edit!(design, InputBoolean, checkbox, |checkbox| {
        checkbox.foreground_colour = id(MASK_FONT).into();
    });
    let variable = 16;
    design.add(object(ObjectType::NumberVariable, variable));
    design.add(object(ObjectType::InputBoolean, 17));
    edit!(design, InputBoolean, 17, |checkbox| {
        checkbox.foreground_colour = id(MASK_FONT).into();
        checkbox.variable_reference = id(variable).into();
    });
    let (button, font, checkbox) = (BUTTON as u8, MASK_FONT as u8, checkbox as u8);
    let variable = variable as u8;
    for (command, message) in [
        (
            [0xAF, button, 0, 6, 0x10, 0, 0, 0],
            "Command 1 changes the button's options, which requires VT4 or later",
        ),
        (
            [0xAF, button, 0, 6, 0, 0, 0, 0],
            "Command 1 changes the button's options, which requires VT4 or later",
        ),
        (
            [0xA1, button, 0, 0, 255, 255, 255, 255],
            "Command 1 enables or disables a button, which requires VT4 or later",
        ),
        (
            [0xA1, button, 0, 1, 255, 255, 255, 255],
            "Command 1 enables or disables a button, which requires VT4 or later",
        ),
        (
            [0xA2, checkbox, 0, 0, 255, 255, 255, 255],
            "Command 1 activates the input for editing, which requires VT4 or later",
        ),
        (
            [0xAA, font, 0, 0, 5, 5, 0, 255],
            "Command 1 selects the Cyrillic character set, which requires VT4 or later",
        ),
        (
            [0xAF, font, 0, 3, 5, 0, 0, 0],
            "Command 1 selects the Cyrillic character set, which requires VT4 or later",
        ),
        (
            [0xA8, checkbox, 0, 255, 2, 0, 0, 0],
            "Command 1 sets an Input Boolean to 2 instead of 0 or 1, which requires VT4 or later",
        ),
        (
            [0xA8, variable, 0, 255, 2, 0, 0, 0],
            "Command 1 sets an Input Boolean to 2 instead of 0 or 1, which requires VT4 or later",
        ),
    ] {
        let design = with_macro(design.clone(), &[command]);
        let vt3 = evaluate(design.clone(), &custom(3, 480, (60, 60)));
        assert_eq!(errors(&vt3), [format!("{OPERAND}: {message}")]);
        assert!(!vt3.report().export_ready);
        assert!(vt3.export_iop().is_err());
        assert!(has(&vt3, OPERAND, DesignStage::Unscaled, MACRO));
        assert_eq!(vt3.report().lowest_compatible_vt_version, Some(4));
        // The project's own export keeps its rules.
        assert!(
            !validate_complete_pool_state_for_version(&design, VtVersion::Version3)
                .iter()
                .any(|finding| finding.severity == ValidationSeverity::Error)
        );
        let vt4 = evaluate(design, &custom(4, 480, (60, 60)));
        assert_eq!(errors(&vt4), Vec::<String>::new());
    }
    // This is replaced, so only the unchanged design has the problem.
    let hyphens = with_macro(pool(), &[[0xAF, LABEL as u8, 0, 5, 0x06, 0, 0, 0]]);
    let vt3 = evaluate(hyphens, &custom(3, 480, (60, 60)));
    assert_eq!(errors(&vt3), Vec::<String>::new());
    let guidance = unscaled_guidance(&vt3, MACRO, "turns on wrapping at hyphens");
    assert_eq!(guidance.len(), 1);
    assert!(guidance[0].contains("adapted pool"), "{guidance:?}");
    // One explanation for one problem: centring that only a macro turns on.
    let centred = with_macro(pool(), &[[0xAF, LABEL as u8, 0, 7, 0x04, 0, 0, 0]]);
    let vt3 = evaluate(centred, &custom(3, 480, (60, 60)));
    assert_eq!(errors(&vt3).len(), 1, "{:?}", errors(&vt3));
    assert!(errors(&vt3)[0].starts_with("TERMINAL_DOWNGRADE_REFUSED"));
    // Another problem of the same object still has its own explanation.
    let mut entry = pool();
    let input = 15;
    entry.add(object(ObjectType::InputString, input));
    edit!(entry, InputString, input, |o| {
        (o.width, o.height) = (240, 48);
        o.font_attributes = id(MASK_FONT).into();
        o.justification.vertical = VerticalAlignment::Middle;
    });
    edit!(entry, DataMask, MASK, |mask| {
        mask.object_refs.push(at(input, 24, 200));
    });
    let mut touch = custom(3, 480, (60, 60));
    touch.profile.touchscreen = Some(true);
    let activate = [0xA2, input as u8, 0, 0, 255, 255, 255, 255];
    let vt3 = evaluate(with_macro(entry, &[activate]), &touch);
    for code in ["TERMINAL_DOWNGRADE_REFUSED", OPERAND] {
        assert!(has(&vt3, code, DesignStage::Adapted, input), "{code}");
    }
    // The advice for a macro on a transparent button solves the problem.
    let mut transparent = with_macro(pool(), &[[0xAF, button, 0, 6, 0, 0, 0, 0]]);
    edit!(transparent, DataMask, MASK, |mask| {
        mask.object_refs = vec![at(BUTTON, 240, 360)];
    });
    edit!(transparent, Button, BUTTON, |button| {
        button.options.transparent_background = true;
    });
    let vt3 = evaluate(transparent, &custom(3, 480, (60, 60)));
    assert_eq!(errors(&vt3).len(), 1, "{:?}", errors(&vt3));
    assert!(errors(&vt3)[0].starts_with(OPERAND));
}

#[test]
fn an_input_boolean_cannot_show_other_values_before_vt4() {
    let (variable, checkbox) = (16, 17);
    let design = |value: u32, shown: bool| {
        let mut design = pool();
        design.add(object(ObjectType::NumberVariable, variable));
        edit!(design, NumberVariable, variable, |o| {
            o.value = value;
        });
        design.add(object(ObjectType::InputBoolean, checkbox));
        edit!(design, InputBoolean, checkbox, |checkbox| {
            checkbox.foreground_colour = id(MASK_FONT).into();
            if shown {
                checkbox.variable_reference = id(variable).into();
            }
        });
        design
    };
    let vt3 = evaluate(design(2, true), &custom(3, 480, (60, 60)));
    assert_eq!(
        errors(&vt3),
        [
            "TERMINAL_VARIABLE_VALUE_UNSUPPORTED: An Input Boolean shows the value 2; before VT4 \
             it can only be 0 or 1"
        ]
    );
    assert!(vt3.export_iop().is_err());
    assert_eq!(vt3.report().lowest_compatible_vt_version, Some(4));
    // The same when only a macro selects the variable, or writes its value.
    let select = [0xAF, checkbox as u8, 0, 4, variable as u8, 0, 0, 0];
    let write = [0xA8, variable as u8, 0, 255, 2, 0, 0, 0];
    for (value, commands, code) in [
        (2, vec![select], "TERMINAL_VARIABLE_VALUE_UNSUPPORTED"),
        (1, vec![select, write], OPERAND),
    ] {
        let design = with_macro(design(value, false), &commands);
        let vt3 = evaluate(design.clone(), &custom(3, 480, (60, 60)));
        assert_eq!(errors(&vt3).len(), 1, "{:?}", errors(&vt3));
        assert!(errors(&vt3)[0].starts_with(code));
        let vt4 = evaluate(design, &custom(4, 480, (60, 60)));
        assert_eq!(errors(&vt4), Vec::<String>::new());
    }
    for (value, shown, vt_version) in [(1, true, 3), (2, false, 3), (2, true, 4)] {
        let fine = evaluate(design(value, shown), &custom(vt_version, 480, (60, 60)));
        assert_eq!(errors(&fine), Vec::<String>::new());
    }
}
