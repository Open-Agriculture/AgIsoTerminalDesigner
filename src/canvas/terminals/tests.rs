use super::*;
use crate::{
    canvas::{edits::PlacementTarget, CanvasState},
    terminal::TerminalProfile,
    test_support::headless_pass,
};
use ag_iso_stack::object_pool::{
    object_attributes::Point, vt_version::VtVersion, NullableObjectId, ObjectRef, ObjectType,
};
use egui::{pos2, Color32, Event, Modifiers, PointerButton, Shape};

const SCREEN: Vec2 = vec2(1300.0, 800.0);
/// Fill of rectangle 13, which no other object or widget uses.
const MARKER: u8 = 200;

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

fn label(pool: &mut ObjectPool, id: u16, text: &str, width: u16) {
    add(pool, id, ObjectType::OutputString, |object| {
        if let Object::OutputString(label) = object {
            (label.width, label.height) = (width, 16);
            label.value = text.into();
            label.options.transparent = true;
            label.font_attributes = NullableObjectId::new(40);
        }
    });
}

/// A 480×480 VT4 design. Data mask 2: button 10 with label 11 at (20, 20),
/// label 12 at (20, 100), rectangle 13 at (150, 150) crossing the edge of a
/// 200×200 mask, rectangle 14 at (300, 300) beyond it. Fourteen keys from 20
/// on soft key mask 3, each with a 60×60 rectangle. Auxiliary objects 50, 51.
fn project() -> EditorProject {
    let mut pool = ObjectPool::default();
    add(&mut pool, 1, ObjectType::WorkingSet, |object| {
        if let Object::WorkingSet(working_set) = object {
            working_set.active_mask = ObjectId::new(2).unwrap();
            working_set.object_refs = vec![child(12, 0, 0)];
        }
    });
    add(&mut pool, 2, ObjectType::DataMask, |object| {
        if let Object::DataMask(mask) = object {
            mask.background_colour = 1;
            mask.soft_key_mask = NullableObjectId::new(3);
            mask.object_refs = vec![
                child(10, 20, 20),
                child(12, 20, 100),
                child(13, 150, 150),
                child(14, 300, 300),
            ];
        }
    });
    add(&mut pool, 3, ObjectType::SoftKeyMask, |object| {
        if let Object::SoftKeyMask(mask) = object {
            mask.objects = (20..34).map(|id| ObjectId::new(id).unwrap()).collect();
        }
    });
    add(&mut pool, 40, ObjectType::FontAttributes, |_| {});
    label(&mut pool, 11, "Start", 60);
    label(&mut pool, 12, "Speed", 80);
    add(&mut pool, 10, ObjectType::Button, |object| {
        if let Object::Button(button) = object {
            button.background_colour = 7;
            (button.width, button.height) = (120, 40);
            button.object_refs = vec![child(11, 4, 4)];
        }
    });
    add(&mut pool, 41, ObjectType::FillAttributes, |object| {
        if let Object::FillAttributes(fill) = object {
            fill.fill_type = 2;
            fill.fill_colour = MARKER;
        }
    });
    add(&mut pool, 42, ObjectType::LineAttributes, |_| {});
    for (id, size) in [(13, 100), (14, 100), (15, 60)] {
        add(&mut pool, id, ObjectType::OutputRectangle, |object| {
            if let Object::OutputRectangle(rectangle) = object {
                (rectangle.width, rectangle.height) = (size, size);
                rectangle.line_attributes = NullableObjectId::new(42);
                if id == 13 {
                    rectangle.fill_attributes = NullableObjectId::new(41);
                }
            }
        });
    }
    for id in 20..34 {
        add(&mut pool, id, ObjectType::Key, |object| {
            if let Object::Key(key) = object {
                key.background_colour = 7;
                key.object_refs = vec![child(15, 0, 0)];
            }
        });
    }
    for (id, kind) in [
        (50, ObjectType::AuxiliaryFunctionType2),
        (51, ObjectType::AuxiliaryInputType2),
    ] {
        add(&mut pool, id, kind, |object| match object {
            Object::AuxiliaryFunctionType2(aux) => aux.object_refs = vec![child(15, 0, 0)],
            Object::AuxiliaryInputType2(aux) => aux.object_refs = vec![child(15, 0, 0)],
            _ => {}
        });
    }
    let mut project = EditorProject::from(pool);
    project.mask_size = 480;
    project.vt_version = VtVersion::Version4;
    project
}

/// The project with `ids` as its targets.
fn project_for(ids: &[&str]) -> EditorProject {
    let mut project = project();
    let mut settings = TerminalSettings::default();
    for id in ids {
        settings.set_selected(id, true).unwrap();
    }
    project.set_terminal_settings(settings).unwrap();
    project
}

const AMATRON: &str = "amazone-amatron-3";
const MUELLER: &str = "mueller-basic";
const AGISO: &str = "agiso-virtual-terminal";

struct Harness {
    ctx: egui::Context,
    project: EditorProject,
    view: MaskViewState,
    comparison: TerminalComparison,
    page: usize,
    /// The object the view asked to show in Design mode.
    shown_in_design: Option<u16>,
    /// The scrolled area, taken from its painted background.
    viewport: Rect,
}

