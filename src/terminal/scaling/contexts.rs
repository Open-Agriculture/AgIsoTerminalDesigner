//! Which coordinate systems each object is drawn in, and at which scale.

use super::{form::Form, macros, objects, Axes, Conversion, Kind, ObjectScale};
use ag_iso_stack::object_pool::{object::Object, NullableObjectId, ObjectId};
use std::collections::{HashMap, HashSet, VecDeque};

/// How an object uses another one it refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// Drawn inside the referring object, at the scale of its contents.
    Content,
    /// Font or Line Attributes, which use the coordinate system's own scale.
    Attribute,
    /// Shown somewhere the VT decides. Only determines the coordinate system
    /// of objects that are not placed anywhere else.
    Fallback(Kind),
    /// A fill pattern, painted at its own resolution.
    Pattern,
    /// A font that only supplies its colour.
    Colour,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Reference {
    pub(super) target: u16,
    pub(super) role: Role,
}

/// An object's scale within one coordinate system. It only ever moves down
/// this list, so solving terminates for cyclic references too.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scale {
    Exact(Axes),
    /// Drawn at several scales: use the coordinate system's.
    Base,
}

#[derive(Debug, Clone, Copy)]
struct Usage {
    scale: Scale,
    /// The first object found to draw this one; `None` for roots.
    user: Option<usize>,
}

/// The solved usages of every object, by index in the pool.
pub(super) struct Contexts {
    indices: HashMap<u16, usize>,
    usages: Vec<[Option<Usage>; 2]>,
    unplaced: Vec<usize>,
    /// Fonts that only supply their colour, so their size does not matter.
    colours: HashSet<usize>,
    /// The pictures each Scaled Graphic can show.
    pictures: HashMap<usize, Vec<usize>>,
    /// Fonts that a macro switches between fixed and proportional.
    switched_fonts: HashSet<usize>,
}

impl Contexts {
    pub(super) fn solve(conversion: &Conversion<'_>) -> Self {
        let links = Links::new(conversion);
        let mut solver = Solver {
            conversion,
            links: &links,
            usages: vec![[None; 2]; conversion.objects().len()],
            settled: vec![false; conversion.objects().len()],
            queue: VecDeque::new(),
        };
        for (index, object) in conversion.objects().iter().enumerate() {
            if let Some(kind) = root_kind(object) {
                let scale = Scale::Exact(conversion.roots[kind.index()]);
                solver.visit(index, kind, scale, None);
            }
        }
        solver.settle();
        // One coordinate system at a time, so that two guesses about the same
        // object cannot conflict.
        for kind in [Kind::Designator, Kind::Mask] {
            for fallback in links.fallbacks.iter().filter(|link| link.kind == kind) {
                let scale = Scale::Exact(conversion.roots[kind.index()]);
                solver.place(fallback.target, kind, scale, Some(fallback.owner));
            }
            solver.settle();
        }
        let unplaced = solver.assume_mask_for_unplaced();
        let attributes: HashSet<_> = links
            .drawn
            .iter()
            .flatten()
            .map(|(target, _)| *target)
            .collect();
        let colours = links.colours.difference(&attributes).copied().collect();
        Self {
            usages: solver.usages,
            unplaced,
            colours,
            pictures: links.pictures(conversion.objects()),
            switched_fonts: links.switched_fonts,
            indices: links.indices,
        }
    }

    pub(super) fn index_of(&self, id: u16) -> Option<usize> {
        self.indices.get(&id).copied()
    }

    /// Objects with geometry that nothing draws, in pool order.
    pub(super) fn unplaced(&self) -> &[usize] {
        &self.unplaced
    }

    /// Findings about a font are about the size of text. They do not matter
    /// when no text uses the font, and only its colour is shown.
    pub(super) fn drop_findings_about_unused_text(&self, index: usize, form: &mut Form) {
        if self.colours.contains(&index) {
            form.diagnostics.clear();
        }
    }

    /// Whether some macro makes a fixed font proportional, or the reverse.
    pub(super) fn switches_font_mode(&self, index: usize) -> bool {
        self.switched_fonts.contains(&index)
    }

