//! Which scale an object gets from the places that use it.

use super::*;
use ag_iso_stack::object_pool::object_attributes::{NonProportionalFontSize as Font, ObjectLabel};

/// Scales designators by 2 and 4/3, and masks by 5/12.
fn different() -> TerminalProfile {
    terminal(4, 200, (120, 80))
}

fn size(adapted: &AdaptedPool, id: u16) -> (u16, u16) {
    let rectangle = converted!(adapted, OutputRectangle id);
    (rectangle.width, rectangle.height)
}

fn rectangle(id: u16) -> Object {
    object!(OutputRectangle id, width: 48, height: 24)
}

/// `rectangle` on a mask.
const ON_MASK: (u16, u16) = (20, 10);
/// `rectangle` in a designator.
const IN_DESIGNATOR: (u16, u16) = (96, 32);

#[test]
fn wrappers_pass_their_context_on() {
    let mut design = Design::new([
        object!(DataMask 1, object_refs: children(&[
            (10, 0, 0), (11, 0, 0), (12, 0, 0), (13, 0, 0), (14, 0, 0), (15, 0, 0),
        ])),
        object!(Container 10, object_refs: children(&[(20, 0, 0)])),
        object!(InputList 11, list_items: vec![null_or(21), null_or(u16::MAX)]),
        object!(OutputList 12, list_items: vec![null_or(22)]),
        object!(ObjectPointer 13, value: null_or(23)),
        object!(ExternalObjectPointer 14, default_object_id: null_or(24)),
        object!(Animation 15, object_refs: children(&[(25, 0, 0)])),
        rectangle(20),
        rectangle(21),
        rectangle(22),
        rectangle(23),
        rectangle(24),
        rectangle(25),
        rectangle(27),
    ]);
    design.allowed.insert(13, vec![27, 999]);
    let adapted = design.scale(&different());
    for id in [20, 21, 22, 23, 24, 25, 27] {
        assert_eq!(size(&adapted, id), ON_MASK, "object {id}");
    }
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn pointer_targets_follow_a_pointer_in_a_key() {
    let mut design = Design::new([
        object!(Key 1, object_refs: children(&[(10, 0, 0)])),
        object!(ObjectPointer 10, value: null_or(11)),
        rectangle(11),
        rectangle(12),
    ]);
    design.allowed.insert(10, vec![11, 12]);
    let adapted = design.scale(&different());
    assert_eq!(size(&adapted, 11), IN_DESIGNATOR);
    assert_eq!(size(&adapted, 12), IN_DESIGNATOR);
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn designator_owners_keep_their_scale_wherever_they_are_shown() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0), (11, 0, 0), (12, 0, 0)])),
        object!(WorkingSet 10, active_mask: id(1), object_refs: children(&[(20, 30, 30)])),
        object!(ObjectPointer 11, value: null_or(13)),
        object!(AuxiliaryControlDesignatorType2 12, auxiliary_object_id: null_or(14)),
        object!(AuxiliaryFunctionType2 13, object_refs: children(&[(21, 30, 30)])),
        object!(AuxiliaryInputType2 14, object_refs: children(&[(22, 30, 30)])),
        object!(SoftKeyMask 15, objects: vec![id(16)]),
        object!(Key 16, object_refs: children(&[(23, 30, 30)])),
        rectangle(20),
        rectangle(21),
        rectangle(22),
        rectangle(23),
    ]);
    let adapted = design.scale(&different());
    for id in [20, 21, 22, 23] {
        assert_eq!(size(&adapted, id), IN_DESIGNATOR, "object {id}");
    }
    for refs in [
        &converted!(adapted, WorkingSet 10).object_refs,
        &converted!(adapted, AuxiliaryFunctionType2 13).object_refs,
        &converted!(adapted, AuxiliaryInputType2 14).object_refs,
        &converted!(adapted, Key 16).object_refs,
    ] {
        assert_eq!(offsets(refs), [(60, 40)]);
    }
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn a_label_in_buttons_of_different_size_uses_the_mask_scale() {
    let button = |id, width, height| object!(Button id, width: width, height: height, object_refs: children(&[(20, 12, 12)]));
    let label = |objects: Vec<Object>| {
        let design = Design::new(objects);
        let adapted = design.scale(&small());
        assert_eq!(adapted.diagnostics, []);
        adapted
    };
    let mask = object!(DataMask 1, object_refs: children(&[(10, 0, 0), (11, 0, 0)]));
    // Equal buttons agree on the scale of their faces: 92×40 to 33×12.
    let adapted = label(vec![
        mask.clone(),
        button(10, 100, 48),
        button(11, 100, 48),
        rectangle(20),
    ]);
    assert_eq!(size(&adapted, 20), (17, 7));

    let adapted = label(vec![
        mask,
        button(10, 100, 48),
        button(11, 200, 88),
        rectangle(20),
    ]);
    assert_eq!(size(&adapted, 20), ON_MASK);
    // Offsets still follow each button's own face: 33/92 and 12/40, and
    // 192×80 to 75×28.
    assert_eq!(
        offsets(&converted!(adapted, Button 10).object_refs),
        [(4, 3)]
    );
    assert_eq!(
        offsets(&converted!(adapted, Button 11).object_refs),
        [(4, 4)]
    );
}

