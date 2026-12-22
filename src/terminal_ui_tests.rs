//! Headless egui tests of the terminal profiles, Compatibility pane and
//! terminal export window. Assertions hold for any adaptation result, so they
//! do not depend on how a design is scaled.

use super::*;
use ag_iso_stack::object_pool::ObjectRef;
use ag_iso_terminal_designer::{
    components::{plan_component_capture, ComponentService},
    default_object,
    terminal::{AdaptationChange, ChangeKind, Exactness, TerminalProfile, TerminalSettings},
};
use designer_settings::show_project_settings;
use terminal_export_ui::TerminalExport;
use terminal_report_ui::{CompatibilityPane, ReportAction};

/// One headless window with the text it painted.
pub struct View {
    ctx: egui::Context,
    size: egui::Vec2,
    time: f64,
    texts: Vec<(String, egui::Rect)>,
}

impl View {
    pub fn new(width: f32, height: f32) -> Self {
        let ctx = egui::Context::default();
        ui_style::install(&ctx);
        ctx.options_mut(|options| options.warn_on_id_clash = true);
        Self {
            ctx,
            size: egui::vec2(width, height),
            time: 0.0,
            texts: Vec::new(),
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>, run: &mut impl FnMut(&mut egui::Ui)) {
        self.time += 0.2;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, run);
        output.textures_delta.clear();
        self.texts.clear();
        for shape in &output.shapes {
            collect_texts(&shape.shape, shape.clip_rect, &mut self.texts);
        }
        for (text, _) in &self.texts {
            assert!(!text.contains(" use of widget ID"), "ID clash: {text}");
        }
    }

    /// Let layout settle and pending evaluations finish.
    fn settle(&mut self, run: &mut impl FnMut(&mut egui::Ui)) {
        for _ in 0..12 {
            self.frame(Vec::new(), run);
        }
    }

    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|(shown, _)| shown.contains(text))
    }

    /// Click the text painted last, which is on top.
    fn click(&mut self, text: &str, run: &mut impl FnMut(&mut egui::Ui)) {
        let position = self
            .texts
            .iter()
            .rfind(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("{text:?} is not shown in {:#?}", self.texts))
            .1
            .center();
        self.frame(vec![egui::Event::PointerMoved(position)], run);
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![button], run);
        }
    }
}

/// Text that is at least partly visible.
fn collect_texts(shape: &egui::Shape, clip: egui::Rect, texts: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::Shape::Text(text) => {
            let rect = text.visual_bounding_rect();
            if clip.contains(rect.center()) {
                texts.push((text.galley.text().to_owned(), rect));
            }
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_texts(shape, clip, texts);
            }
        }
        _ => {}
    }
}

fn object_id(id: u16) -> ObjectId {
    ObjectId::new(id).unwrap()
}

/// A valid 480×480 design with named labels, a button near the bottom right
/// edge and an auxiliary input, which VT2 does not know.
pub fn sample(labels: u16) -> EditorProject {
    let mut pool = ObjectPool::default();
    let add = |object_type, id| {
        let mut object = default_object(object_type);
        object.mut_id().set_value(id).unwrap();
        object
    };
    let place = |id, x, y| ObjectRef {
        id: object_id(id),
        offset: Point { x, y },
    };
    let Object::WorkingSet(mut working_set) = add(ObjectType::WorkingSet, 1) else {
        unreachable!()
    };
    let Object::DataMask(mut mask) = add(ObjectType::DataMask, 2) else {
        unreachable!()
    };
    let Object::Button(mut button) = add(ObjectType::Button, 3) else {
        unreachable!()
    };
    let Object::OutputRectangle(mut icon) = add(ObjectType::OutputRectangle, 4) else {
        unreachable!()
    };
    let Object::AuxiliaryInputType2(mut input) = add(ObjectType::AuxiliaryInputType2, 5) else {
        unreachable!()
    };
    (icon.width, icon.height) = (40, 40);
    icon.line_attributes = object_id(6).into();
    working_set.active_mask = object_id(2);
    working_set.language_codes = vec!["en".into()];
    working_set.object_refs.push(place(4, 5, 5));
    input.object_refs.push(place(4, 5, 5));
    (button.width, button.height) = (120, 60);
    mask.object_refs.push(place(3, 350, 400));
    for index in 0..labels {
        let Object::OutputString(mut label) = add(ObjectType::OutputString, 100 + index) else {
            unreachable!()
        };
        (label.width, label.height) = (120, 16);
        label.font_attributes = object_id(7).into();
        label.value = "Label".into();
        mask.object_refs.push(place(
            100 + index,
            (index * 7 % 350) as i16,
            (index * 11 % 380) as i16,
        ));
        pool.add(Object::OutputString(label));
    }
    pool.add(add(ObjectType::LineAttributes, 6));
    pool.add(add(ObjectType::FontAttributes, 7));
    pool.add(Object::WorkingSet(working_set));
    pool.add(Object::DataMask(mask));
    pool.add(Object::Button(button));
    pool.add(Object::OutputRectangle(icon));
    pool.add(Object::AuxiliaryInputType2(input));
    let mut project = EditorProject::from(pool);
    project.set_design_dimensions(480, (60, 60)).unwrap();
    for (id, name) in [(2, "Main"), (3, "Start"), (5, "Joystick")] {
        assert!(project.rename_object(object_id(id), name.into()));
    }
    project
}

