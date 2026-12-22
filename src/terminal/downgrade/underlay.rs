//! The colour behind a part of an object, when it can be proven.
//!
//! VT2 and VT3 cannot show transparent buttons, and moving a text box uncovers
//! a strip of what lies behind it. Both are only equivalent when the area
//! behind is one known colour in every placement. Every doubt counts as
//! unknown: Macros that change the colour, or resize or shift objects, anything
//! painted earlier that overlaps the area, and areas outside the owner.

use crate::{
    layout_containment::{bounds_for_object_with_soft_key_size, content_bounds, Bounds},
    object_properties::PropertyKey,
    preview_commands::attribute_key,
    terminal::{text_fit::pool_view::PoolView, ReferenceDesign, TerminalProfile},
};
use ag_iso_stack::object_pool::{
    object::Object, object_attributes::ObjectRef, vt_version::VtVersion, NullableObjectId,
};
use std::collections::{BTreeMap, HashSet};

/// The colour behind each requested area, for every object where it is the
/// same single colour in all placements. Areas are relative to the object's
/// origin.
pub(super) fn uniform_colours(
    view: &PoolView<'_>,
    design: &ReferenceDesign<'_>,
    profile: &TerminalProfile,
    areas: &BTreeMap<u16, Bounds>,
) -> BTreeMap<u16, u8> {
    if areas.is_empty() {
        return BTreeMap::new();
    }
    let mut walk = Walk {
        view,
        design,
        designator: profile.designator(),
        version: profile.vt_version(),
        areas,
        colours: BTreeMap::new(),
        ancestors: HashSet::new(),
    };
    for object in view.pool.objects() {
        let size = match object {
            // Window Masks need VT4; their size depends on the terminal.
            Object::DataMask(_) | Object::AlarmMask(_) => (profile.mask_size, profile.mask_size),
            Object::Key(_) => profile.designator(),
            object if is_designator(object) => profile.designator(),
            _ => continue,
        };
        walk.root(object, size);
    }
    walk.colours
        .into_iter()
        .filter_map(|(id, colour)| Some((id, colour?)))
        .collect()
}

/// The first Macro that can give the object a background other than `colour`.
pub(super) fn recolouring_macro(view: &PoolView<'_>, object: &Object, colour: u8) -> Option<u16> {
    let id = object.id().value();
    let commands = view.commands_on(id, 0xA7).filter(|c| c.bytes[3] != colour);
    let attributes = view.commands_on(id, 0xAF).filter(|command| {
        match attribute_key(object.object_type(), command.bytes[3]) {
            Some(PropertyKey::BackgroundColour) => command.bytes[4] != colour,
            Some(_) => false,
            // An attribute the editor does not know could be the colour.
            None => true,
        }
    });
    commands.chain(attributes).next().map(|c| c.macro_id)
}

/// Whether the object's background colour is `colour` whenever a Macro sets it.
fn keeps_background(view: &PoolView<'_>, object: &Object, colour: u8) -> bool {
    recolouring_macro(view, object, colour).is_none()
}

/// The first Macro that can change the object's size.
pub(super) fn resizing_macro(view: &PoolView<'_>, object: &Object) -> Option<u16> {
    let id = object.id().value();
    let commands = [0xA6, 0xA9, 0xB6, 0xB7]
        .into_iter()
        .flat_map(|code| view.commands_on(id, code));
    let attributes = view.commands_on(id, 0xAF).filter(|command| {
        matches!(
            attribute_key(object.object_type(), command.bytes[3]),
            None | Some(
                PropertyKey::Width
                    | PropertyKey::Height
                    | PropertyKey::ViewportWidth
                    | PropertyKey::ViewportHeight
            )
        )
    });
    commands.chain(attributes).next().map(|c| c.macro_id)
}

/// Whether a Macro can change the object's size.
fn may_resize(view: &PoolView<'_>, id: u16) -> bool {
    view.get(id)
        .is_none_or(|object| resizing_macro(view, object).is_some())
}

fn is_designator(object: &Object) -> bool {
    matches!(
        object,
        Object::WorkingSet(_)
            | Object::AuxiliaryFunctionType1(_)
            | Object::AuxiliaryInputType1(_)
            | Object::AuxiliaryFunctionType2(_)
            | Object::AuxiliaryInputType2(_)
    )
}

