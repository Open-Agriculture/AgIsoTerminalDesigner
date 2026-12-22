//! Geometry of every object type.

use super::*;
use crate::terminal::report::{ChangeKind, Exactness};
use ag_iso_stack::object_pool::{object_attributes::Point, ObjectType};

/// Put objects 10 to 19 on a data mask, all at (100, -100). Others are only
/// placed by those.
fn on_mask(objects: impl IntoIterator<Item = Object>) -> Design {
    let objects: Vec<_> = objects.into_iter().collect();
    let refs: Vec<_> = objects
        .iter()
        .map(|object| (object.id().value(), 100, -100))
        .filter(|(id, ..)| (10..20).contains(id))
        .collect();
    Design::new(
        [object!(DataMask 1, object_refs: children(&refs))]
            .into_iter()
            .chain(objects),
    )
}

#[test]
fn objects_with_a_width_and_height_scale_both_down() {
    macro_rules! check {
        ($($variant:ident),+) => {$(
            let design = on_mask([object!($variant 10, width: 101, height: 41)]);
            let adapted = design.scale(&small());
            let object = converted!(adapted, $variant 10);
            // 101 × 5/12 = 42.08; 41 × 5/12 = 17.08.
            assert_eq!((object.width, object.height), (42, 17), stringify!($variant));
            assert_eq!(offsets(&converted!(adapted, DataMask 1).object_refs), [(41, -41)]);
            assert_eq!(adapted.diagnostics, []);
        )+};
    }
    check!(
        Container,
        Button,
        InputString,
        InputNumber,
        InputList,
        OutputString,
        OutputNumber,
        OutputList,
        OutputLine,
        OutputRectangle,
        OutputEllipse,
        OutputPolygon,
        OutputLinearBarGraph,
        OutputArchedBarGraph,
        Animation,
        ScaledGraphic
    );
}

#[test]
fn changes_describe_what_happened() {
    let design = on_mask([object!(OutputRectangle 10, width: 100, height: 40)]);
    let adapted = design.scale(&small());
    let properties: Vec<_> = adapted
        .changes
        .iter()
        .map(|change| (change.object.id, change.property.as_str()))
        .collect();
    assert_eq!(
        properties,
        [
            (1, "object_refs[0].offset.x"),
            (1, "object_refs[0].offset.y"),
            (10, "width"),
            (10, "height"),
        ]
    );
    let width = change(&adapted, 10, "width");
    assert_eq!((&width.original, &width.adapted), (&json!(100), &json!(41)));
    assert_eq!(
        (width.kind, width.exactness),
        (ChangeKind::Geometry, Exactness::Exact)
    );
    assert_eq!(
        width.reason,
        "Scaled with the data mask (from 480 to 200 pixels)"
    );
}

#[test]
fn width_only_objects_fit_both_axes() {
    let design = Design::new([
        object!(Key 1, object_refs: children(&[(10, 30, 30), (11, 0, 0), (12, 0, 0)])),
        object!(InputBoolean 10, width: 30),
        object!(OutputMeter 11, width: 30),
        object!(PictureGraphic 12, width: 30),
    ]);
    let adapted = design.scale(&terminal(4, 480, (120, 47)));
    // 47/60 is the smaller factor: 30 × 47/60 = 23.5.
    assert_eq!(converted!(adapted, InputBoolean 10).width, 23);
    assert_eq!(converted!(adapted, OutputMeter 11).width, 23);
    assert_eq!(converted!(adapted, PictureGraphic 12).width, 23);
    assert_eq!(
        offsets(&converted!(adapted, Key 1).object_refs)[0],
        (60, 23)
    );
}

#[test]
fn pictures_keep_their_bitmap() {
    let data: Vec<u8> = (0..=255).cycle().take(640).collect();
    let design = on_mask([object!(
        PictureGraphic 10,
        width: 64,
        actual_width: 32,
        actual_height: 20,
        data: data.clone(),
    )]);
    let adapted = design.scale(&small());
    let picture = converted!(adapted, PictureGraphic 10);
    assert_eq!(picture.width, 26);
    assert_eq!((picture.actual_width, picture.actual_height), (32, 20));
    assert_eq!(picture.data, data);
    let properties: Vec<_> = adapted
        .changes
        .iter()
        .filter(|change| change.object.id == 10)
        .map(|change| change.property.as_str())
        .collect();
    assert_eq!(properties, ["width"]);
}