fn compact() -> TerminalProfile {
    TerminalProfile {
        name: "Compact".into(),
        vt_version: 3,
        mask_size: 320,
        designator_width: 60,
        designator_height: 47,
        touchscreen: None,
        font_sizes: None,
    }
}

fn select_targets(project: &mut EditorProject, ids: &[&str]) {
    let mut settings = TerminalSettings::default();
    settings.add(compact()).unwrap();
    for id in ids {
        settings.set_selected(id, true).unwrap();
    }
    project.set_terminal_settings(settings).unwrap();
}

#[test]
fn compatibility_pane_explains_missing_targets_and_offers_them() {
    let mut project = EditorProject::new_pool();
    let mut pane = CompatibilityPane::default();
    let mut view = View::new(300.0, 300.0);
    let mut action = None;
    let mut run = |ui: &mut egui::Ui| action = pane.show(ui, &project).or(action.take());
    view.settle(&mut run);
    assert!(view.shows("No target terminals selected"));
    view.click("Open Project Settings…", &mut run);
    assert_eq!(action.take(), Some(ReportAction::OpenSettings));
    let mut run = |ui: &mut egui::Ui| action = pane.show(ui, &project).or(action.take());
    view.click("Add built-in terminals", &mut run);
    assert_eq!(action.take(), Some(ReportAction::AddBuiltinTargets));

    let pool = project.get_pool().clone();
    terminal_profiles_ui::add_builtin_targets(&mut project).unwrap();
    assert_eq!(project.terminal_settings().targets().len(), 5);
    assert_eq!(project.get_pool(), &pool);
    assert_eq!(
        project.undo_description().as_deref(),
        Some("Change terminals")
    );

    // An empty project is reported, not a crash.
    let mut run = |ui: &mut egui::Ui| {
        pane.show(ui, &project);
    };
    view.settle(&mut run);
    assert!(view.shows("Müller BASIC Terminal"));
    assert!(!view.shows("Checking…"));
}

#[test]
fn compatibility_pane_lists_findings_and_selects_their_objects() {
    let mut project = sample(3);
    select_targets(
        &mut project,
        &["amazone-amatron-3", "agiso-virtual-terminal", "compact"],
    );
    let revision = project.revision();
    let mut pane = CompatibilityPane::default();
    for width in [220.0, 900.0] {
        let mut view = View::new(width, 4000.0);
        let mut action = None;
        let mut run = |ui: &mut egui::Ui| action = pane.show(ui, &project).or(action.take());
        view.settle(&mut run);
        assert!(view.shows("Amazone AMATRON 3"));
        assert!(view.shows("Blocked"), "AUX-N is an error on VT2");
        assert!(view.shows("AuxiliaryInputType2 requires VT3 or later"));
        view.click("Joystick", &mut run);
        assert_eq!(action, Some(ReportAction::SelectObject(5)));
    }
    assert_eq!(project.revision(), revision, "the pane never edits");
}

#[test]
fn compatibility_pane_pages_long_lists() {
    let mut project = sample(300);
    select_targets(&mut project, &["agiso-virtual-terminal", "minimum-vt2"]);
    let mut pane = CompatibilityPane::default();
    let mut view = View::new(900.0, 700.0);
    let mut run = |ui: &mut egui::Ui| {
        pane.show(ui, &project);
    };
    view.settle(&mut run);
    // The unscaled design overflows a 200×200 mask in far more than 100 places.
    view.click("Adapted", &mut run);
    view.settle(&mut run);
    view.click("Unscaled", &mut run);
    view.settle(&mut run);
    assert!(view.shows("showing 1–100"), "{:#?}", view.texts);
    view.click("Next", &mut run);
    view.settle(&mut run);
    assert!(view.shows("showing 101–"), "{:#?}", view.texts);
    // Changing a filter starts at the first page again.
    view.click("Info", &mut run);
    view.settle(&mut run);
    assert!(view.shows("showing 1–100"));
}