impl Harness {
    fn new(project: EditorProject) -> Self {
        let ctx = egui::Context::default();
        crate::ui_style::install(&ctx);
        Self {
            ctx,
            project,
            view: MaskViewState::default(),
            comparison: TerminalComparison::default(),
            page: 0,
            shown_in_design: None,
            viewport: Rect::NOTHING,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<egui::epaint::ClippedShape> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            events,
            ..Default::default()
        };
        let materialized = self.project.materialize_shared().unwrap();
        self.view.reconcile(&self.project);
        let shapes = headless_pass(&self.ctx, input, |ui| {
            let outcome = self.comparison.show(
                ui,
                &self.project,
                &materialized.pool,
                &mut self.view,
                self.page,
                &[],
            );
            self.page = outcome.page;
            if let Some(picked) = outcome.picked {
                let selected = NullableObjectId::new(picked.object);
                self.project.get_mut_selected().set(selected);
            }
            if outcome.show_in_design {
                self.shown_in_design = selected(&self.project);
            }
        })
        .shapes;
        let background = self.ctx.style_of(self.ctx.theme()).visuals.faint_bg_color;
        if let Some((rect, ..)) = rectangles(&shapes)
            .into_iter()
            .find(|(_, _, fill, _)| *fill == background)
        {
            self.viewport = rect;
        }
        shapes
    }

    /// Frames until every terminal is evaluated and the layout is stable.
    fn settle(&mut self) -> Vec<egui::epaint::ClippedShape> {
        for _ in 0..8 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn click(&mut self, pos: Pos2, button: PointerButton) -> Vec<egui::epaint::ClippedShape> {
        let press = |pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.frame(vec![])
    }

    /// Screen position of a terminal pixel in a stage of the n-th terminal.
    fn at(&self, terminal: usize, stage: usize, x: f32, y: f32) -> Pos2 {
        let content = self.stage(terminal, stage);
        content.min + vec2(x, y) * self.arrangement().zoom
    }

    fn arrangement(&self) -> &Arrangement {
        self.comparison.arrangement.as_ref().unwrap()
    }

    fn stage(&self, terminal: usize, stage: usize) -> Rect {
        let content = self.arrangement().columns[terminal].stages[stage].content;
        content
            .translate(self.viewport.min.to_vec2() + Vec2::splat(PADDING) - self.comparison.offset)
    }
}

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
    fn visit(shape: &Shape, texts: &mut Vec<(String, Rect)>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, texts)),
            Shape::Text(text) => {
                texts.push((text.galley.text().to_owned(), text.visual_bounding_rect()))
            }
            _ => {}
        }
    }
    let mut result = Vec::new();
    for shape in shapes {
        visit(&shape.shape, &mut result);
    }
    result
}

fn find_text(shapes: &[egui::epaint::ClippedShape], wanted: &str) -> Rect {
    let texts = texts(shapes);
    texts
        .iter()
        .find(|(text, _)| text == wanted)
        .unwrap_or_else(|| panic!("no text {wanted:?} in {texts:?}"))
        .1
}

fn has_text(shapes: &[egui::epaint::ClippedShape], wanted: &str) -> bool {
    texts(shapes).iter().any(|(text, _)| text.contains(wanted))
}

/// (rect, clip rect, fill, stroke colour) of every painted rectangle.
fn rectangles(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Rect, Color32, Color32)> {
    shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(rect) => Some((rect.rect, clipped.clip_rect, rect.fill, rect.stroke.color)),
            _ => None,
        })
        .collect()
}

/// The visible part of the meshes painted in `colour`.
fn visible_mesh(shapes: &[egui::epaint::ClippedShape], colour: Color32) -> Rect {
    let mut result = Rect::NOTHING;
    for clipped in shapes {
        if let Shape::Mesh(mesh) = &clipped.shape {
            if mesh.vertices.iter().any(|vertex| vertex.color == colour) {
                result = result.union(mesh.calc_bounds().intersect(clipped.clip_rect));
            }
        }
    }
    result
}

fn close(a: Rect, b: Rect) -> bool {
    a.min.distance(b.min) < 0.6 && a.max.distance(b.max) < 0.6
}

fn selected(project: &EditorProject) -> Option<u16> {
    project.get_mut_selected().get().0.map(|id| id.value())
}

#[test]
fn every_mode_renders_all_terminals_without_id_clashes_or_changes() {
    let project = project_for(&[AGISO, MUELLER, AMATRON]);
    let revision = project.revision();
    let pool = project.get_pool().clone();
    let undo = project.undo_description();
    let saved = project.save_project().unwrap();
    let mut view = Harness::new(project);
    for shown in [Shown::Unscaled, Shown::Adapted, Shown::Both] {
        for designators in [false, true] {
            for zoom in [None, Some(1.0), Some(0.1), Some(4.0)] {
                view.comparison.shown = shown;
                view.comparison.designators = designators;
                view.comparison.zoom = zoom;
                let shapes = view.settle();
                let context = format!("{shown:?}, designators {designators}, {zoom:?}");
                let texts = texts(&shapes);
                assert!(
                    !texts.iter().any(|(text, _)| text.contains("use of")),
                    "{context}: {texts:?}"
                );
                assert_eq!(view.comparison.evaluations.len(), 3, "{context}");
                if zoom.is_none() {
                    for name in ["AgIsoVirtualTerminal", "Müller BASIC Terminal"] {
                        find_text(&shapes, name);
                    }
                    find_text(&shapes, "VT2 · mask 200×200 · keys 60×47");
                    let count =
                        |wanted: &str| texts.iter().filter(|(text, _)| text == wanted).count();
                    // One label per terminal, besides the mode switch.
                    let expected = |stage| 1 + 3 * usize::from(shown.stages().contains(&stage));
                    assert_eq!(
                        count("Unscaled"),
                        expected(DesignStage::Unscaled),
                        "{context}"
                    );
                    assert_eq!(
                        count("Adapted"),
                        expected(DesignStage::Adapted),
                        "{context}"
                    );
                }
            }
        }
    }
    let project = &view.project;
    assert_eq!(project.revision(), revision);
    assert_eq!(project.get_pool(), &pool);
    assert_eq!(project.undo_description(), undo);
    assert_eq!(project.save_project().unwrap(), saved);
    assert!(selected(project).is_none());
}