#[test]
fn shared_fonts_and_lines_do_not_depend_on_buttons() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0), (20, 0, 0)])),
        object!(Button 10, width: 100, height: 48, object_refs: children(&[(21, 0, 0)])),
        object!(OutputString 20, font_attributes: null_or(30)),
        object!(OutputString 21, font_attributes: null_or(30)),
        object!(FontAttributes 30, font_size: fixed(Font::Px24x32)),
    ]);
    let adapted = design.scale(&small());
    // 24×32 × 5/12 = 10×13.33. The button face alone would give 8.6×9.6.
    assert_eq!(
        converted!(adapted, FontAttributes 30).font_size,
        fixed(Font::Px8x12)
    );
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn a_font_on_a_mask_and_a_key_is_shared_when_both_need_the_same_size() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(Key 2, object_refs: children(&[(11, 0, 0)])),
        object!(OutputString 10, font_attributes: null_or(20)),
        object!(OutputString 11, font_attributes: null_or(20)),
        object!(FontAttributes 20, font_size: fixed(Font::Px12x16)),
    ]);
    // Masks need 9×12, designators 12×12.8: both give 8×12.
    let adapted = design.scale(&terminal(4, 360, (60, 48)));
    assert_eq!(
        converted!(adapted, FontAttributes 20).font_size,
        fixed(Font::Px8x12)
    );
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn a_font_on_a_mask_and_a_key_conflicts_when_the_sizes_differ() {
    let mut design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(Key 2, object_refs: children(&[(11, 0, 0)])),
        object!(OutputString 10, font_attributes: null_or(20)),
        object!(OutputString 11, font_attributes: null_or(20)),
        object!(FontAttributes 20, font_size: fixed(Font::Px12x16)),
    ]);
    design.names = [(10, "Speed"), (2, "Start key"), (20, "Body font")]
        .map(|(id, name)| (id, name.to_owned()))
        .into();
    let adapted = design.scale(&different());
    // 5×6.67 on masks, 24×21.33 in designators.
    let conflict = adapted
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code != "TERMINAL_FONT_MINIMUM")
        .unwrap();
    // The string in the key has no name, so its key is named.
    assert_conflict(conflict, &[20, 10, 2]);
    assert_eq!(
        conflict.measurements,
        [("font_size".to_owned(), needs("6x8", "16x16"))].into()
    );
    assert_eq!(
        conflict.message,
        "Used on masks by ‘Speed’ and in designators by ‘Start key’, which need different values \
         for font size"
    );
    assert_eq!(conflict.objects[0].name.as_deref(), Some("Body font"));
    // Previews keep working with the mask's size.
    assert_eq!(
        converted!(adapted, FontAttributes 20).font_size,
        fixed(Font::Px6x8)
    );
}

