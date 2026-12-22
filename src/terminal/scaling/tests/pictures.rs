//! Pictures shown by Scaled Graphics.

use super::*;

/// A square picture with a stripe over the left quarter.
fn striped(id: u16, side: u16) -> Object {
    let quarter = usize::from(side / 32);
    let row = [vec![0xFF; quarter], vec![0; 3 * quarter]];
    object!(PictureGraphic id, width: side, actual_width: side, actual_height: side,
        data: row.concat().repeat(side.into()))
}

/// A 480 pixel VT6 design with a 96×96 Scaled Graphic on its mask.
fn graphic(scale_type: u8, value: u16, pictures: Vec<Object>) -> Design {
    let mut objects = vec![
        object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
        object!(ScaledGraphic 10, width: 96, height: 96, scale_type: scale_type,
            value: null_or(value)),
    ];
    objects.extend(pictures);
    let mut design = Design::new(objects);
    design.version = VtVersion::Version6;
    design
}

fn half() -> TerminalProfile {
    terminal(6, 240, (60, 60))
}

/// Whether `striped` fills this square object: its stripe covers a quarter,
/// give or take the blended edge.
fn filled(pool: &ObjectPool, id_: u16, side: u16) -> bool {
    let object = pool.object_by_id(id(id_)).unwrap();
    let version = VtVersion::Version6;
    let pixels = crate::graphics_context_raster::rasterize(
        pool,
        object,
        side,
        side,
        version,
        (60, 60),
        1 << 20,
    )
    .unwrap()
    .pixels;
    let stripe = pixels.iter().filter(|pixel| **pixel == pixels[0]).count();
    (24..=26).contains(&(stripe * 100 / pixels.len()))
}

#[test]
fn an_unscaled_picture_that_fills_its_field_keeps_filling_it() {
    // Centred both ways, which has to stay.
    let justified = 0b0010_1000;
    let design = graphic(justified, 20, vec![striped(20, 96)]);
    assert!(filled(&design.pool, 10, 96));
    let adapted = design.scale(&half());
    let scaled = converted!(adapted, ScaledGraphic 10);
    assert_eq!((scaled.width, scaled.height), (48, 48));
    assert_eq!(scaled.scale_type, justified | 4);
    assert_eq!(change(&adapted, 10, "scale_type").adapted, 44);
    assert_eq!(adapted.diagnostics, []);
    assert!(filled(&adapted.pool, 10, 48));
    // The picture itself is untouched.
    assert_eq!(converted!(adapted, PictureGraphic 20).width, 96);

    let same = design.scale(&terminal(6, 480, (60, 60)));
    assert_eq!(same.changes, []);
}

#[test]
fn an_unscaled_picture_that_fills_one_side_follows_that_side() {
    for (width, height, mode) in [(96, 50, 1), (50, 96, 2)] {
        let picture = object!(PictureGraphic 20, width: width, actual_width: width,
            actual_height: height);
        let adapted = graphic(0, 20, vec![picture]).scale(&half());
        assert_eq!(converted!(adapted, ScaledGraphic 10).scale_type, mode);
        assert_eq!(adapted.diagnostics, []);
    }
}

#[test]
fn an_unscaled_picture_of_another_size_is_reported() {
    let warning = [("TERMINAL_PRESENTATION_APPROXIMATED", vec![10])];
    let picture = |id, side| {
        object!(PictureGraphic id, width: side, actual_width: side,
        actual_height: side)
    };
    let adapted = graphic(0, 20, vec![picture(20, 50)]).scale(&half());
    assert_eq!(converted!(adapted, ScaledGraphic 10).scale_type, 0);
    assert_eq!(codes(&adapted), warning);
    // Every picture a pointer or macro can show has to fit.
    let pointer = object!(ObjectPointer 30, value: null_or(20));
    let mut design = graphic(0, 30, vec![picture(20, 96), picture(21, 50), pointer]);
    design.allowed.insert(30, vec![20]);
    assert_eq!(design.scale(&half()).diagnostics.len(), 1, "21 is unplaced");
    design.allowed.insert(30, vec![20, 21]);
    assert_eq!(codes(&design.scale(&half())), warning);
    // Other scale types already follow the field.
    let adapted = graphic(3, 20, vec![picture(20, 50)]).scale(&half());
    assert_eq!(converted!(adapted, ScaledGraphic 10).scale_type, 3);
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn graphic_data_is_measured_from_its_file() {
    let mut data = Vec::new();
    image::DynamicImage::new_rgb8(96, 96)
        .write_to(
            &mut std::io::Cursor::new(&mut data),
            image::ImageFormat::Png,
        )
        .unwrap();
    let adapted = graphic(0, 20, vec![object!(GraphicData 20, data: data)]).scale(&half());
    assert_eq!(converted!(adapted, ScaledGraphic 10).scale_type, 4);
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn a_macro_that_turns_scaling_off_keeps_the_picture_whole() {
    // Change Attribute 3, the scale type, to 0 with bottom justification.
    let commands = vec![0xAF, 10, 0, 3, 0x40, 0, 0, 0];
    let design = graphic(
        4,
        20,
        vec![striped(20, 96), object!(Macro 50, commands: commands)],
    );
    let adapted = design.scale(&half());
    assert_eq!(converted!(adapted, Macro 50).commands[4], 0x44);
    assert_eq!(adapted.diagnostics, []);
}

#[test]
fn scaled_graphics_share_a_picture_between_masks_and_keys() {
    let design = |value, on_mask| {
        let mut objects = vec![
            object!(DataMask 1, object_refs: children(&[(on_mask, 0, 0)])),
            object!(Key 2, object_refs: children(&[(11, 0, 0)])),
            object!(ScaledGraphic 10, width: 96, height: 96, scale_type: 4, value: null_or(value)),
            object!(ScaledGraphic 11, width: 48, height: 48, scale_type: 4, value: null_or(value)),
            striped(20, 96),
        ];
        if value == 30 {
            objects.push(object!(ObjectPointer 30, value: null_or(20)));
        }
        let mut design = Design::new(objects);
        design.version = VtVersion::Version6;
        design
    };
    let large = terminal(6, 960, (60, 60));
    for value in [20, 30] {
        let adapted = design(value, 10).scale(&large);
        assert_eq!(adapted.diagnostics, [], "through {value}");
        assert_eq!(converted!(adapted, ScaledGraphic 10).width, 192);
        assert_eq!(converted!(adapted, ScaledGraphic 11).width, 48);
        assert_eq!(converted!(adapted, PictureGraphic 20).width, 96);
        assert!(filled(&adapted.pool, 10, 192));
        assert!(filled(&adapted.pool, 11, 48));
    }
    // Placed directly, the picture's own width counts.
    let adapted = design(20, 20).scale(&large);
    assert!(!blocked(&adapted));
    assert_eq!(converted!(adapted, PictureGraphic 20).width, 192);
}

#[test]
fn a_picture_placed_on_a_mask_and_in_a_key_still_conflicts() {
    let design = Design::new([
        object!(DataMask 1, object_refs: children(&[(20, 0, 0)])),
        object!(Key 2, object_refs: children(&[(20, 0, 0)])),
        striped(20, 96),
    ]);
    let adapted = design.scale(&half());
    assert_conflict(only(&adapted), &[20, 1, 2]);
}