#[test]
fn native_pixels_clip_the_unscaled_design_at_the_edges_of_mask_and_keys() {
    let mut view = Harness::new(project_for(&[AMATRON]));
    view.comparison.shown = Shown::Unscaled;
    view.comparison.zoom = Some(1.0);
    let shapes = view.settle();
    let mask = Rect::from_min_size(view.at(0, 0, 0.0, 0.0), Vec2::splat(200.0));
    let fill = crate::object_rendering::Colorable::convert(&crate::effective_colour::colour(
        view.project.get_pool(),
        MARKER,
    ));
    // Rectangle 13 keeps its 100×100 at (150, 150) but only 50×50 are seen.
    let expected = Rect::from_min_size(mask.min + vec2(150.0, 150.0), Vec2::splat(50.0));
    let painted = visible_mesh(&shapes, fill);
    assert!(close(painted, expected), "{painted:?} {expected:?}");

    // Keys are 60×47 with four pixels between them; their 60×60 contents end
    // at the key, so nothing reaches the next one.
    let keys = softkeys::build_with_settings(
        view.project.get_pool(),
        2,
        0,
        200,
        (60, 47),
        view.project.soft_key_layout(),
        view.project.object_id_format(),
    );
    let first = keys.slots[0].rect.translate(mask.min.to_vec2());
    assert_eq!(first.size(), vec2(60.0, 47.0));
    assert!(rectangles(&shapes)
        .iter()
        .filter(|(rect, ..)| rect.min.distance(first.min) < 1.5 && rect.height() > 55.0)
        .all(|(_, clip, ..)| close(*clip, first)));
}

#[test]
fn objects_a_terminal_does_not_know_are_shown_as_unavailable() {
    let mut view = Harness::new(project_for(&[AMATRON, AGISO]));
    view.comparison.designators = true;
    view.comparison.shown = Shown::Unscaled;
    let shapes = view.settle();
    let unavailable: Vec<_> = texts(&shapes)
        .into_iter()
        .filter(|(text, _)| text.contains("unavailable in VT"))
        .collect();
    // Both auxiliary objects on the VT2 terminal, none on the VT4 terminal.
    assert_eq!(unavailable.len(), 2, "{unavailable:?}");
    let amatron = view.stage(0, 0);
    assert!(unavailable
        .iter()
        .all(|(_, rect)| amatron.expand(1.0).contains(rect.min)));
}

#[test]
fn clicking_a_highlighted_object_selects_it_and_can_continue_in_design() {
    let mut view = Harness::new(project_for(&[AGISO, AMATRON]));
    view.comparison.shown = Shown::Unscaled;
    let revision = view.project.revision();
    let shapes = view.settle();
    let warning = view.ctx.style_of(view.ctx.theme()).visuals.warn_fg_color;
    let outlined = |shapes: &[egui::epaint::ClippedShape], rect: Rect| {
        rectangles(shapes)
            .iter()
            .any(|(painted, _, _, stroke)| close(*painted, rect) && *stroke == warning)
    };
    // The visible quarter of rectangle 13 on the 200×200 mask is outlined.
    let quarter = Rect::from_two_pos(view.at(1, 0, 150.0, 150.0), view.at(1, 0, 200.0, 200.0));
    assert!(outlined(&shapes, quarter));
    // It fits the 480×480 mask.
    let whole = Rect::from_two_pos(view.at(0, 0, 150.0, 150.0), view.at(0, 0, 250.0, 250.0));
    assert!(!outlined(&shapes, whole));
    // Label 12 fits both masks. That it is too wide for the Working Set
    // designator does not concern its place on the mask.
    let label = Rect::from_two_pos(view.at(1, 0, 20.0, 100.0), view.at(1, 0, 100.0, 116.0));
    assert!(!outlined(&shapes, label));

    // Hovering explains the finding.
    view.frame(vec![Event::PointerMoved(quarter.center())]);
    let mut shapes = Vec::new();
    for _ in 0..90 {
        shapes = view.frame(vec![]);
    }
    assert!(
        has_text(&shapes, "extends past the right edge"),
        "{:?}",
        texts(&shapes)
    );

    view.click(quarter.center(), PointerButton::Primary);
    assert_eq!(selected(&view.project), Some(13));
    assert!(view.project.update_selected());
    assert_eq!(view.shown_in_design, None);

    // Without outlines objects can still be selected.
    view.comparison.highlight = false;
    let shapes = view.settle();
    assert!(!outlined(&shapes, quarter));
    view.click(label.center(), PointerButton::Primary);
    assert_eq!(selected(&view.project), Some(12));
    // The mask is background, not a target.
    let before = selected(&view.project);
    view.click(view.at(1, 0, 180.0, 60.0), PointerButton::Primary);
    assert_eq!(selected(&view.project), before);

    let shapes = view.frame(vec![]);
    let button = find_text(&shapes, "Show in design").center();
    view.click(button, PointerButton::Primary);
    assert_eq!(view.shown_in_design, Some(12));
    assert_eq!(view.project.revision(), revision);
}

