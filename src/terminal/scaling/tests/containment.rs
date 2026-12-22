//! Scaled children stay inside their scaled parents.

use super::*;
use crate::layout_containment::all_overflows;

/// Numbers that look random and are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    /// From `low` up to and including `high`.
    fn within(&mut self, low: u16, high: u16) -> u16 {
        low + (self.next() % (u64::from(high - low) + 1)) as u16
    }

    /// Position and length of a span inside `length`; zero lengths and spans
    /// that touch either end are common.
    fn span(&mut self, length: u16) -> (i16, u16) {
        let size = match self.within(0, 5) {
            0 => 0,
            1 => length.min(1),
            2 => length,
            _ => self.within(0, length),
        };
        let room = length - size;
        let start = match self.within(0, 3) {
            0 => room,
            1 => 0,
            _ => self.within(0, room),
        };
        (start as i16, size)
    }
}

struct Layout {
    numbers: Numbers,
    objects: Vec<Object>,
}

impl Layout {
    /// Fill an area of a parent with objects and return the references.
    fn fill(&mut self, area: (u16, u16), depth: u8) -> Vec<ObjectRef> {
        (0..self.numbers.within(1, 4))
            .map(|_| {
                let (x, width) = self.numbers.span(area.0);
                let (y, height) = self.numbers.span(area.1);
                let content = self.numbers.within(0, 4);
                let nested = match content {
                    0 if depth > 0 => self.fill((width, height), depth - 1),
                    // Leave the smallest terminal more than the border.
                    1 if depth > 0 && width >= 100 && height >= 100 => {
                        self.fill((width - 8, height - 8), depth - 1)
                    }
                    _ => Vec::new(),
                };
                let id = 10 + self.objects.len() as u16;
                self.objects.push(match content {
                    0 => object!(Container id, width: width, height: height, object_refs: nested),
                    1 if width >= 100 && height >= 100 => {
                        object!(Button id, width: width, height: height, object_refs: nested)
                    }
                    2 => object!(InputBoolean id, width: width.min(height)),
                    3 => object!(OutputLine id, width: width, height: height),
                    _ => object!(OutputString id, width: width, height: height),
                });
                children(&[(id, x, y)])[0]
            })
            .collect()
    }
}

#[test]
fn children_inside_their_parents_stay_inside() {
    let mut numbers = Numbers(37);
    let mut changed = 0;
    for round in 0..400 {
        let mask_size = numbers.within(200, 1000);
        let designator = (numbers.within(60, 200), numbers.within(32, 200));
        let mut layout = Layout {
            numbers: Numbers(round),
            objects: Vec::new(),
        };
        let on_mask = layout.fill((mask_size, mask_size), 3);
        let in_key = layout.fill(designator, 1);
        let mut objects = layout.objects;
        objects.push(object!(DataMask 1, object_refs: on_mask));
        objects.push(object!(Key 2, object_refs: in_key));
        let mut design = Design::new(objects);
        design.mask_size = mask_size;
        design.designator = designator;
        assert_eq!(
            all_overflows(&design.pool, mask_size, designator, design.version),
            [],
            "the design of round {round}"
        );

        let profile = terminal(
            numbers.within(2, 6) as u8,
            // At least a tenth, so that buttons keep a face.
            numbers.within(mask_size.div_ceil(5).max(100), 1200),
            (numbers.within(30, 240), numbers.within(16, 240)),
        );
        let adapted = design.scale(&profile);
        assert_eq!(
            all_overflows(
                &adapted.pool,
                profile.mask_size,
                profile.designator(),
                profile.vt_version()
            ),
            [],
            "round {round}: {mask_size} and {designator:?} to {profile:?}"
        );
        assert_eq!(adapted.diagnostics, [], "round {round}");
        changed += adapted.changes.len();
    }
    assert!(changed > 1000);
}