#[test]
fn polygon_points_scale_inside_the_scaled_box() {
    let point = |x, y| Point { x, y };
    let design = on_mask([object!(
        OutputPolygon 10,
        width: 100,
        height: 100,
        // The last pixel inside, the edge, and a point outside the box.
        points: vec![point(0, 0), point(50, 99), point(100, 100), point(120, 7)],
    )]);
    let adapted = design.scale(&small());
    let polygon = converted!(adapted, OutputPolygon 10);
    assert_eq!((polygon.width, polygon.height), (41, 41));
    // 99 × 5/12 = 41.25 would be outside the 41 pixels that are left.
    assert_eq!(
        polygon.points,
        [point(0, 0), point(20, 40), point(41, 41), point(50, 2)]
    );
    assert_eq!(change(&adapted, 10, "points[1].y").adapted, json!(40));
}

#[test]
fn arched_bar_graph_and_line_widths_use_the_smaller_factor() {
    let design = Design::new([
        object!(Key 1, object_refs: children(&[(10, 0, 0), (11, 0, 0)])),
        object!(OutputArchedBarGraph 10, width: 60, height: 60, bar_graph_width: 15),
        object!(OutputLine 11, line_attributes: null_or(12)),
        object!(LineAttributes 12, line_width: 4),
    ]);
    let adapted = design.scale(&terminal(4, 480, (120, 80)));
    let graph = converted!(adapted, OutputArchedBarGraph 10);
    assert_eq!((graph.width, graph.height), (120, 80));
    assert_eq!(graph.bar_graph_width, 20);
    // 4 × 80/60 = 5.33.
    assert_eq!(converted!(adapted, LineAttributes 12).line_width, 5);
}

#[test]
fn zero_stays_zero_and_thin_things_stay_visible() {
    let design = on_mask([
        object!(OutputLine 10, width: 100, height: 0, line_attributes: null_or(20)),
        object!(OutputLine 11, width: 1, height: 2, line_attributes: null_or(21)),
        object!(OutputArchedBarGraph 12, width: 0, height: 0, bar_graph_width: 0),
        object!(LineAttributes 20, line_width: 0),
        object!(LineAttributes 21, line_width: 1),
    ]);
    let adapted = design.scale(&terminal(4, 48, (60, 60)));
    let line = |id| {
        let line = converted!(adapted, OutputLine id);
        (line.width, line.height)
    };
    assert_eq!(line(10), (10, 0));
    assert_eq!(line(11), (1, 1));
    let graph = converted!(adapted, OutputArchedBarGraph 12);
    assert_eq!(
        (graph.width, graph.height, graph.bar_graph_width),
        (0, 0, 0)
    );
    assert_eq!(converted!(adapted, LineAttributes 20).line_width, 0);
    assert_eq!(converted!(adapted, LineAttributes 21).line_width, 1);
}

#[test]
fn graphics_context_scales_viewport_canvas_and_cursor() {
    let design = on_mask([object!(
        GraphicsContext 10,
        viewport_width: 120,
        viewport_height: 60,
        viewport_x: -25,
        viewport_y: 30,
        canvas_width: 100,
        canvas_height: 200,
        viewport_zoom: 1.5,
        graphics_cursor_x: 99,
        graphics_cursor_y: -7,
    )]);
    let adapted = design.scale(&small());
    let context = converted!(adapted, GraphicsContext 10);
    assert_eq!((context.viewport_width, context.viewport_height), (50, 25));
    assert_eq!((context.viewport_x, context.viewport_y), (-10, 12));
    assert_eq!((context.canvas_width, context.canvas_height), (41, 83));
    // The cursor stays on the canvas.
    assert_eq!(
        (context.graphics_cursor_x, context.graphics_cursor_y),
        (40, -2)
    );
    assert_eq!(context.viewport_zoom, 1.5);
}

