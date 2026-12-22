//! Scaling of the properties of one object.

use super::{
    adaptation, fonts,
    form::{Form, Recorder},
    Axis, ObjectScale,
};
use crate::{
    graphic_rendering::raw_size,
    pool_validation::ValidationSeverity,
    terminal::report::{Exactness, ObjectIdentity, Ratio},
};
use ag_iso_stack::object_pool::{
    object::{FontAttributes, GraphicsContext, Object, ScaledGraphic},
    object_attributes::{FontSize, ObjectRef},
};

pub(super) const U16_RANGE: std::ops::RangeInclusive<i64> = 0..=u16::MAX as i64;
pub(super) const I16_RANGE: std::ops::RangeInclusive<i64> = i16::MIN as i64..=i16::MAX as i64;

/// The bits of a scale type that choose how the picture is scaled. The others
/// justify it.
const SCALE_MODE: u8 = 7;

/// Whether scaling can change a property of the object.
pub(super) fn has_geometry(object: &Object) -> bool {
    object.as_sized_object().is_some()
        || crate::operations::object_refs(object).is_some()
        || matches!(
            object,
            Object::GraphicsContext(_) | Object::FontAttributes(_) | Object::LineAttributes(_)
        )
}

/// Objects that only store a width: their height follows from it, so they
/// have to fit both scaled dimensions.
pub(super) fn keeps_proportions(object: &Object) -> bool {
    matches!(
        object,
        Object::InputBoolean(_) | Object::OutputMeter(_) | Object::PictureGraphic(_)
    )
}

/// `pictures` are the ones a Scaled Graphic can show.
pub(super) fn scale(
    object: &mut Object,
    scale: &ObjectScale<'_>,
    identity: &ObjectIdentity,
    pictures: &[&Object],
) -> Form {
    let mut out = Recorder::object(identity);
    // Positions depend on the reference dimensions, so look before resizing.
    let interior = scale.interior(object);
    let (own, reason) = (scale.own, scale.reason(scale.own));
    if let Object::ScaledGraphic(o) = object {
        o.scale_type = scale_type(&mut out, o, o.scale_type, pictures, scale);
    }
    if let Some((width, height)) = dimensions_mut(object) {
        size(&mut out, "width", width, own.x, reason);
        size(&mut out, "height", height, own.y, reason);
    }
    match object {
        Object::InputBoolean(o) => size(&mut out, "width", &mut o.width, own.min(), reason),
        Object::OutputMeter(o) => size(&mut out, "width", &mut o.width, own.min(), reason),
        // The VT scales the bitmap to this width; its data stays as it is.
        Object::PictureGraphic(o) => size(&mut out, "width", &mut o.width, own.min(), reason),
        Object::OutputArchedBarGraph(o) => size(
            &mut out,
            "bar_graph_width",
            &mut o.bar_graph_width,
            own.min(),
            reason,
        ),
        Object::OutputPolygon(o) => {
            for (index, point) in o.points.iter_mut().enumerate() {
                for (axis, name, value) in [(0, "x", &mut point.x), (1, "y", &mut point.y)] {
                    *value = out.number(
                        &format!("points[{index}].{name}"),
                        (*value).into(),
                        interior[axis].position((*value).into()),
                        U16_RANGE,
                        Exactness::Exact,
                        reason,
                    ) as u16;
                }
            }
        }
        Object::GraphicsContext(o) => graphics_context(&mut out, o, scale, interior),
        Object::FontAttributes(o) => font_attributes(&mut out, o, scale),
        Object::LineAttributes(o) => {
            o.line_width = out.number(
                "line_width",
                o.line_width.into(),
                scale.root().min().size(o.line_width.into()) as i64,
                0..=u8::MAX.into(),
                Exactness::Exact,
                scale.root_reason(),
            ) as u8;
        }
        _ => {}
    }
    if let Some(children) = children_mut(object) {
        let reason = scale.reason(super::Axes {
            x: interior[0].ratio,
            y: interior[1].ratio,
        });
        for (index, child) in children.iter_mut().enumerate() {
            let offset = &mut child.offset;
            for (axis, name, value) in [(0, "x", &mut offset.x), (1, "y", &mut offset.y)] {
                position(
                    &mut out,
                    &format!("object_refs[{index}].offset.{name}"),
                    value,
                    interior[axis],
                    reason,
                );
            }
        }
    }
    out.finish()
}