#[test]
fn every_shared_object_that_differs_is_reported_with_its_own_users() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(Key 2, object_refs: children(&[(10, 0, 0)])),
        object!(Container 10, width: 0, height: 0, object_refs: children(&[(11, 24, 0), (12, 0, 0)])),
        rectangle(11),
        object!(OutputRectangle 12, width: 0, height: 0),
    ]);
    let adapted = design.scale(&different());
    // The container itself has no size, but its children move differently.
    // Object 12 is the same everywhere, although its parent is not.
    let [container, child] = adapted.diagnostics.as_slice() else {
        panic!("{:#?}", adapted.diagnostics)
    };
    // The shared container does not explain why its child is shared.
    assert_conflict(container, &[10, 1, 2]);
    assert_eq!(
        container.measurements,
        [("object_refs[0].offset.x".to_owned(), needs(10, 48))].into()
    );
    assert_conflict(child, &[11, 1, 2]);
    assert_eq!(
        child.measurements,
        [
            ("width".to_owned(), needs(20, 96)),
            ("height".to_owned(), needs(10, 32)),
        ]
        .into()
    );
    assert_eq!(size(&adapted, 11), ON_MASK);
    assert_eq!(
        offsets(&converted!(adapted, Container 10).object_refs)[0],
        (10, 0)
    );
}

#[test]
fn a_property_only_one_scale_changes_reports_the_original_for_the_other() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(Key 2, object_refs: children(&[(10, 0, 0)])),
        rectangle(10),
    ]);
    let adapted = design.scale(&terminal(4, 480, (120, 60)));
    let conflict = only(&adapted);
    assert_conflict(conflict, &[10, 1, 2]);
    assert_eq!(
        conflict.measurements,
        [("width".to_owned(), needs(48, 96))].into()
    );
    assert_eq!(adapted.pool, design.pool);
}

#[test]
fn fallback_usages_only_place_objects_nothing_else_uses() {
    let label = |object: u16, graphic: u16| ObjectLabel {
        id: id(object),
        string_variable_reference: NullableObjectId::NULL,
        font_type: 0,
        graphic_representation: null_or(graphic),
    };
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(20, 0, 0), (21, 0, 0), (22, 0, 0)])),
        object!(KeyGroup 2, name: id(10), key_group_icon: null_or(20)),
        object!(WindowMask 3, name: id(11), window_title: null_or(12), window_icon: null_or(21)),
        object!(ObjectLabelReferenceList 4, object_labels: vec![label(1, 13), label(2, 22)]),
        // Its other fallback already placed object 13.
        object!(ExternalObjectDefinition 5, objects: vec![null_or(14), null_or(13)]),
        object!(OutputString 10, width: 48, height: 24, font_attributes: null_or(30)),
        rectangle(11),
        rectangle(12),
        rectangle(13),
        rectangle(14),
        rectangle(20),
        rectangle(21),
        // The key group's name shares its font with a label on the mask.
        object!(OutputString 22, font_attributes: null_or(30)),
        object!(FontAttributes 30, font_size: fixed(Font::Px24x32)),
    ]);
    let adapted = design.scale(&different());
    assert_eq!(adapted.diagnostics, []);
    let name = converted!(adapted, OutputString 10);
    assert_eq!((name.width, name.height), IN_DESIGNATOR);
    for id in [11, 12, 13] {
        assert_eq!(size(&adapted, id), IN_DESIGNATOR, "object {id}");
    }
    for id in [14, 20, 21] {
        assert_eq!(size(&adapted, id), ON_MASK, "object {id}");
    }
    assert_eq!(
        converted!(adapted, FontAttributes 30).font_size,
        fixed(Font::Px8x12)
    );
}

#[test]
fn an_input_boolean_only_uses_the_colour_of_its_font() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0), (11, 0, 0)])),
        object!(Key 2, object_refs: children(&[(12, 0, 0)])),
        object!(InputBoolean 10, foreground_colour: null_or(20)),
        object!(InputBoolean 11, foreground_colour: null_or(21)),
        object!(OutputString 12, font_attributes: null_or(20)),
        object!(FontAttributes 20, font_size: fixed(Font::Px12x16)),
        object!(FontAttributes 21, font_size: fixed(Font::Px24x32)),
    ]);
    let adapted = design.scale(&different());
    assert_eq!(adapted.diagnostics, []);
    assert_eq!(
        converted!(adapted, FontAttributes 20).font_size,
        fixed(Font::Px16x16)
    );
    assert_eq!(
        converted!(adapted, FontAttributes 21).font_size,
        fixed(Font::Px8x12)
    );
}