#[test]
fn the_context_menu_shows_the_object_under_the_pointer_in_design() {
    let mut view = Harness::new(project_for(&[AMATRON]));
    view.settle();
    let shapes = view.click(view.at(0, 0, 160.0, 160.0), PointerButton::Secondary);
    let entries: Vec<_> = texts(&shapes)
        .into_iter()
        .filter(|(text, _)| text == "Show in design")
        .collect();
    assert_eq!(entries.len(), 2, "toolbar and context menu");
    view.click(entries[1].1.center(), PointerButton::Primary);
    assert_eq!(view.shown_in_design, Some(13));
    assert_eq!(selected(&view.project), Some(13));
}

#[test]
fn objects_that_cannot_be_seen_are_counted_and_selectable() {
    let mut view = Harness::new(project_for(&[AMATRON]));
    view.comparison.shown = Shown::Unscaled;
    let shapes = view.settle();
    let link = find_text(&shapes, "1 cut off").center();
    let shapes = view.click(link, PointerButton::Primary);
    let name = view
        .project
        .object_display_name(object(view.project.get_pool(), 14).unwrap());
    let entry = find_text(&shapes, &name).center();
    view.click(entry, PointerButton::Primary);
    assert_eq!(selected(&view.project), Some(14));
}

#[test]
fn at_most_one_terminal_is_evaluated_per_frame_and_hidden_ones_never() {
    let mut view = Harness::new(project_for(&[AGISO, MUELLER, AMATRON]));
    let evaluated = |view: &Harness| {
        let mut ids: Vec<_> = view.comparison.evaluations.keys().cloned().collect();
        ids.sort();
        ids
    };
    let shapes = view.frame(vec![]);
    assert_eq!(evaluated(&view), [AGISO]);
    assert!(has_text(&shapes, "Evaluating…"));
    view.frame(vec![]);
    assert_eq!(evaluated(&view), [AGISO, MUELLER]);
    let shapes = view.settle();
    assert_eq!(evaluated(&view), [AGISO, AMATRON, MUELLER]);
    assert!(!has_text(&shapes, "Evaluating…"));

    // After an edit the earlier result stays visible until it is replaced.
    view.project.set_mask_size(400).unwrap();
    let stale = |view: &Harness| {
        let revision = view.project.revision();
        let held = view.comparison.evaluations.values();
        held.filter(|held| held.state.1 != revision).count()
    };
    let shapes = view.frame(vec![]);
    assert_eq!(stale(&view), 2);
    assert!(!has_text(&shapes, "Evaluating…"));
    view.settle();
    assert_eq!(stale(&view), 0);

    view.comparison.overrides.insert(MUELLER.into(), false);
    let shapes = view.settle();
    assert_eq!(evaluated(&view), [AGISO, AMATRON]);
    assert!(!has_text(&shapes, "Müller"));

    // Scrolled out of view at 8×, only the first terminal is evaluated.
    let mut view = Harness::new(project_for(&[AGISO, MUELLER, AMATRON]));
    view.comparison.zoom = Some(8.0);
    view.settle();
    assert_eq!(evaluated(&view), [AGISO]);
}

#[test]
fn without_targets_measured_and_own_terminals_are_offered() {
    let mut project = project();
    let mut settings = TerminalSettings::default();
    settings
        .add(TerminalProfile {
            name: "Compact".into(),
            vt_version: 3,
            mask_size: 320,
            designator_width: 60,
            designator_height: 47,
            touchscreen: None,
            font_sizes: None,
        })
        .unwrap();
    project.set_terminal_settings(settings.clone()).unwrap();
    let revision = project.revision();
    let mut view = Harness::new(project);
    let shapes = view.settle();
    assert!(has_text(&shapes, "No target terminals are selected"));
    let mut shown: Vec<_> = view.comparison.evaluations.keys().cloned().collect();
    shown.sort();
    assert_eq!(shown, [AGISO, AMATRON, "compact", MUELLER]);

    // The choice made here is not saved.
    let minimum = find_text(&shapes, "Minimum VT2").center();
    view.click(minimum, PointerButton::Primary);
    view.settle();
    assert!(view.comparison.evaluations.contains_key("minimum-vt2"));
    assert_eq!(view.project.terminal_settings(), &settings);
    assert_eq!(view.project.revision(), revision);

    // Selecting targets replaces the local choice.
    settings.set_selected(MUELLER, true).unwrap();
    view.project.set_terminal_settings(settings).unwrap();
    let shapes = view.settle();
    let shown: Vec<_> = view.comparison.evaluations.keys().collect();
    assert_eq!(shown, [MUELLER]);
    assert!(!has_text(&shapes, "No target terminals are selected"));
}

#[test]
fn zoom_is_shared_fits_by_default_and_follows_the_pointer() {
    let mut view = Harness::new(project_for(&[AGISO, MUELLER, AMATRON]));
    view.settle();
    let viewport = view.viewport;
    assert_eq!(view.comparison.zoom, None);
    for (index, column) in view.arrangement().columns.iter().enumerate() {
        for stage in 0..column.stages.len() {
            assert!(viewport.contains_rect(view.stage(index, stage)));
        }
    }

    let pointer = view.at(1, 0, 100.0, 50.0);
    let wheel = |delta| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, delta),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::CTRL,
    };
    let before = view.arrangement().zoom;
    view.frame(vec![
        Event::ModifiersChanged(Modifiers::CTRL),
        Event::PointerMoved(pointer),
    ]);
    view.frame(vec![wheel(300.0)]);
    for _ in 0..30 {
        view.frame(vec![]);
    }
    view.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let zoom = view.arrangement().zoom;
    assert!(zoom > before * 1.5, "{before} → {zoom}");
    assert_eq!(view.comparison.zoom, Some(zoom));
    let moved = view.at(1, 0, 100.0, 50.0);
    assert!(moved.distance(pointer) < 2.0, "{pointer:?} → {moved:?}");
    // The height of the mask or of its six keys per column, in pixels.
    for (index, height) in [480.0, 500.0, 302.0].into_iter().enumerate() {
        assert!((view.stage(index, 0).height() - height * zoom).abs() < 0.01);
    }

    // Dragging pans.
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let start = view.comparison.offset;
    view.frame(vec![press(pointer, true)]);
    view.frame(vec![Event::PointerMoved(pointer + vec2(-40.0, -30.0))]);
    view.frame(vec![Event::PointerMoved(pointer + vec2(-60.0, -50.0))]);
    let panned = view.comparison.offset - start;
    assert!(panned.x > 30.0 && panned.y > 20.0, "{panned:?}");
    view.frame(vec![press(pointer + vec2(-60.0, -50.0), false)]);
    assert!(selected(&view.project).is_none(), "a drag is not a click");
}