#[test]
fn applied_changes_show_values_reason_and_exactness() {
    let mut project = sample(1);
    select_targets(&mut project, &["compact"]);
    let target = project.terminal_settings().targets().remove(0);
    let mut report = project.evaluate_terminal(&target).unwrap().report().clone();
    let change = |id, property: &str, exactness| AdaptationChange {
        object: report
            .objects
            .iter()
            .find(|m| m.object.id == id)
            .unwrap()
            .object
            .clone(),
        property: property.into(),
        original: 480.into(),
        adapted: 320.into(),
        kind: ChangeKind::Geometry,
        exactness,
        reason: format!("Reason for {property}"),
    };
    let changes = vec![
        change(3, "width", Exactness::Exact),
        change(3, "height", Exactness::Approximate),
    ];
    report.changes = changes;
    let mut view = View::new(260.0, 900.0);
    let mut clicked = None;
    let mut run = |ui: &mut egui::Ui| {
        for (index, change) in report.changes.iter().enumerate() {
            ui.push_id(index, |ui| {
                clicked = terminal_report_ui::change_row(ui, &project, &report, change)
                    .or(clicked.take());
            });
        }
    };
    view.settle(&mut run);
    for text in [
        "width: 480 to 320",
        "Reason for height",
        "Exact",
        "Approximate",
        "Geometry",
    ] {
        assert!(view.shows(text), "{text}");
    }
    view.click("Start", &mut run);
    assert_eq!(clicked, Some(3));
}

#[test]
fn findings_select_ordinary_and_component_objects() {
    let mut project = sample(1);
    let plan = plan_component_capture(&project, 3, "Start button".into()).unwrap();
    ComponentService::create_component_from_selection(&mut project, plan, true).unwrap();
    let mut canvas = CanvasState::default();
    let generated = *project.component_object_names().keys().next().unwrap();
    assert!(project
        .get_pool()
        .object_by_id(object_id(generated))
        .is_none());

    assert!(terminal_report_ui::select_object(
        &project,
        &mut canvas,
        generated
    ));
    assert!(project.update_selected());
    assert!(matches!(
        project.editor_selection(),
        Some(EditorSelection::ComponentNode { .. })
    ));
    assert!(terminal_report_ui::select_object(
        &project,
        &mut canvas,
        100
    ));
    assert!(project.update_selected());
    assert_eq!(
        project.editor_selection(),
        Some(EditorSelection::PrimitiveObject(100))
    );

    // Nothing is selected for an object that is gone.
    assert!(!terminal_report_ui::select_object(
        &project,
        &mut canvas,
        9999
    ));
    assert!(!project.update_selected());
}

#[test]
fn project_settings_keep_their_buttons_on_small_screens() {
    let mut project = sample(1);
    select_targets(&mut project, &["compact"]);
    let mut preferences = AppPreferences::default();
    for (width, height) in [(600.0, 440.0), (1280.0, 800.0)] {
        let (mut open, mut draft, mut error) = (true, None, None);
        let mut view = View::new(width, height);
        let mut run = |ui: &mut egui::Ui| {
            show_project_settings(
                ui.ctx(),
                &mut open,
                Some(&mut project),
                &mut preferences,
                &mut draft,
                &mut error,
            );
        };
        view.settle(&mut run);
        let apply = view.texts.iter().find(|(text, _)| text == "Apply");
        // The window margin and button padding stay on the screen as well.
        assert!(
            apply.is_some_and(|(_, rect)| rect.bottom() + 16.0 <= height),
            "{width}×{height}: {apply:?}"
        );
    }
}

