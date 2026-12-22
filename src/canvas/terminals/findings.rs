//! Which placed objects the findings of a terminal report are about.

use super::super::geometry::{self, SceneItem};
use crate::{
    terminal::{DesignStage, DiagnosticCategory, TerminalDiagnostic},
    ValidationSeverity,
};
use ag_iso_stack::object_pool::{object::Object, ObjectId, ObjectPool};
use egui::{Pos2, Rect};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The errors and warnings about one placed object.
#[derive(Debug)]
pub(super) struct Highlight<'a> {
    /// Index of the placement in the scene.
    pub item: usize,
    /// The object to select: the one its first finding is about, or the
    /// placed object when the finding is about something it uses.
    pub object_id: u16,
    /// Most severe first.
    pub findings: Vec<&'a TerminalDiagnostic>,
}

impl Highlight<'_> {
    pub fn is_error(&self) -> bool {
        self.findings
            .iter()
            .any(|finding| finding.severity == ValidationSeverity::Error)
    }
}

/// The errors and warnings of `stage` that concern something in `items`, in
/// paint order. A finding naming an object and its parent marks the object
/// below that parent only. A finding about a font, another attribute object, a variable, a list
/// item or a macro marks the placed objects that use it. A layout finding
/// marks only the placements that stick out of the named parent.
pub(super) fn highlights<'a>(
    items: &[SceneItem],
    pool: &ObjectPool,
    diagnostics: &'a [TerminalDiagnostic],
    stage: DesignStage,
) -> Vec<Highlight<'a>> {
    let index = PlacementIndex::new(items, pool);
    let mut result: BTreeMap<usize, Highlight> = BTreeMap::new();
    for severity in [ValidationSeverity::Error, ValidationSeverity::Warning] {
        for finding in diagnostics
            .iter()
            .filter(|finding| finding.stage == stage && finding.severity == severity)
        {
            for (item, object_id) in index.concerned(finding) {
                result
                    .entry(item)
                    .or_insert_with(|| Highlight {
                        item,
                        object_id,
                        findings: Vec::new(),
                    })
                    .findings
                    .push(finding);
            }
        }
    }
    result.into_values().collect()
}

struct PlacementIndex<'a> {
    pool: &'a ObjectPool,
    items: &'a [SceneItem],
    /// Placements by the ID of the painted object and of its alias.
    placed: HashMap<u16, Vec<usize>>,
    /// Placements by what they use without giving it a place of its own:
    /// attribute objects, variables, list items and macros.
    users: HashMap<u16, Vec<usize>>,
}

impl<'a> PlacementIndex<'a> {
    fn new(items: &'a [SceneItem], pool: &'a ObjectPool) -> Self {
        let mut index = Self {
            pool,
            items,
            placed: HashMap::new(),
            users: HashMap::new(),
        };
        for (position, item) in items.iter().enumerate() {
            index
                .placed
                .entry(item.object_id)
                .or_default()
                .push(position);
            if item.selection_id != item.object_id {
                let aliases = index.placed.entry(item.selection_id).or_default();
                aliases.push(position);
            }
            for id in index.object(item.object_id).map(used).unwrap_or_default() {
                index.users.entry(id).or_default().push(position);
            }
        }
        index
    }