#[test]
fn the_first_terminal_stays_in_view_unless_the_user_scrolled() {
    let mut view = Harness::new(project_for(&[AGISO, MUELLER, AMATRON]));
    view.settle();
    let fitted = view.arrangement().zoom;
    view.comparison.zoom = Some(4.0 * fitted);
    view.settle();
    assert_eq!(view.comparison.offset, egui::Vec2::ZERO);

    // Scrolled down, another zoom keeps the middle of the view in place.
    view.frame(vec![Event::PointerMoved(view.viewport.center())]);
    view.frame(vec![Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -200.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    }]);
    view.settle();
    assert!(view.comparison.offset.y > 50.0);
    view.comparison.zoom = Some(3.0 * fitted);
    view.settle();
    assert!(view.comparison.offset.y > 50.0);

    // Designators replace the masks, so the view starts at the top again.
    let shapes = view.settle();
    view.click(
        find_text(&shapes, "Designators").center(),
        PointerButton::Primary,
    );
    view.settle();
    assert!(view.comparison.designators);
    assert_eq!(view.comparison.offset, egui::Vec2::ZERO);
}

#[test]
fn navigation_keys_turn_the_page_on_every_terminal() {
    let mut view = Harness::new(project_for(&[AGISO, AMATRON]));
    view.comparison.shown = Shown::Adapted;
    let shapes = view.settle();
    // Fourteen keys on twelve positions with two navigation keys.
    find_text(&shapes, "1/2");
    let next: Vec<_> = texts(&shapes)
        .into_iter()
        .filter(|(text, _)| text == "▶")
        .collect();
    assert_eq!(next.len(), 2);
    let shapes = view.click(next[1].1.center(), PointerButton::Primary);
    find_text(&shapes, "2/2");
    assert_eq!(view.page, 1);
    assert!(selected(&view.project).is_none());
}

#[test]
fn delete_does_not_reach_the_editor_while_the_pointer_is_over_the_view() {
    let mut view = Harness::new(project_for(&[AMATRON]));
    view.settle();
    let delete = Event::Key {
        key: egui::Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let pressed = |view: &Harness| view.ctx.input(|input| input.key_pressed(egui::Key::Delete));
    view.frame(vec![Event::PointerMoved(view.at(0, 0, 10.0, 10.0))]);
    view.frame(vec![delete.clone()]);
    assert!(!pressed(&view));
    view.frame(vec![Event::PointerMoved(pos2(5.0, 5.0))]);
    view.frame(vec![delete]);
    assert!(pressed(&view));
}

#[test]
fn an_evaluation_error_is_shown_in_place_of_the_terminal() {
    let mut view = Harness::new(project_for(&[AMATRON]));
    view.settle();
    let terminal = view.project.terminal_settings().targets().remove(0);
    let column = view.arrangement().columns[0].clone();
    let scene = Scene {
        project: &view.project,
        root: Some(2),
        designators: &[],
        gallery_columns: 1,
        zoom: 1.0,
        selected: &[],
    };
    let held = Held {
        state: state(&view.project),
        terminal: terminal.clone(),
        result: Err("Component cycle".into()),
    };
    let comparison = &mut view.comparison;
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
        ..Default::default()
    };
    let shapes = headless_pass(&egui::Context::default(), input, |ui| {
        comparison.terminal(
            ui,
            &scene,
            &terminal,
            Some(&held),
            &column,
            Vec2::ZERO,
            &mut Clicked::default(),
        );
    })
    .shapes;
    find_text(&shapes, "Amazone AMATRON 3");
    assert!(has_text(&shapes, "Component cycle"));
}

/// The whole canvas pane, as the editor shows it.
struct Canvas {
    ctx: egui::Context,
    project: EditorProject,
    view: MaskViewState,
    canvas: CanvasState,
    size: Vec2,
    viewport: Rect,
}

impl Canvas {
    fn new(project: EditorProject) -> Self {
        let ctx = egui::Context::default();
        crate::ui_style::install(&ctx);
        Self {
            ctx,
            project,
            view: MaskViewState::default(),
            canvas: CanvasState::default(),
            size: SCREEN,
            viewport: Rect::NOTHING,
        }
    }

    /// One frame of the canvas, and what the editor does after it.
    fn frame(&mut self, events: Vec<Event>) -> Vec<egui::epaint::ClippedShape> {
        self.view.begin_frame();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let materialized = self.project.materialize_shared().unwrap();
        let shapes = headless_pass(&self.ctx, input, |ui| {
            self.canvas
                .show_masks(ui, &mut self.project, &materialized, &mut self.view);
        })
        .shapes;
        let background = self.ctx.style_of(self.ctx.theme()).visuals.faint_bg_color;
        if let Some((rect, ..)) = rectangles(&shapes)
            .into_iter()
            .find(|(_, _, fill, _)| *fill == background)
        {
            self.viewport = rect;
        }
        if self.project.update_selected() {
            self.canvas.follow_selection(&self.project, &mut self.view);
        }
        shapes
    }