#[test]
fn designators_scale_each_axis() {
    for (designator, size, offset) in [
        ((120, 80), (80, 40), (20, -13)),
        ((60, 47), (40, 23), (10, -7)),
        ((60, 32), (40, 16), (10, -5)),
    ] {
        macro_rules! check {
            ($($variant:ident),+) => {$(
                let design = Design::new([
                    object!($variant 1, object_refs: children(&[(10, 10, -10)])),
                    object!(OutputRectangle 10, width: 40, height: 30),
                ]);
                let adapted = design.scale(&terminal(4, 200, designator));
                let rectangle = converted!(adapted, OutputRectangle 10);
                assert_eq!((rectangle.width, rectangle.height), size, stringify!($variant));
                assert_eq!(offsets(&converted!(adapted, $variant 1).object_refs), [offset]);
                assert_eq!(adapted.diagnostics, []);
            )+};
        }
        check!(
            Key,
            WorkingSet,
            AuxiliaryFunctionType1,
            AuxiliaryInputType1,
            AuxiliaryFunctionType2,
            AuxiliaryInputType2
        );
    }
}

#[test]
fn alarm_and_window_mask_children_scale_like_data_masks() {
    let design = Design::new([
        object!(AlarmMask 1, object_refs: children(&[(10, 48, 96)])),
        object!(WindowMask 2, object_refs: children(&[(11, 48, 96)]), objects: vec![null_or(12)]),
        object!(OutputRectangle 10, width: 120, height: 12),
        object!(OutputRectangle 11, width: 120, height: 12),
        object!(OutputRectangle 12, width: 120, height: 12),
    ]);
    let adapted = design.scale(&small());
    assert_eq!(
        offsets(&converted!(adapted, AlarmMask 1).object_refs),
        [(20, 40)]
    );
    assert_eq!(
        offsets(&converted!(adapted, WindowMask 2).object_refs),
        [(20, 40)]
    );
    for id in [10, 11, 12] {
        let rectangle = converted!(adapted, OutputRectangle id);
        assert_eq!((rectangle.width, rectangle.height), (50, 5));
    }
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn button_contents_fit_the_face_inside_a_fixed_border() {
    let design = on_mask([
        object!(Button 10, width: 100, height: 40, object_refs: children(&[(20, 46, 0)])),
        object!(OutputRectangle 20, width: 92, height: 32),
    ]);
    let adapted = design.scale(&small());
    let button = converted!(adapted, Button 10);
    assert_eq!((button.width, button.height), (41, 16));
    // The 92×32 face became 33×8.
    let label = converted!(adapted, OutputRectangle 20);
    assert_eq!((label.width, label.height), (33, 8));
    assert_eq!(offsets(&button.object_refs), [(16, 0)]);
    assert_eq!(
        change(&adapted, 20, "width").reason,
        "Scaled with the content area of its button"
    );
}

#[test]
fn borderless_buttons_get_a_border_on_older_terminals() {
    let mut button = object!(
        Button 10, width: 100, height: 40, object_refs: children(&[(20, 50, 20)])
    );
    if let Object::Button(button) = &mut button {
        button.options.no_border = true;
    }
    let design = on_mask([button, object!(OutputRectangle 20, width: 100, height: 40)]);
    let same = design.scale(&terminal(4, 480, (60, 60)));
    assert_eq!(same.pool, design.pool);
    assert_eq!(same.changes, []);

    // Nothing scales, but VT3 always draws the border.
    let adapted = design.scale(&terminal(3, 480, (60, 60)));
    let button = converted!(adapted, Button 10);
    assert_eq!((button.width, button.height), (100, 40));
    assert_eq!(offsets(&button.object_refs), [(46, 16)]);
    let label = converted!(adapted, OutputRectangle 20);
    assert_eq!((label.width, label.height), (92, 32));
}

#[test]
fn buttons_smaller_than_their_border_still_convert() {
    let design = on_mask([
        // 17×17 becomes 7×7, less than the border needs.
        object!(Button 10, width: 17, height: 17, object_refs: children(&[(20, 3, 0)])),
        object!(OutputRectangle 20, width: 9, height: 0),
        // The reference button has no face either: keep the outer factor.
        object!(Button 11, width: 8, height: 120, object_refs: children(&[(21, 24, 0)])),
        object!(OutputRectangle 21, width: 24, height: 112),
    ]);
    let adapted = design.scale(&small());
    let inside = |id| {
        let rectangle = converted!(adapted, OutputRectangle id);
        (rectangle.width, rectangle.height)
    };
    assert_eq!(inside(20), (1, 0));
    assert_eq!(
        offsets(&converted!(adapted, Button 10).object_refs),
        [(0, 0)]
    );
    // Height 120 becomes 50, so the face goes from 112 to 42.
    assert_eq!(inside(21), (10, 42));
    assert_eq!(
        offsets(&converted!(adapted, Button 11).object_refs),
        [(10, 0)]
    );
}

#[test]
fn one_pixel_borders_stay_inside_a_rounded_container() {
    let design = on_mask([
        object!(Container 10, width: 100, height: 100, object_refs: children(&[
            (11, 0, 99),
            (12, 99, 0),
            (12, 100, 0),
        ])),
        object!(OutputLine 11, width: 100, height: 1),
        object!(OutputLine 12, width: 1, height: 100),
    ]);
    let adapted = design.scale(&small());
    let container = converted!(adapted, Container 10);
    assert_eq!((container.width, container.height), (41, 41));
    // The last child is outside its container in the design as well.
    assert_eq!(offsets(&container.object_refs), [(0, 40), (40, 0), (41, 0)]);
}

#[test]
fn larger_terminals_scale_up() {
    let design = on_mask([
        object!(OutputRectangle 10, width: 33, height: 0, line_attributes: null_or(11)),
        object!(LineAttributes 11, line_width: 2),
        object!(InputBoolean 12, width: 25),
    ]);
    let adapted = design.scale(&terminal(4, 800, (60, 60)));
    assert_eq!(converted!(adapted, OutputRectangle 10).width, 55);
    assert_eq!(converted!(adapted, OutputRectangle 10).height, 0);
    assert_eq!(converted!(adapted, LineAttributes 11).line_width, 3);
    assert_eq!(converted!(adapted, InputBoolean 12).width, 41);
    assert_eq!(
        offsets(&converted!(adapted, DataMask 1).object_refs)[0],
        (166, -166)
    );
}

#[test]
fn values_that_do_not_fit_their_field_are_reported_and_kept() {
    let mut design = on_mask([
        object!(Container 10, width: 40_000, height: 10, object_refs: children(&[
            (11, 20_000, -20_000)
        ])),
        object!(OutputLine 11, width: 1, height: 1, line_attributes: null_or(12)),
        object!(LineAttributes 12, line_width: 200),
    ]);
    design.mask_size = 200;
    let adapted = design.scale(&terminal(4, 400, (60, 60)));
    let container = converted!(adapted, Container 10);
    assert_eq!((container.width, container.height), (40_000, 20));
    assert_eq!(offsets(&container.object_refs), [(20_000, -20_000)]);
    assert_eq!(converted!(adapted, LineAttributes 12).line_width, 200);
    let reported: Vec<_> = adapted
        .diagnostics
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.code, "TERMINAL_GEOMETRY_OUT_OF_RANGE");
            assert_eq!(diagnostic.severity, ValidationSeverity::Error);
            (
                diagnostic.objects[0].id,
                diagnostic.measurements["property"].as_str().unwrap(),
                diagnostic.measurements["value"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        reported,
        [
            (10, "width", 80_000),
            (10, "object_refs[0].offset.x", 40_000),
            (10, "object_refs[0].offset.y", -40_000),
            (12, "line_width", 400),
        ]
    );
}

fn every_type() -> Vec<ObjectType> {
    (0..=u8::MAX)
        .filter_map(|value| ObjectType::try_from(value).ok())
        .collect()
}

#[test]
fn a_terminal_like_the_reference_changes_nothing() {
    let types = every_type();
    assert_eq!(types.len(), 49);
    let mut objects = vec![object!(
        DataMask 1,
        object_refs: children(&[(100 + 3, -7, 13), (100 + 6, 5, 5), (100 + 23, 0, 0)])
    )];
    for (number, object_type) in types.into_iter().enumerate() {
        let mut object = crate::default_object(object_type);
        *object.mut_id() = id(100 + number as u16);
        objects.push(object);
    }
    let design = Design::new(objects);
    let adapted = design.scale(&terminal(4, 480, (60, 60)));
    assert_eq!(adapted.pool, design.pool);
    assert_eq!(adapted.changes, []);
    assert_eq!(adapted.diagnostics, []);
    // Every type also survives a conversion that does change things.
    design.scale(&terminal(2, 200, (120, 32)));
}