    fn object(&self, id: u16) -> Option<&'a Object> {
        self.pool.object_by_id(ObjectId::new(id).ok()?)
    }

    /// Whether a placement is a child of `parent` and leaves its content area.
    fn sticks_out(&self, position: usize, parent: u16) -> bool {
        let item = &self.items[position];
        let parent_path = &item.path[..item.path.len() - 1];
        let mut parents = self.placed.get(&parent).into_iter().flatten();
        parents.any(|other| self.items[*other].path == parent_path)
            && !item.parent_rect.contains_rect(item.rect)
    }

    /// When a finding names an object and something below it, or a pointer and
    /// its target, it is about that placement: not about the outer object, nor
    /// about other placements of an inner object that is shared.
    fn keep_related(&self, marks: &mut BTreeMap<usize, u16>, finding: &TerminalDiagnostic) {
        let paths: HashSet<&[usize]> = marks
            .keys()
            .map(|mark| self.items[*mark].path.as_slice())
            .collect();
        let named = |id| finding.objects.iter().any(|object| object.id == id);
        let related = |mark: usize| {
            let item = &self.items[mark];
            let is_alias = item.selection_id != item.object_id;
            (1..item.path.len()).any(|end| paths.contains(&item.path[..end]))
                || (is_alias && named(item.selection_id) && named(item.object_id))
        };
        let inner: BTreeMap<_, _> = marks
            .iter()
            .filter(|(mark, _)| related(**mark))
            .map(|(mark, id)| (*mark, *id))
            .collect();
        if !inner.is_empty() {
            *marks = inner;
        }
    }

    /// Placements a finding is about, with the object to select for each.
    fn concerned(&self, finding: &TerminalDiagnostic) -> BTreeMap<usize, u16> {
        let mut marks = BTreeMap::new();
        let Some(subject) = finding.objects.first().map(|object| object.id) else {
            return marks;
        };
        if let (DiagnosticCategory::Layout, [_, parent, ..]) =
            (finding.category, finding.objects.as_slice())
        {
            let placements = self.placed.get(&subject).into_iter().flatten();
            return placements
                .filter(|position| self.sticks_out(**position, parent.id))
                .map(|position| (*position, subject))
                .collect();
        }
        let users = self.users.get(&subject);
        // The parent of an object that is hidden or on another mask is not
        // what the finding is about.
        if users.is_none()
            && !self.placed.contains_key(&subject)
            && !self.object(subject).is_some_and(is_definition)
        {
            return marks;
        }
        for object in &finding.objects {
            for position in self.placed.get(&object.id).into_iter().flatten() {
                marks.entry(*position).or_insert(object.id);
            }
        }
        self.keep_related(&mut marks, finding);
        for user in users.into_iter().flatten() {
            marks.insert(*user, self.items[*user].selection_id);
        }
        marks
    }
}

/// Objects that never have a place on a mask themselves.
fn is_definition(object: &Object) -> bool {
    matches!(
        object,
        Object::Macro(_)
            | Object::FontAttributes(_)
            | Object::LineAttributes(_)
            | Object::FillAttributes(_)
            | Object::InputAttributes(_)
            | Object::ExtendedInputAttributes(_)
            | Object::NumberVariable(_)
            | Object::StringVariable(_)
    )
}

/// Everything an object refers to that the scene does not list below it.
fn used(object: &Object) -> BTreeSet<u16> {
    let macros = crate::operations::operation::macro_refs(object)
        .unwrap_or_default()
        .iter()
        .map(|reference| reference.macro_id);
    let referenced = if geometry::visible_children(object).is_some() {
        Vec::new()
    } else {
        object.referenced_objects()
    };
    referenced
        .into_iter()
        .map(|id| id.value())
        .chain(macros)
        .collect()
}

/// The part of a placement that is visible inside its parents. Objects
/// without a size of their own count as visible while their origin is.
pub(super) fn visible_rect(item: &SceneItem) -> Option<Rect> {
    let visible = if item.rect.is_positive() {
        item.hit_rect.is_positive()
    } else {
        !item.hit_rect.is_negative()
    };
    visible.then_some(item.hit_rect)
}

/// The topmost of `rects` at `pos`. Only when nothing contains `pos` is the
/// nearest `tolerance` around thin objects considered.
pub(super) fn topmost<T>(
    candidates: impl DoubleEndedIterator<Item = (T, Rect)> + Clone,
    pos: Pos2,
    tolerance: f32,
) -> Option<T> {
    [0.0, tolerance].into_iter().find_map(|margin| {
        candidates
            .clone()
            .rev()
            .find(|(_, rect)| rect.expand(margin).contains(pos))
            .map(|(value, _)| value)
    })
}