    fn settle(&mut self) -> Vec<egui::epaint::ClippedShape> {
        for _ in 0..8 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn press(&mut self, pos: Pos2, pressed: bool) -> Vec<egui::epaint::ClippedShape> {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ])
    }

    fn click(&mut self, pos: Pos2) -> Vec<egui::epaint::ClippedShape> {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.press(pos, true);
        self.press(pos, false);
        self.settle()
    }

    fn click_text(&mut self, text: &str) -> Vec<egui::epaint::ClippedShape> {
        let shapes = self.settle();
        self.click(find_text(&shapes, text).center())
    }

    fn select(&mut self, id: u16) {
        let selected = self.project.get_mut_selected();
        selected.set(NullableObjectId::new(id));
    }

    /// Screen position of a terminal pixel in the first stage.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.at_terminal(0, x, y)
    }

    fn at_terminal(&self, index: usize, x: f32, y: f32) -> Pos2 {
        let arrangement = self.canvas.comparison.arrangement.as_ref().unwrap();
        let content = arrangement.columns[index].stages[0].content.min;
        let origin = self.viewport.min + Vec2::splat(PADDING) - self.canvas.comparison.offset;
        origin + content.to_vec2() + vec2(x, y) * arrangement.zoom
    }

    /// Parent and index of the placement Delete and Duplicate act on.
    fn placement(&self) -> Option<(u16, usize)> {
        match self.canvas.selected_placement(&self.project)? {
            PlacementTarget::Primitive {
                parent_id,
                child_index,
            } => Some((parent_id, child_index)),
            other => panic!("{other:?}"),
        }
    }
}

/// `project`, with label 12 also at (20, 200) on mask 2 and at (60, 40) on
/// another mask 4.
fn repeated_label() -> EditorProject {
    let mut pool = project().get_pool().clone();
    if let Some(Object::DataMask(mask)) = pool.object_mut_by_id(ObjectId::new(2).unwrap()) {
        mask.object_refs.push(child(12, 20, 200));
    }
    add(&mut pool, 4, ObjectType::DataMask, |object| {
        if let Object::DataMask(mask) = object {
            mask.object_refs = vec![child(12, 60, 40)];
        }
    });
    let mut project = EditorProject::from(pool);
    project.mask_size = 480;
    project.vt_version = VtVersion::Version4;
    let mut settings = TerminalSettings::default();
    settings.set_selected(AGISO, true).unwrap();
    project.set_terminal_settings(settings).unwrap();
    project
}

#[test]
fn edits_act_on_the_placement_that_was_clicked() {
    let mut view = Canvas::new(repeated_label());
    view.view.focus(2);
    // Label 12 is selected at its first place on the design canvas.
    view.settle();
    view.select(12);
    view.settle();
    assert_eq!(view.placement(), Some((2, 1)));
    view.click_text("Terminals");
    assert_eq!(view.placement(), Some((2, 1)));

    let outlines = |view: &Canvas, shapes: &[egui::epaint::ClippedShape]| {
        let visuals = view.ctx.style_of(view.ctx.theme()).visuals.clone();
        rectangles(shapes)
            .into_iter()
            .filter(|(.., stroke)| *stroke == visuals.selection.stroke.color)
            .filter(|(rect, ..)| view.viewport.contains_rect(*rect))
            .map(|(rect, ..)| rect.center())
            .collect::<Vec<_>>()
    };
    let second = view.at(60.0, 208.0);
    let shapes = view.click(second);
    assert_eq!(selected(&view.project), Some(12));
    assert_eq!(view.placement(), Some((2, 4)));
    // Unscaled and adapted, but not the first label.
    let shown = outlines(&view, &shapes);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown.iter().any(|center| center.distance(second) < 1.0));

    // Another mask: never a placement on the one that is not shown.
    view.view.focus(4);
    view.settle();
    assert_eq!(view.placement(), Some((4, 0)));
    view.view.focus(2);
    view.settle();
    view.select(13);
    view.settle();
    view.view.focus(4);
    view.settle();
    assert_eq!(view.placement(), None, "13 is not on mask 4");
    view.click(view.at(100.0, 48.0));
    assert_eq!(view.placement(), Some((4, 0)));
    assert!(view.canvas.remove_selection(&mut view.project));
    let places = |view: &Canvas, id| match object(view.project.get_pool(), id) {
        Some(Object::DataMask(mask)) => mask.object_refs.len(),
        other => panic!("{other:?}"),
    };
    assert_eq!((places(&view, 2), places(&view, 4)), (5, 0));

    // Continuing in Design keeps the exact place.
    view.view.focus(2);
    view.settle();
    view.click(view.at(60.0, 208.0));
    let shapes = view.click_text("Show in design");
    assert!(has_text(&shapes, "SNAP"), "back in Design mode");
    assert_eq!(view.placement(), Some((2, 4)));
}