    /// The pictures a Scaled Graphic can show, also through Object Pointers.
    pub(super) fn pictures<'a>(
        &self,
        conversion: &Conversion<'a>,
        index: usize,
    ) -> Vec<&'a Object> {
        let pictures = self.pictures.get(&index).into_iter().flatten();
        pictures
            .map(|picture| &conversion.design.pool.objects()[*picture])
            .collect()
    }

    pub(super) fn scales<'a>(
        &self,
        conversion: &'a Conversion<'a>,
        index: usize,
    ) -> [Option<ObjectScale<'a>>; 2] {
        Kind::ALL.map(|kind| {
            let usage = self.usages[index][kind.index()]?;
            Some(ObjectScale {
                conversion,
                kind,
                own: match usage.scale {
                    Scale::Exact(own) => own,
                    Scale::Base => conversion.roots[kind.index()],
                },
            })
        })
    }

    /// The object to name as the reason `index` is used in `kind`: the nearest
    /// named one that is not shared between coordinate systems itself.
    pub(super) fn representative_user(
        &self,
        conversion: &Conversion<'_>,
        index: usize,
        kind: Kind,
    ) -> Option<usize> {
        let user = |index: usize| self.usages[index][kind.index()]?.user;
        let exclusive = |index: &usize| self.usages[*index][kind.other().index()].is_none();
        let named = |index: &usize| {
            let id = conversion.objects()[*index].id().value();
            conversion.design.names.contains_key(&id)
        };
        // Users were visited before what they use, so this chain ends.
        let chain = || std::iter::successors(user(index), |index| user(*index));
        chain()
            .find(|index| exclusive(index) && named(index))
            .or_else(|| chain().find(exclusive))
            .or_else(|| user(index))
    }
}

/// The coordinate system an object establishes for its own children, wherever
/// the object itself is placed or pointed to.
fn root_kind(object: &Object) -> Option<Kind> {
    match object {
        Object::DataMask(_) | Object::AlarmMask(_) | Object::WindowMask(_) => Some(Kind::Mask),
        Object::Key(_)
        | Object::WorkingSet(_)
        | Object::AuxiliaryFunctionType1(_)
        | Object::AuxiliaryInputType1(_)
        | Object::AuxiliaryFunctionType2(_)
        | Object::AuxiliaryInputType2(_) => Some(Kind::Designator),
        _ => None,
    }
}

struct Fallback {
    owner: usize,
    target: usize,
    kind: Kind,
}

/// References by pool index. References to missing objects are dropped;
/// validation reports them.
struct Links {
    indices: HashMap<u16, usize>,
    /// Drawn objects per object; `true` marks an attribute reference.
    drawn: Vec<Vec<(usize, bool)>>,
    fallbacks: Vec<Fallback>,
    /// Patterns and pictures by the object that uses them at their own
    /// resolution.
    patterns: Vec<(usize, usize)>,
    /// Everything reached as a pattern, including through Object Pointers.
    unscaled: HashSet<usize>,
    colours: HashSet<usize>,
    switched_fonts: HashSet<usize>,
}