#[test]
fn project_settings_edit_apply_and_cancel_terminals() {
    let mut project = sample(1);
    let mut open = true;
    let mut preferences = AppPreferences::default();
    let mut draft = None;
    let mut error = None;
    let mut view = View::new(1000.0, 800.0);
    fn reveal(draft: &mut Option<DimensionsDraft>) {
        if let Some(draft) = draft {
            draft.reveal_terminals = true;
        }
    }
    let mut run = |ui: &mut egui::Ui| {
        reveal(&mut draft);
        show_project_settings(
            ui.ctx(),
            &mut open,
            Some(&mut project),
            &mut preferences,
            &mut draft,
            &mut error,
        );
    };
    view.settle(&mut run);
    view.click("Add terminal", &mut run);
    view.settle(&mut run);
    assert!(
        view.shows("Touchscreen"),
        "a new terminal opens for editing"
    );
    view.click("320", &mut run);
    view.click("Müller BASIC Terminal", &mut run);
    view.settle(&mut run);
    view.click("Apply", &mut run);
    assert_eq!(error, None);
    assert!(!open);
    let settings = project.terminal_settings();
    assert_eq!(settings.selected, ["mueller-basic"]);
    assert_eq!(settings.custom.len(), 1);
    let added = &settings.custom[0];
    assert_eq!(
        (added.name.as_str(), added.mask_size),
        ("New terminal", 320)
    );
    assert_eq!((added.touchscreen, &added.font_sizes), (None, &None));

    // Cancel drops the draft.
    let saved = settings.clone();
    open = true;
    draft = None;
    let mut run = |ui: &mut egui::Ui| {
        reveal(&mut draft);
        show_project_settings(
            ui.ctx(),
            &mut open,
            Some(&mut project),
            &mut preferences,
            &mut draft,
            &mut error,
        );
    };
    view.settle(&mut run);
    view.click("Delete", &mut run);
    view.settle(&mut run);
    assert!(!view.shows("New terminal"));
    view.click("Cancel", &mut run);
    assert_eq!(project.terminal_settings(), &saved);
}

#[test]
fn export_window_preselects_targets_and_reports_blocked_terminals() {
    let mut project = sample(1);
    select_targets(&mut project, &["minimum-vt2"]);
    let mut export = TerminalExport::default();
    let mut view = View::new(900.0, 800.0);
    let mut chosen = None;
    let mut run = |ui: &mut egui::Ui| chosen = export.show(ui.ctx(), &project).or(chosen.take());
    view.settle(&mut run);
    assert!(view.texts.is_empty(), "closed until opened");
    drop(run);

    export.open(&project);
    let mut run = |ui: &mut egui::Ui| chosen = export.show(ui.ctx(), &project).or(chosen.take());
    view.settle(&mut run);
    assert!(view.shows("ordinary Export IOP… are not affected"));
    assert!(view.shows("Joystick: "), "the blocking object is named");
    assert!(view.shows("1 terminal chosen, all blocked"));
    // The target comes first; ticking another terminal moves nothing.
    let order = |view: &View| {
        let names = ["Minimum VT2", "AgIsoVirtualTerminal"];
        let top = |name| {
            view.texts
                .iter()
                .find(|(text, _)| text == name)
                .unwrap()
                .1
                .top()
        };
        names.map(|name| top(name) as i32)
    };
    let before = order(&view);
    assert!(before.is_sorted(), "{before:?}");
    view.click("AgIsoVirtualTerminal", &mut run);
    view.settle(&mut run);
    assert!(view.shows("2 terminals chosen. 1 is blocked"));
    assert_eq!(order(&view), before);
    view.click("Export ZIP…", &mut run);
    let ids: Vec<_> = chosen.take().unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["minimum-vt2", "agiso-virtual-terminal"]);

    // Without a choice there is nothing to export.
    let mut run = |ui: &mut egui::Ui| chosen = export.show(ui.ctx(), &project).or(chosen.take());
    view.click("AgIsoVirtualTerminal", &mut run);
    view.settle(&mut run);
    view.click("Minimum VT2", &mut run);
    view.settle(&mut run);
    view.click("Export ZIP…", &mut run);
    assert!(chosen.is_none());
    assert_eq!(
        project.terminal_settings().selected,
        ["minimum-vt2"],
        "choosing here does not change the targets"
    );
}

#[test]
fn export_window_opens_for_an_empty_project() {
    let project = EditorProject::new_pool();
    let mut export = TerminalExport::default();
    export.open(&project);
    let mut view = View::new(320.0, 440.0);
    let mut run = |ui: &mut egui::Ui| {
        assert!(export.show(ui.ctx(), &project).is_none());
    };
    view.settle(&mut run);
    assert!(view.shows("Export ZIP…"));
    assert!(view.shows("No terminals chosen."));
}