fn background(object: &Object) -> Option<u8> {
    Some(match object {
        Object::DataMask(o) => o.background_colour,
        Object::AlarmMask(o) => o.background_colour,
        Object::Key(o) => o.background_colour,
        Object::Button(o) => o.background_colour,
        Object::WorkingSet(o) => o.background_colour,
        Object::AuxiliaryFunctionType1(o) => o.background_colour,
        Object::AuxiliaryInputType1(o) => o.background_colour,
        Object::AuxiliaryFunctionType2(o) => o.background_colour,
        Object::AuxiliaryInputType2(o) => o.background_colour,
        _ => return None,
    })
}

/// A background painted over its whole area, and what was painted on it since.
struct Surface {
    /// `None` when a Macro can change the colour.
    colour: Option<u8>,
    painted: Vec<Bounds>,
}

/// Where an object is placed.
#[derive(Clone, Copy)]
struct Place {
    x: i32,
    y: i32,
    /// The part of the surface that every owner in between leaves visible.
    visible: Bounds,
    /// Whether no Macro moves or resizes an owner on the surface.
    fixed: bool,
}

struct Walk<'a> {
    view: &'a PoolView<'a>,
    design: &'a ReferenceDesign<'a>,
    designator: (u16, u16),
    version: VtVersion,
    areas: &'a BTreeMap<u16, Bounds>,
    /// The colour found so far; `None` once a placement disagrees.
    colours: BTreeMap<u16, Option<u8>>,
    ancestors: HashSet<u16>,
}