impl Links {
    fn new(conversion: &Conversion<'_>) -> Self {
        let objects = conversion.objects();
        let mut indices = HashMap::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            // Like `ObjectPool::object_by_id`, the first of duplicate IDs wins.
            indices.entry(object.id().value()).or_insert(index);
        }
        let mut links = Self {
            indices,
            drawn: vec![Vec::new(); objects.len()],
            fallbacks: Vec::new(),
            patterns: Vec::new(),
            unscaled: HashSet::new(),
            colours: HashSet::new(),
            switched_fonts: HashSet::new(),
        };
        for (index, object) in objects.iter().enumerate() {
            for reference in references(object) {
                links.add(index, reference);
            }
            if let Object::ObjectPointer(pointer) = object {
                let allowed = conversion
                    .design
                    .allowed_references
                    .get(&pointer.id.value());
                for target in allowed.into_iter().flatten() {
                    links.add(
                        index,
                        Reference {
                            target: *target,
                            role: Role::Content,
                        },
                    );
                }
            }
            if let Object::Macro(object) = object {
                for (owner, reference) in
                    macros::references(&object.commands, conversion.design.pool)
                {
                    if let Some(owner) = links.indices.get(&owner).copied() {
                        links.add(owner, reference);
                    }
                }
                for font in macros::switched_fonts(&object.commands, conversion.design.pool) {
                    links.switched_fonts.extend(links.indices.get(&font));
                }
            }
        }
        let starts = links.patterns.iter().map(|(_, target)| *target).collect();
        links.unscaled = links.through_pointers(objects, starts);
        links
    }

    /// `starts` and everything Object Pointers among them can show.
    fn through_pointers(&self, objects: &[Object], starts: Vec<usize>) -> HashSet<usize> {
        let mut reached: HashSet<_> = starts.iter().copied().collect();
        let mut work = starts;
        while let Some(index) = work.pop() {
            if matches!(objects[index], Object::ObjectPointer(_)) {
                for (target, _) in &self.drawn[index] {
                    if reached.insert(*target) {
                        work.push(*target);
                    }
                }
            }
        }
        reached
    }

    fn pictures(&self, objects: &[Object]) -> HashMap<usize, Vec<usize>> {
        let mut starts: HashMap<usize, Vec<usize>> = HashMap::new();
        for (owner, target) in &self.patterns {
            if matches!(objects[*owner], Object::ScaledGraphic(_)) {
                starts.entry(*owner).or_default().push(*target);
            }
        }
        starts
            .into_iter()
            .map(|(owner, starts)| {
                let mut pictures: Vec<_> = self
                    .through_pointers(objects, starts)
                    .into_iter()
                    .filter(|index| !matches!(objects[*index], Object::ObjectPointer(_)))
                    .collect();
                pictures.sort_unstable();
                (owner, pictures)
            })
            .collect()
    }

    fn add(&mut self, owner: usize, reference: Reference) {
        let Some(target) = self.indices.get(&reference.target).copied() else {
            return;
        };
        match reference.role {
            Role::Content => self.drawn[owner].push((target, false)),
            Role::Attribute => self.drawn[owner].push((target, true)),
            Role::Fallback(kind) => self.fallbacks.push(Fallback {
                owner,
                target,
                kind,
            }),
            Role::Pattern => self.patterns.push((owner, target)),
            Role::Colour => {
                self.colours.insert(target);
                self.fallbacks.push(Fallback {
                    owner,
                    target,
                    kind: Kind::Mask,
                });
            }
        }
    }
}

/// The objects an object draws. Key lists have no geometry and an Auxiliary
/// Control Designator shows an object that has its own coordinate system, so
/// neither appears here.
fn references(object: &Object) -> Vec<Reference> {
    let mut references = Vec::new();
    let mut add = |role: Role, target: NullableObjectId| {
        if let Some(target) = target.0 {
            references.push(Reference {
                target: target.value(),
                role,
            });
        }
    };
    for child in crate::operations::object_refs(object).unwrap_or_default() {
        add(Role::Content, child.id.into());
    }
    match object {
        Object::InputList(o) => o.list_items.iter().for_each(|id| add(Role::Content, *id)),
        Object::OutputList(o) => o.list_items.iter().for_each(|id| add(Role::Content, *id)),
        Object::ObjectPointer(o) => add(Role::Content, o.value),
        Object::ExternalObjectPointer(o) => add(Role::Content, o.default_object_id),
        Object::ScaledGraphic(o) => add(Role::Pattern, o.value),
        Object::GraphicsContext(o) => {
            add(Role::Attribute, o.font_attributes_object);
            add(Role::Attribute, o.line_attributes_object);
        }
        // Only the colour of this font is used, so its size follows whatever
        // else uses the font.
        Object::InputBoolean(o) => add(Role::Colour, o.foreground_colour),
        Object::InputString(o) => add(Role::Attribute, o.font_attributes),
        Object::InputNumber(o) => add(Role::Attribute, o.font_attributes),
        Object::OutputString(o) => add(Role::Attribute, o.font_attributes),
        Object::OutputNumber(o) => add(Role::Attribute, o.font_attributes),
        Object::OutputLine(o) => add(Role::Attribute, o.line_attributes),
        Object::OutputRectangle(o) => add(Role::Attribute, o.line_attributes),
        Object::OutputEllipse(o) => add(Role::Attribute, o.line_attributes),
        Object::OutputPolygon(o) => add(Role::Attribute, o.line_attributes),
        Object::FillAttributes(o) => add(Role::Pattern, o.fill_pattern),
        Object::WindowMask(o) => {
            o.objects.iter().for_each(|id| add(Role::Content, *id));
            for id in [o.window_title, o.window_icon, o.name.into()] {
                add(Role::Fallback(Kind::Designator), id);
            }
        }
        Object::KeyGroup(o) => {
            for id in [o.key_group_icon, o.name.into()] {
                add(Role::Fallback(Kind::Designator), id);
            }
        }
        Object::ObjectLabelReferenceList(o) => {
            for label in &o.object_labels {
                add(
                    Role::Fallback(Kind::Designator),
                    label.graphic_representation,
                );
            }
        }
        Object::ExternalObjectDefinition(o) => {
            for id in &o.objects {
                add(Role::Fallback(Kind::Mask), *id);
            }
        }
        _ => {}
    }
    references
}