#[test]
fn objects_among_the_designators_are_selected_without_a_place_on_the_mask() {
    let mut view = Canvas::new(repeated_label());
    view.view.focus(2);
    view.select(12);
    view.click_text("Terminals");
    assert_eq!(view.placement(), Some((2, 1)));
    // The Working Set comes first and shows label 12 at its top left.
    view.click_text("Designators");
    let arrangement = view.canvas.comparison.arrangement.as_ref().unwrap();
    let tile = arrange::tile_rect(0, 1, vec2(60.0, 60.0), arrangement.zoom);
    view.click(view.at(tile.min.x + 20.0, tile.min.y + 8.0));
    assert_eq!(selected(&view.project), Some(12));
    assert_eq!(view.placement(), None);
    // On the design canvas its place on the mask is found again.
    view.click_text("Show in design");
    assert_eq!(view.placement(), Some((2, 1)));
}

/// The same terminals and settings with another pool.
fn with_pool(project: &EditorProject, change: impl FnOnce(&mut ObjectPool)) -> EditorProject {
    let mut pool = project.get_pool().clone();
    change(&mut pool);
    let mut changed = EditorProject::from(pool);
    changed.mask_size = project.mask_size;
    changed.vt_version = project.vt_version;
    let settings = project.terminal_settings().clone();
    changed.set_terminal_settings(settings).unwrap();
    changed
}

fn children_of(pool: &mut ObjectPool, id: u16) -> &mut Vec<ObjectRef> {
    match pool.object_mut_by_id(ObjectId::new(id).unwrap()) {
        Some(Object::DataMask(mask)) => &mut mask.object_refs,
        Some(Object::Key(key)) => &mut key.object_refs,
        other => panic!("{other:?}"),
    }
}

#[test]
fn design_shows_the_mask_that_was_chosen_among_the_terminals() {
    let project = with_pool(&repeated_label(), |pool| {
        label(pool, 60, "Q", 20);
        children_of(pool, 4).push(child(60, 200, 200));
    });
    let shown_in = |view: &Canvas, shapes: &[egui::epaint::ClippedShape]| {
        texts(shapes)
            .iter()
            .any(|(text, rect)| text == "Q" && view.viewport.contains_rect(*rect))
    };
    for back in ["Design", "Show in design", "Preview"] {
        let mut view = Canvas::new(with_pool(&project, |_| {}));
        view.size = vec2(700.0, 800.0);
        view.settle();
        view.view.focus(4);
        view.view.focus(2);
        let shapes = view.settle();
        assert!(!shown_in(&view, &shapes), "mask 4 is not in view yet");
        view.click_text("Terminals");
        view.view.focus(4);
        view.settle();
        view.click(view.at(205.0, 208.0));
        assert_eq!(view.placement(), Some((4, 1)));
        let mut shapes = view.click_text(back);
        if back == "Preview" {
            shapes = view.click_text("Design");
        }
        assert!(shown_in(&view, &shapes), "{back}");
    }

    // Looking at the terminals alone leaves the canvas as it was.
    let mut view = Canvas::new(project);
    view.settle();
    view.view.focus(4);
    view.settle();
    let pan = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(-60.0, -90.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    };
    let before = find_text(&view.settle(), "Q");
    view.frame(vec![Event::PointerMoved(view.viewport.center())]);
    view.frame(vec![pan]);
    let panned = find_text(&view.settle(), "Q");
    assert!(panned.min.distance(before.min) > 50.0);
    view.click_text("Terminals");
    view.view.focus(2);
    view.settle();
    view.view.focus(4);
    let shapes = view.click_text("Design");
    assert_eq!(find_text(&shapes, "Q"), panned);
}

#[test]
fn a_click_keeps_the_shown_mask_when_no_mask_is_focused() {
    let mut view = Canvas::new(repeated_label());
    view.settle();
    // The checkboxes of the mask list show and hide without focusing.
    view.view.set_visible(4, true);
    view.view.set_visible(2, false);
    view.settle();
    assert_eq!(view.view.focused, None);
    view.click_text("Terminals");
    view.click(view.at(100.0, 48.0));
    assert_eq!(selected(&view.project), Some(12));
    assert_eq!(view.placement(), Some((4, 0)));
    assert_eq!(view.view.focused, Some(4));
    assert_eq!(view.view.visible, [4]);
}

#[test]
fn a_click_in_a_navigation_key_only_turns_the_page() {
    // Every key has a rectangle of its own.
    let project = with_pool(&project_for(&[AGISO]), |pool| {
        for key in 20..34 {
            let mut own = object(pool, 15).unwrap().clone();
            own.mut_id().set_value(key + 50).unwrap();
            pool.add(own);
            *children_of(pool, key) = vec![child(key + 50, 0, 0)];
        }
    });
    let mut view = Canvas::new(project);
    view.view.focus(2);
    view.click_text("Terminals");
    view.canvas.comparison.zoom = Some(0.25);
    let shapes = view.settle();
    let next = find_text(&shapes, "▶").center();
    find_text(&shapes, "1/2");
    // The key is 60 pixels wide; the next one starts 4 pixels further.
    let edge = next + vec2(28.0, 0.0) * 0.25;
    let shapes = view.click(edge);
    find_text(&shapes, "2/2");
    assert_eq!(selected(&view.project), None);
    // Elsewhere a click just beside a small object still selects it.
    view.click(view.at(18.0, 108.0));
    assert_eq!(selected(&view.project), Some(12));
}