impl Walk<'_> {
    fn surface(&self, object: &Object) -> Surface {
        Surface {
            colour: background(object)
                .filter(|colour| keeps_background(self.view, object, *colour)),
            painted: Vec::new(),
        }
    }

    fn root(&mut self, object: &Object, (width, height): (u16, u16)) {
        let place = Place {
            x: 0,
            y: 0,
            visible: Bounds {
                x: 0,
                y: 0,
                width: width.into(),
                height: height.into(),
            },
            fixed: true,
        };
        let mut surface = self.surface(object);
        self.children(object, place, &mut surface);
    }

    fn children(&mut self, owner: &Object, place: Place, surface: &mut Surface) {
        let owner_id = owner.id().value();
        for ObjectRef { id, offset } in crate::operations::object_refs(owner).unwrap_or_default() {
            let id = id.value();
            // Macros can place the child elsewhere: at a given position, or
            // relative to wherever it is by then.
            let mut positions = vec![(offset.x, offset.y)];
            let mut fixed = place.fixed;
            for command in self.view.moves_of(id).filter(|c| c.u16_at(1) == owner_id) {
                match command.bytes[0] {
                    0xB4 => positions.push((command.u16_at(5) as i16, command.u16_at(7) as i16)),
                    _ => fixed = false,
                }
            }
            let places = positions.into_iter().map(|(x, y)| {
                let place = Place {
                    x: place.x + i32::from(x),
                    y: place.y + i32::from(y),
                    fixed,
                    ..place
                };
                (id, place)
            });
            self.alternatives(places, surface);
        }
    }

    fn object(&mut self, id: u16, place: Place, surface: &mut Surface) {
        let Some(object) = self.view.get(id) else {
            return;
        };
        self.answer(id, place, surface);
        // An object that contains itself is a validation error.
        if !self.ancestors.insert(id) {
            return;
        }
        let bounds = self.bounds(object, place);
        let resizes = may_resize(self.view, id);
        match object {
            Object::ObjectPointer(pointer) => {
                let targets = self.pointer_targets(id, pointer.value);
                if targets.is_empty() {
                    // The ECU can show anything here.
                    surface.painted.push(everything());
                }
                self.alternatives(targets.into_iter().map(|id| (id, place)), surface);
            }
            Object::Container(_) => {
                let place = Place {
                    visible: intersection(place.visible, bounds),
                    fixed: place.fixed && !resizes,
                    ..place
                };
                self.children(object, place, surface);
            }
            Object::Button(button) => {
                let face = content_bounds(object, bounds, self.version);
                let inside = Place {
                    x: face.x,
                    y: face.y,
                    visible: face,
                    fixed: !resizes,
                };
                if button.options.transparent_background {
                    let inside = Place {
                        visible: intersection(place.visible, face),
                        fixed: place.fixed && !resizes,
                        ..inside
                    };
                    self.children(object, inside, surface);
                } else {
                    // The button covers what is behind it, wherever it is.
                    let mut own_surface = self.surface(object);
                    self.children(object, inside, &mut own_surface);
                }
                surface.paint(bounds, place.fixed && !resizes);
            }
            Object::InputList(_) | Object::OutputList(_) => {
                let place = Place {
                    visible: intersection(place.visible, bounds),
                    fixed: place.fixed && !resizes,
                    ..place
                };
                let items = self.list_items(id, object);
                self.alternatives(items.into_iter().map(|id| (id, place)), surface);
                surface.paint(bounds, place.fixed);
            }
            // Designators inside a mask have a background of their own and
            // are walked as roots.
            _ => surface.paint(bounds, place.fixed && !resizes),
        }
        self.ancestors.remove(&id);
    }

    /// Objects and places of which one is shown at a time do not lie behind
    /// each other, but any of them can lie behind what follows.
    fn alternatives(&mut self, objects: impl Iterator<Item = (u16, Place)>, surface: &mut Surface) {
        let before = surface.painted.len();
        let mut painted = Vec::new();
        for (id, place) in objects {
            self.object(id, place, surface);
            painted.extend(surface.painted.drain(before..));
        }
        surface.painted.extend(painted);
    }

    fn pointer_targets(&self, id: u16, value: NullableObjectId) -> Vec<u16> {
        let allowed = self.design.allowed_references.get(&id);
        let from_macros = self
            .view
            .commands_on(id, 0xA8)
            .map(|command| command.u16_at(4))
            .filter(|id| *id != u16::MAX);
        value
            .0
            .map(|id| id.value())
            .into_iter()
            .chain(allowed.into_iter().flatten().copied())
            .chain(from_macros)
            .collect()
    }

    fn list_items(&self, id: u16, list: &Object) -> Vec<u16> {
        let items = match list {
            Object::InputList(list) => &list.list_items,
            Object::OutputList(list) => &list.list_items,
            _ => return Vec::new(),
        };
        let from_macros = self
            .view
            .commands_on(id, 0xB1)
            .map(|command| command.u16_at(4))
            .filter(|id| *id != u16::MAX);
        items
            .iter()
            .filter_map(|item| item.0.map(|id| id.value()))
            .chain(from_macros)
            .collect()
    }

    fn bounds(&self, object: &Object, place: Place) -> Bounds {
        Bounds {
            x: place.x,
            y: place.y,
            ..bounds_for_object_with_soft_key_size(self.view.pool, object, Some(self.designator))
        }
    }

    /// Combine the colour behind the requested area with earlier placements.
    fn answer(&mut self, id: u16, place: Place, surface: &Surface) {
        let Some(area) = self.areas.get(&id) else {
            return;
        };
        let area = Bounds {
            x: place.x + area.x,
            y: place.y + area.y,
            ..*area
        };
        let clear = place.fixed
            && contains(place.visible, area)
            && !surface.painted.iter().any(|other| overlaps(*other, area));
        let colour = surface.colour.filter(|_| clear);
        self.colours
            .entry(id)
            .and_modify(|known| {
                if *known != colour {
                    *known = None;
                }
            })
            .or_insert(colour);
    }
}

impl Surface {
    /// Remember a painted object. One that Macros move or resize can end up
    /// anywhere on the surface.
    fn paint(&mut self, bounds: Bounds, fixed: bool) {
        self.painted.push(if fixed { bounds } else { everything() });
    }
}

/// Larger than any surface, and far from overflowing when added to.
fn everything() -> Bounds {
    Bounds {
        x: -(1 << 24),
        y: -(1 << 24),
        width: 1 << 25,
        height: 1 << 25,
    }
}

fn intersection(a: Bounds, b: Bounds) -> Bounds {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Bounds {
        x,
        y,
        width: ((a.x + a.width).min(b.x + b.width) - x).max(0),
        height: ((a.y + a.height).min(b.y + b.height) - y).max(0),
    }
}

fn contains(outer: Bounds, inner: Bounds) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

fn overlaps(a: Bounds, b: Bounds) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}