struct Solver<'a> {
    conversion: &'a Conversion<'a>,
    links: &'a Links,
    usages: Vec<[Option<Usage>; 2]>,
    /// Objects placed by stronger references than the current ones.
    settled: Vec<bool>,
    queue: VecDeque<(usize, Kind)>,
}

impl Solver<'_> {
    /// Use an object from another one. Roots and settled objects keep the
    /// coordinate systems they have.
    fn place(&mut self, index: usize, kind: Kind, scale: Scale, user: Option<usize>) {
        if !self.settled[index] && root_kind(&self.conversion.objects()[index]).is_none() {
            self.visit(index, kind, scale, user);
        }
    }

    fn visit(&mut self, index: usize, kind: Kind, scale: Scale, user: Option<usize>) {
        let usage = &mut self.usages[index][kind.index()];
        *usage = Some(match *usage {
            None => Usage { scale, user },
            Some(known) if known.scale == Scale::Base || known.scale == scale => return,
            Some(known) => Usage {
                scale: Scale::Base,
                user: known.user,
            },
        });
        self.queue.push_back((index, kind));
    }

    /// Pass usages on until nothing changes, then settle the placed objects.
    fn settle(&mut self) {
        self.propagate();
        for (settled, usages) in self.settled.iter_mut().zip(&self.usages) {
            *settled = usages.iter().any(Option::is_some);
        }
    }

    fn propagate(&mut self) {
        let links = self.links;
        while let Some((index, kind)) = self.queue.pop_front() {
            let Some(usage) = self.usages[index][kind.index()] else {
                continue;
            };
            let object = &self.conversion.objects()[index];
            let content = match usage.scale {
                Scale::Exact(own) => Scale::Exact(self.conversion.content_scale(object, own)),
                Scale::Base => Scale::Base,
            };
            for (target, attribute) in &links.drawn[index] {
                let scale = if *attribute { Scale::Base } else { content };
                self.place(*target, kind, scale, Some(index));
            }
        }
    }

    /// Treat everything nothing draws as mask content, starting from objects
    /// that nothing refers to. Returns the ones with geometry.
    fn assume_mask_for_unplaced(&mut self) -> Vec<usize> {
        let links = self.links;
        let objects = self.conversion.objects();
        let scale = Scale::Exact(self.conversion.roots[Kind::Mask.index()]);
        let unused: Vec<_> = (0..objects.len())
            .filter(|index| !self.settled[*index] && !links.unscaled.contains(index))
            .collect();
        let referenced: HashSet<_> = unused
            .iter()
            .flat_map(|index| links.drawn[*index].iter().map(|(target, _)| *target))
            .collect();
        for index in &unused {
            if !referenced.contains(index) {
                self.place(*index, Kind::Mask, scale, None);
            }
        }
        self.propagate();
        // What is left only refers to itself, directly or in a cycle.
        for index in &unused {
            if self.usages[*index][Kind::Mask.index()].is_none() {
                self.place(*index, Kind::Mask, scale, None);
                self.propagate();
            }
        }
        (0..objects.len())
            .filter(|index| {
                !self.settled[*index]
                    && self.usages[*index][Kind::Mask.index()].is_some()
                    && objects::has_geometry(&objects[*index])
            })
            .collect()
    }
}

/// An object ID from macro operands; 65535 is NULL.
pub(super) fn reference(target: u16, role: Role) -> Option<Reference> {
    ObjectId::new(target)
        .is_ok()
        .then_some(Reference { target, role })
}