#[test]
fn unplaced_objects_scale_with_the_mask_and_are_listed_once() {
    let design = Design::new([
        object!(DataMask 1),
        object!(Key 2, object_refs: children(&[(13, 0, 0)])),
        object!(Container 12, width: 48, height: 24, object_refs: children(&[(10, 24, 0), (13, 0, 0)])),
        rectangle(10),
        rectangle(13),
        // Reached by the pointer, which has no geometry itself.
        object!(ObjectPointer 14, value: null_or(15)),
        rectangle(15),
        // A cycle without a beginning.
        object!(Container 17, width: 48, height: 24, object_refs: children(&[(16, 24, 0)])),
        object!(Container 16, width: 48, height: 24, object_refs: children(&[(17, 24, 0)])),
        object!(NumberVariable 18),
    ]);
    let adapted = design.scale(&different());
    let info = only(&adapted);
    assert_eq!(info.code, "TERMINAL_UNPLACED_ASSUMED_MASK");
    assert_eq!(info.severity, ValidationSeverity::Info);
    assert_eq!(codes(&adapted)[0].1, [10, 12, 15, 16, 17]);
    assert!(info.message.starts_with("5 objects are not placed"));
    for id in [10, 15] {
        assert_eq!(size(&adapted, id), ON_MASK, "object {id}");
    }
    // An unplaced parent does not make its placed child conflict.
    assert_eq!(size(&adapted, 13), IN_DESIGNATOR);
    for id in [16, 17] {
        let container = converted!(adapted, Container id);
        assert_eq!((container.width, container.height), ON_MASK);
        assert_eq!(offsets(&container.object_refs), [(10, 0)]);
    }
    // Designators alone may scale too, and one of these could belong there.
    let adapted = design.scale(&terminal(4, 480, (120, 80)));
    assert_eq!(
        codes(&adapted),
        [("TERMINAL_UNPLACED_ASSUMED_MASK", vec![10, 12, 15, 16, 17])]
    );
    assert!(only(&adapted).message.contains("they keep their size"));
    assert_eq!(size(&adapted, 10), (48, 24));
    // The assumption does not matter when nothing scales.
    assert_eq!(design.scale(&terminal(4, 480, (60, 60))).diagnostics, []);
}

#[test]
fn fill_patterns_keep_their_resolution() {
    let pattern = |id| object!(PictureGraphic id, width: 48, actual_width: 48, actual_height: 8);
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0), (13, 0, 0)])),
        object!(OutputRectangle 10, width: 48, height: 24, fill_attributes: null_or(11)),
        object!(FillAttributes 11, fill_pattern: null_or(12)),
        pattern(12),
        // Also placed as a picture, which does scale.
        pattern(13),
        object!(FillAttributes 14, fill_pattern: null_or(13)),
    ]);
    let adapted = design.scale(&different());
    assert_eq!(adapted.diagnostics, []);
    assert_eq!(converted!(adapted, PictureGraphic 12).width, 48);
    assert_eq!(converted!(adapted, PictureGraphic 13).width, 20);
}

#[test]
fn cyclic_and_missing_references_end() {
    let mut design = Design::new([
        object!(DataMask 1, object_refs: children(&[(10, 0, 0), (999, 48, 0)])),
        object!(Key 2, object_refs: children(&[(14, 0, 0)])),
        // Buttons in each other, so every round gives another scale.
        object!(Button 10, width: 240, height: 240, object_refs: children(&[(11, 24, 24)])),
        object!(Button 11, width: 120, height: 120, object_refs: children(&[
            (10, 24, 24), (12, 0, 0),
        ])),
        object!(ObjectPointer 12, value: null_or(12)),
        object!(ObjectPointer 14, value: null_or(15)),
        object!(ObjectPointer 15, value: null_or(14)),
        object!(OutputString 16, font_attributes: null_or(998)),
    ]);
    design.allowed.insert(15, vec![15, 14, 997]);
    let adapted = design.scale(&small());
    let button = converted!(adapted, Button 10);
    assert_eq!((button.width, button.height), (100, 100));
    assert_eq!(
        offsets(&converted!(adapted, DataMask 1).object_refs)[1],
        (20, 0)
    );
    assert_eq!(
        codes(&adapted),
        [("TERMINAL_UNPLACED_ASSUMED_MASK", vec![16])]
    );
}