#[test]
fn a_picture_from_before_an_edit_does_not_select_another_placement() {
    let project = with_pool(&repeated_label(), |pool| {
        *children_of(pool, 2) = vec![child(10, 20, 20), child(12, 20, 100), child(12, 20, 200)];
    });
    let start = || {
        let mut project = with_pool(&project, |_| {});
        let mut settings = project.terminal_settings().clone();
        for id in [MUELLER, AMATRON] {
            settings.set_selected(id, true).unwrap();
        }
        project.set_terminal_settings(settings).unwrap();
        let mut view = Canvas::new(project);
        view.size = vec2(1600.0, 900.0);
        view.view.focus(2);
        view.click_text("Terminals");
        view
    };
    let remove_button = |view: &mut Canvas| {
        let target = PlacementTarget::Primitive {
            parent_id: 2,
            child_index: 0,
        };
        let edit = crate::canvas::edits::CanvasEdit::Remove { target };
        crate::canvas::edits::apply(&mut view.project, "Remove", &[edit]).unwrap();
    };
    // The last terminal is evaluated after the others, one per frame.
    let mut view = start();
    let first_label = view.at_terminal(2, 60.0, 108.0);
    view.click(first_label);
    assert_eq!(view.placement(), Some((2, 1)));
    let mut view = start();
    view.frame(vec![Event::PointerMoved(first_label)]);
    remove_button(&mut view);
    view.press(first_label, true);
    view.press(first_label, false);
    view.settle();
    assert_eq!(selected(&view.project), Some(12));
    assert_ne!(view.placement(), Some((2, 1)), "the label at (20, 200)");

    // The same for a menu that was opened before.
    let mut view = start();
    let first_label = view.at(60.0, 108.0);
    view.frame(vec![Event::PointerMoved(first_label)]);
    for pressed in [true, false] {
        view.frame(vec![Event::PointerButton {
            pos: first_label,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    let shapes = view.settle();
    let entries: Vec<_> = texts(&shapes)
        .into_iter()
        .filter(|(text, _)| text == "Show in design")
        .collect();
    assert_eq!(entries.len(), 2, "toolbar and context menu");
    remove_button(&mut view);
    view.click(entries[1].1.center());
    assert_ne!(view.placement(), Some((2, 1)), "the label at (20, 200)");

    // An object that is gone is not selected.
    let mut view = start();
    let first_label = view.at_terminal(2, 60.0, 108.0);
    view.frame(vec![Event::PointerMoved(first_label)]);
    assert!(view
        .project
        .delete_object_and_placements(ObjectId::new(12).unwrap()));
    view.press(first_label, true);
    view.press(first_label, false);
    view.settle();
    assert_eq!(selected(&view.project), None);
}

#[test]
fn both_canvases_show_the_same_page_of_soft_keys() {
    let mut view = Canvas::new(project_for(&[AGISO]));
    view.view.focus(2);
    let shapes = view.click_text("Terminals");
    find_text(&shapes, "1/2");
    // What selecting an object elsewhere in the editor does. Key 32 is the
    // thirteenth of fourteen.
    view.select(32);
    let materialized = view.project.materialize_shared().unwrap();
    view.canvas
        .navigate_to_object(&view.project, &materialized, 2, 32);
    let shapes = view.settle();
    find_text(&shapes, "2/2");
    let shapes = view.click_text("Previous keys");
    find_text(&shapes, "1/2");
    view.click_text("Next keys");
    let shapes = view.click_text("Design");
    find_text(&shapes, "Softkeys · page 2 / 2");
}

#[test]
fn every_mode_can_be_left_at_every_window_width() {
    let mut view = Canvas::new(project_for(&[AGISO]));
    for width in (600..=2400).step_by(100) {
        view.size.x = width as f32;
        for mode in ["Terminals", "Preview", "Design", "Preview"] {
            view.click_text(mode);
            let shown = view.settle();
            let expected = match mode {
                "Terminals" => "AgIsoVirtualTerminal",
                "Preview" => "Local playback",
                _ => "SNAP",
            };
            assert!(has_text(&shown, expected), "{mode} at {width}");
        }
    }
}

#[test]
fn preview_reacts_where_it_is_drawn() {
    let mut view = Canvas::new(project_for(&[AGISO]));
    view.click_text("Preview");
    // The top left of the mask, just below the toolbar of the preview.
    let shapes = view.settle();
    // Characters are drawn one by one; the first belongs to "Start".
    let label = find_text(&shapes, "S");
    let face = |shapes: &[egui::epaint::ClippedShape]| {
        rectangles(shapes)
            .into_iter()
            .filter(|(rect, ..)| rect.contains_rect(label) && rect.height() < 100.0)
            .collect::<Vec<_>>()
    };
    let released = face(&shapes);
    assert!(!released.is_empty());
    view.press(label.center(), true);
    let pressed = view.frame(vec![]);
    assert_ne!(face(&pressed), released, "drawn as pressed");
    view.press(label.center(), false);
    assert_eq!(face(&view.settle()), released);
    // The same spot in terminal pixels is not on the button.
    view.press(pos2(80.0, 40.0), true);
    let elsewhere = view.frame(vec![]);
    assert_eq!(face(&elsewhere), released);
}

#[test]
fn the_canvas_switches_modes_and_design_selects_the_object() {
    let mut view = Canvas::new(project_for(&[AMATRON]));
    let revision = view.project.revision();
    // Inspect the button first, so returning has to select another object.
    view.select(10);
    let shapes = view.click_text("Terminals");
    assert!(has_text(&shapes, "Amazone AMATRON 3"));
    assert!(!has_text(&shapes, "SNAP"));
    view.select(12);
    let shapes = view.click_text("Show in design");
    assert!(has_text(&shapes, "SNAP"), "back in Design mode");
    assert_eq!(view.placement(), Some((2, 1)));
    let shapes = view.click_text("Preview");
    assert!(has_text(&shapes, "Local playback"));
    let shapes = view.click_text("Terminals");
    assert!(has_text(&shapes, "Amazone AMATRON 3"));
    assert!(!has_text(&shapes, "Local playback"));
    assert_eq!(view.project.revision(), revision);
}