/// The scale type a Scaled Graphic needs in its scaled field. Without scaling
/// the picture keeps its own pixels, so a picture that fills the field in the
/// design would be cut off or leave a gap.
pub(super) fn scale_type(
    out: &mut Recorder,
    object: &ScaledGraphic,
    scale_type: u8,
    pictures: &[&Object],
    scale: &ObjectScale<'_>,
) -> u8 {
    if scale.own.is_one() || scale_type & SCALE_MODE != 0 || pictures.is_empty() {
        return scale_type;
    }
    let sizes: Option<Vec<_>> = pictures.iter().copied().map(raw_size).collect();
    let all = |fills: &dyn Fn(&(u32, u32)) -> bool| {
        sizes.as_ref().is_some_and(|sizes| sizes.iter().all(fills))
    };
    let mode = match (
        all(&|(width, _)| *width == u32::from(object.width)),
        all(&|(_, height)| *height == u32::from(object.height)),
    ) {
        // Keep the proportions, like a Picture Graphic.
        (true, true) => 4,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => {
            out.report(
                adaptation(
                    "TERMINAL_PRESENTATION_APPROXIMATED",
                    ValidationSeverity::Warning,
                    "The picture is drawn without scaling, so it keeps its size while its field \
                     is scaled",
                )
                .guidance("Choose a scale type for this Scaled Graphic in the reference design."),
            );
            return scale_type;
        }
    };
    out.number(
        "scale_type",
        scale_type.into(),
        (scale_type | mode).into(),
        0..=u8::MAX.into(),
        Exactness::Exact,
        "Scaling is turned on, so the picture still fills its field",
    ) as u8
}

fn graphics_context(
    out: &mut Recorder,
    object: &mut GraphicsContext,
    scale: &ObjectScale<'_>,
    cursor: [Axis; 2],
) {
    let own = scale.own;
    let reason = scale.reason(own);
    size(
        out,
        "viewport_width",
        &mut object.viewport_width,
        own.x,
        reason,
    );
    size(
        out,
        "viewport_height",
        &mut object.viewport_height,
        own.y,
        reason,
    );
    for (name, value, axis) in [
        ("viewport_x", &mut object.viewport_x, Axis::unbounded(own.x)),
        ("viewport_y", &mut object.viewport_y, Axis::unbounded(own.y)),
        (
            "graphics_cursor_x",
            &mut object.graphics_cursor_x,
            cursor[0],
        ),
        (
            "graphics_cursor_y",
            &mut object.graphics_cursor_y,
            cursor[1],
        ),
    ] {
        position(out, name, value, axis, reason);
    }
    size(out, "canvas_width", &mut object.canvas_width, own.x, reason);
    size(
        out,
        "canvas_height",
        &mut object.canvas_height,
        own.y,
        reason,
    );
}

fn font_attributes(out: &mut Recorder, object: &mut FontAttributes, scale: &ObjectScale<'_>) {
    let size = fonts::convert(out, object.font_size, scale);
    let was_proportional = matches!(object.font_size, FontSize::Proportional(_));
    object.font_size = size;
    if was_proportional
        && matches!(size, FontSize::NonProportional(_))
        && object.font_style.proportional
    {
        fonts::clear_proportional_style(out, scale);
        object.font_style.proportional = false;
    }
}

fn size(out: &mut Recorder, property: &str, value: &mut u16, ratio: Ratio, reason: &str) {
    *value = out.number(
        property,
        (*value).into(),
        ratio.size((*value).into()) as i64,
        U16_RANGE,
        Exactness::Exact,
        reason,
    ) as u16;
}

fn position(out: &mut Recorder, property: &str, value: &mut i16, axis: Axis, reason: &str) {
    *value = out.number(
        property,
        (*value).into(),
        axis.position((*value).into()),
        I16_RANGE,
        Exactness::Exact,
        reason,
    ) as i16;
}

/// Width and height of objects that store both.
fn dimensions_mut(object: &mut Object) -> Option<(&mut u16, &mut u16)> {
    macro_rules! dimensions {
        ($($variant:ident),+) => {
            match object {
                $(Object::$variant(o) => Some((&mut o.width, &mut o.height)),)+
                _ => None,
            }
        };
    }
    dimensions!(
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
    )
}

fn children_mut(object: &mut Object) -> Option<&mut Vec<ObjectRef>> {
    macro_rules! children {
        ($($variant:ident),+) => {
            match object {
                $(Object::$variant(o) => Some(&mut o.object_refs),)+
                _ => None,
            }
        };
    }
    children!(
        WorkingSet,
        DataMask,
        AlarmMask,
        WindowMask,
        Container,
        Key,
        Button,
        Animation,
        AuxiliaryFunctionType1,
        AuxiliaryInputType1,
        AuxiliaryFunctionType2,
        AuxiliaryInputType2
    )
}