/// Placements that are cut off completely, without the contents of objects
/// that are themselves cut off.
pub(super) fn cut_off(items: &[SceneItem]) -> Vec<usize> {
    let mut hidden: HashSet<&[usize]> = HashSet::new();
    let mut result = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if (1..item.path.len()).any(|end| hidden.contains(&item.path[..end])) {
            continue;
        }
        if item.rect.is_positive() && visible_rect(item).is_none() {
            hidden.insert(&item.path);
            result.push(index);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::super::geometry::{placed_objects, Area, Surface};
    use super::*;
    use crate::terminal::ObjectIdentity;
    use ag_iso_stack::object_pool::{
        object_attributes::Point, vt_version::VtVersion, NullableObjectId, ObjectRef, ObjectType,
    };
    use egui::{pos2, vec2};

    fn add(pool: &mut ObjectPool, id: u16, kind: ObjectType, change: impl FnOnce(&mut Object)) {
        let mut object = crate::default_object(kind);
        object.mut_id().set_value(id).unwrap();
        change(&mut object);
        pool.add(object);
    }

    fn child(id: u16, x: i16, y: i16) -> ObjectRef {
        ObjectRef {
            id: ObjectId::new(id).unwrap(),
            offset: Point { x, y },
        }
    }

    /// Mask 1 (200×200): container 10 at (20, 20) with label 11 at (90, 0),
    /// label 12 at (0, 150), rectangle 13 at (300, 0), pointer 14 → 12 at
    /// (100, 150), hidden container 15. Labels 11 and 12 use font 20.
    fn scene() -> (ObjectPool, Vec<SceneItem>) {
        let mut pool = ObjectPool::default();
        add(&mut pool, 1, ObjectType::DataMask, |object| {
            if let Object::DataMask(mask) = object {
                mask.object_refs = vec![
                    child(10, 20, 20),
                    child(12, 0, 150),
                    child(13, 300, 0),
                    child(14, 100, 150),
                    child(15, 0, 0),
                ];
            }
        });
        add(&mut pool, 15, ObjectType::Container, |object| {
            if let Object::Container(container) = object {
                container.hidden = true;
            }
        });
        add(&mut pool, 10, ObjectType::Container, |object| {
            if let Object::Container(container) = object {
                (container.width, container.height) = (100, 40);
                container.object_refs = vec![child(11, 90, 0)];
            }
        });
        for id in [11, 12] {
            add(&mut pool, id, ObjectType::OutputString, |object| {
                if let Object::OutputString(label) = object {
                    (label.width, label.height) = (50, 16);
                    label.font_attributes = NullableObjectId::new(20);
                }
            });
        }
        add(&mut pool, 13, ObjectType::OutputRectangle, |object| {
            if let Object::OutputRectangle(rectangle) = object {
                (rectangle.width, rectangle.height) = (30, 30);
            }
        });
        add(&mut pool, 14, ObjectType::ObjectPointer, |object| {
            if let Object::ObjectPointer(pointer) = object {
                pointer.value = NullableObjectId::new(12);
            }
        });
        add(&mut pool, 20, ObjectType::FontAttributes, |_| {});
        let surface = Surface {
            pool: &pool,
            mask_size: 200,
            soft_key_size: (60, 32),
            version: VtVersion::Version2,
        };
        let area = Area {
            object_id: 1,
            selection_id: 1,
            rect: surface.mask_rect(),
            is_mask: true,
        };
        let items = placed_objects(surface, &[area]);
        (pool, items)
    }

    fn finding(severity: ValidationSeverity, objects: &[u16]) -> TerminalDiagnostic {
        let mut finding = TerminalDiagnostic::new(
            "TEST",
            severity,
            DiagnosticCategory::Compatibility,
            DesignStage::Unscaled,
            "message",
        );
        finding.objects = objects
            .iter()
            .map(|id| ObjectIdentity {
                id: *id,
                name: None,
            })
            .collect();
        finding
    }

    /// (path, object to select, finding count, is error) of every highlight.
    fn marked(diagnostics: &[TerminalDiagnostic]) -> Vec<(Vec<usize>, u16, usize, bool)> {
        let (pool, items) = scene();
        highlights(&items, &pool, diagnostics, DesignStage::Unscaled)
            .into_iter()
            .map(|highlight| {
                (
                    items[highlight.item].path.clone(),
                    highlight.object_id,
                    highlight.findings.len(),
                    highlight.is_error(),
                )
            })
            .collect()
    }

    use ValidationSeverity::{Error, Info, Warning};

    #[test]
    fn an_object_named_with_its_parents_is_marked_alone() {
        assert_eq!(
            marked(&[finding(Warning, &[11, 10]), finding(Warning, &[1, 13])]),
            [(vec![0, 0, 0], 11, 1, false), (vec![0, 2], 13, 1, false),]
        );
        // A parent with a finding of its own is marked as well.
        assert_eq!(
            marked(&[finding(Warning, &[10])]),
            [(vec![0, 0], 10, 1, false)]
        );
    }

    #[test]
    fn a_shared_object_is_marked_only_below_the_parent_named_with_it() {
        let (mut pool, _) = scene();
        for id in [30, 31] {
            add(&mut pool, id, ObjectType::Key, |object| {
                if let Object::Key(key) = object {
                    key.object_refs = vec![child(13, 0, 0)];
                }
            });
        }
        let surface = Surface {
            pool: &pool,
            mask_size: 200,
            soft_key_size: (60, 32),
            version: VtVersion::Version2,
        };
        let areas = [30, 31].map(|id| Area {
            object_id: id,
            selection_id: id,
            rect: Rect::from_min_size(pos2(id as f32 * 100.0, 0.0), vec2(60.0, 32.0)),
            is_mask: false,
        });
        let items = placed_objects(surface, &areas);
        let paths = |objects: &[u16]| -> Vec<Vec<usize>> {
            let diagnostics = [finding(Error, objects)];
            highlights(&items, &pool, &diagnostics, DesignStage::Unscaled)
                .iter()
                .map(|highlight| items[highlight.item].path.clone())
                .collect()
        };
        assert_eq!(paths(&[31, 13]), [vec![1, 0]]);
        assert_eq!(paths(&[13, 30]), [vec![0, 0]]);
        // Alone it is marked everywhere; below an object not shown, nowhere.
        assert_eq!(paths(&[13]), [vec![0, 0], vec![1, 0]]);
        assert_eq!(paths(&[10, 13]), [] as [Vec<usize>; 0]);
    }

    #[test]
    fn a_layout_finding_marks_only_placements_that_stick_out_of_that_parent() {
        let outside = |objects: &[u16]| {
            let mut finding = finding(Warning, objects);
            finding.category = DiagnosticCategory::Layout;
            marked(&[finding])
        };
        assert_eq!(outside(&[11, 10]), [(vec![0, 0, 0], 11, 1, false)]);
        assert_eq!(outside(&[13, 1]), [(vec![0, 2], 13, 1, false)]);
        // Label 12 fits this mask; the finding is about another parent, for
        // example a key, or about another placement of the same label.
        assert_eq!(outside(&[12, 77]), []);
        assert_eq!(outside(&[12, 1]), []);
    }

    #[test]
    fn shared_definitions_mark_every_placed_user() {
        assert_eq!(
            marked(&[finding(Warning, &[20, 12])]),
            [
                (vec![0, 0, 0], 11, 1, false),
                (vec![0, 1], 12, 1, false),
                // The pointer's occurrence of label 12 selects the pointer.
                (vec![0, 3], 14, 1, false),
            ]
        );
    }

    #[test]
    fn severities_merge_and_other_findings_are_left_out() {
        let mut adapted = finding(Error, &[13]);
        adapted.stage = DesignStage::Adapted;
        let diagnostics = [
            finding(Warning, &[12]),
            finding(Error, &[14, 12]),
            finding(Info, &[13]),
            finding(Error, &[999]),
            finding(Error, &[15, 1]),
            finding(Error, &[]),
            adapted,
        ];
        assert_eq!(
            marked(&diagnostics),
            // The error is about the pointer, not about label 12 itself.
            [(vec![0, 1], 12, 1, false), (vec![0, 3], 14, 2, true)]
        );
    }

    #[test]
    fn clipped_objects_keep_their_visible_part_and_hidden_ones_are_listed() {
        let (_, items) = scene();
        let by_path = |path: &[usize]| items.iter().find(|item| item.path == path).unwrap();
        // Label 11 starts 10 px before the container's right edge.
        assert_eq!(
            visible_rect(by_path(&[0, 0, 0])),
            Some(Rect::from_min_size(pos2(110.0, 20.0), vec2(10.0, 16.0)))
        );
        assert_eq!(visible_rect(by_path(&[0, 2])), None);
        let hidden: Vec<_> = cut_off(&items)
            .into_iter()
            .map(|index| items[index].object_id)
            .collect();
        assert_eq!(hidden, [13]);
    }

    #[test]
    fn the_topmost_object_wins_and_thin_objects_have_a_margin() {
        let rects = [
            (
                "back",
                Rect::from_min_size(pos2(0.0, 0.0), vec2(50.0, 50.0)),
            ),
            (
                "front",
                Rect::from_min_size(pos2(10.0, 10.0), vec2(10.0, 10.0)),
            ),
            (
                "line",
                Rect::from_min_size(pos2(0.0, 60.0), vec2(50.0, 0.0)),
            ),
        ];
        let at = |x, y| topmost(rects.iter().copied(), pos2(x, y), 3.0);
        assert_eq!(at(15.0, 15.0), Some("front"));
        // Just beside the front object the pointer is exactly on the back one.
        assert_eq!(at(21.0, 15.0), Some("back"));
        assert_eq!(at(20.0, 62.0), Some("line"));
        assert_eq!(at(20.0, 70.0), None);
    }
}
