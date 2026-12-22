//! Read-only comparison of the design on several terminals side by side.
//!
//! Every terminal shows the focused mask with its soft keys, or all
//! designators, at its own dimensions: as an unchanged upload, adapted by
//! [`crate::terminal`], or both. The view borrows the project immutably. It
//! changes the selection and the focused mask, never the design.

mod arrange;
mod details;
mod findings;
#[cfg(test)]
mod tests;

use super::{
    geometry::{self, Area, SceneItem, Surface},
    softkeys::{self, SlotContent, SoftKeys},
    stage, MaskViewState,
};
use crate::{
    terminal::{
        DesignStage, ObjectIdentity, TerminalEntry, TerminalEvaluation, TerminalReport,
        TerminalSettings,
    },
    EditorProject, ValidationSeverity,
};
use ag_iso_stack::object_pool::{object::Object, ObjectId, ObjectPool};
use arrange::{Arrangement, Column, Content, Metrics, PlacedColumn};
use egui::{emath::TSTransform, vec2, Pos2, Rect, Sense, Stroke, Vec2};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// Space around the terminals inside the scrolled area.
const PADDING: f32 = 16.0;
/// Pointer distance in points at which a thin object is still hit.
const HIT_MARGIN: f32 = 3.0;
/// Findings listed in a tooltip before the rest is only counted.
const TOOLTIP_FINDINGS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Unscaled,
    Adapted,
    Both,
}

impl Shown {
    fn stages(self) -> &'static [DesignStage] {
        match self {
            Self::Unscaled => &[DesignStage::Unscaled],
            Self::Adapted => &[DesignStage::Adapted],
            Self::Both => &[DesignStage::Unscaled, DesignStage::Adapted],
        }
    }
}

/// View choices and held evaluations. Nothing here is saved.
pub(super) struct TerminalComparison {
    shown: Shown,
    designators: bool,
    highlight: bool,
    /// Points per terminal pixel, the same for all terminals; `None` fits.
    zoom: Option<f32>,
    /// Terminals shown or hidden here, unlike the project's targets.
    overrides: BTreeMap<String, bool>,
    /// The targets `overrides` belongs to.
    targets: Vec<String>,
    /// The mask to show and the page of its soft keys, as on the design canvas.
    mask: Option<u16>,
    page: usize,
    evaluations: HashMap<String, Held>,
    /// Heights of the details below each terminal, measured while shown.
    details: HashMap<String, f32>,
    /// The previous frame, to keep the same pixel in view while zooming.
    arrangement: Option<Arrangement>,
    offset: Vec2,
    /// Scroll to the first terminal, because the contents were replaced.
    to_top: bool,
    /// The object under the last right click.
    menu_object: Option<Picked>,
}

/// The state of a project that a picture shows.
pub(super) type State = (uuid::Uuid, crate::ProjectRevision);

pub(super) fn state(project: &EditorProject) -> State {
    (project.ui_session_id(), project.revision())
}

/// An evaluation together with the state it was made for.
#[derive(Clone)]
struct Held {
    state: State,
    terminal: TerminalEntry,
    result: Result<Arc<TerminalEvaluation>, String>,
}

impl Default for TerminalComparison {
    fn default() -> Self {
        Self {
            shown: Shown::Both,
            designators: false,
            highlight: true,
            zoom: None,
            overrides: BTreeMap::new(),
            targets: Vec::new(),
            mask: None,
            page: 0,
            evaluations: HashMap::new(),
            details: HashMap::new(),
            arrangement: None,
            offset: Vec2::ZERO,
            to_top: false,
            menu_object: None,
        }
    }
}

/// What every terminal in a frame shows.
struct Scene<'a> {
    project: &'a EditorProject,
    /// The focused mask, or `None` while designators are shown.
    root: Option<u16>,
    /// Working Set, Keys and auxiliary objects of the gallery.
    designators: &'a [u16],
    gallery_columns: usize,
    zoom: f32,
    /// Scene paths of the placements selected on the design canvas.
    selected: &'a [Vec<usize>],
}

/// An object the user picked, and where it is on the shown mask.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picked {
    pub object: u16,
    /// Its path in the scene of the design canvas; `None` among designators.
    pub path: Option<Vec<usize>>,
    /// The state of the project that `path` belongs to.
    pub state: State,
}

/// What the design canvas has to follow after a frame.
pub(super) struct Outcome {
    /// The page of the soft keys.
    pub page: usize,
    pub picked: Option<Picked>,
    /// Continue in Design mode with the picked object, or the selected one.
    pub show_in_design: bool,
}

/// What the user asked for by clicking inside a stage.
#[derive(Default)]
struct Clicked {
    page: Option<usize>,
    select: Option<Picked>,
    show_in_design: Option<Picked>,
}

impl TerminalComparison {
    /// Drop held results when the view closes; view choices stay.
    pub fn close(&mut self) {
        self.evaluations.clear();
        self.arrangement = None;
    }

    /// Show the view at a page of the soft keys, with the placements selected
    /// on the design canvas.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        project: &EditorProject,
        pool: &ObjectPool,
        view: &mut MaskViewState,
        page: usize,
        selected: &[Vec<usize>],
    ) -> Outcome {
        let terminals = self.terminals(project.terminal_settings());
        self.mask = focused_mask(pool, view);
        self.page = page;
        let mut show_in_design = false;
        ui.horizontal_wrapped(|ui| {
            self.mask_choice(ui, project, pool, view);
            self.toolbar(ui, project, &terminals);
            self.page_choice(ui, project, pool);
            if ui
                .add_enabled(
                    project.get_mut_selected().get().0.is_some(),
                    egui::Button::new("Show in design"),
                )
                .on_hover_text("Open the selected object on the design canvas")
                .on_disabled_hover_text("Click an object below to select it.")
                .clicked()
            {
                show_in_design = true;
            }
        });
        if project.terminal_settings().selected.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(
                    "No target terminals are selected in Project Settings. \
                     Choose the terminals to compare here:",
                );
                self.terminal_choice(ui, &terminals);
            });
        }

        let viewport = ui.available_rect_before_wrap();
        let shown: Vec<_> = terminals
            .into_iter()
            .filter_map(|(terminal, shown)| shown.then_some(terminal))
            .collect();
        self.evaluations
            .retain(|id, _| shown.iter().any(|terminal| terminal.id == *id));
        let designators = if self.designators {
            designators(pool)
        } else {
            Vec::new()
        };
        let root = self.mask.filter(|_| !self.designators);
        if let Some(hint) = if shown.is_empty() {
            Some("Choose at least one terminal.")
        } else if self.designators && designators.is_empty() {
            Some("The project has no Working Set, keys or auxiliary objects.")
        } else if !self.designators && root.is_none() {
            Some("The project has no data or alarm mask.")
        } else {
            None
        } {
            self.arrangement = None;
            ui.centered_and_justified(|ui| ui.weak(hint));
            return Outcome {
                page: self.page,
                picked: None,
                show_in_design,
            };
        }

        let gallery_columns =
            arrange::gallery_columns(designators.len(), shown.len(), available(ui, viewport).x);
        let contents: Vec<_> = shown
            .iter()
            .map(|terminal| match root {
                Some(root) => {
                    let keys = self.soft_keys(project, pool, root, terminal);
                    let mask = Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::splat(terminal.profile.mask_size.into()),
                    );
                    let bounds = if keys.rect.is_positive() {
                        mask.union(keys.rect)
                    } else {
                        mask
                    };
                    Content::Mask(bounds.size())
                }
                None => Content::Gallery {
                    count: designators.len(),
                    columns: gallery_columns,
                    designator: size(terminal.profile.designator()),
                },
            })
            .collect();
        protect_selection(ui, viewport);
        let (arrangement, offset) = self.arrange(ui, viewport, &shown, &contents);
        let scene = Scene {
            project,
            root,
            designators: &designators,
            gallery_columns,
            zoom: arrangement.zoom,
            selected,
        };
        ui.painter()
            .rect_filled(viewport, 0.0, ui.visuals().faint_bg_color);
        let mut clicked = Clicked::default();
        let mut area = egui::ScrollArea::both()
            .id_salt("terminal_comparison")
            .auto_shrink(false)
            .scroll_source(egui::scroll_area::ScrollSource::ALL);
        if let Some(offset) = offset {
            area = area.scroll_offset(offset);
        }
        let output = area.show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(
                arrangement.size + Vec2::splat(2.0 * PADDING),
                Sense::hover(),
            );
            let origin = rect.min.to_vec2() + Vec2::splat(PADDING);
            // Evaluating takes a while for large pools: at most one terminal
            // per frame, and none that is scrolled out of view.
            let mut may_evaluate = true;
            for (terminal, column) in shown.iter().zip(&arrangement.columns) {
                if !ui.is_rect_visible(column.rect().translate(origin)) {
                    continue;
                }
                let evaluation = self.evaluation(ui, project, terminal, &mut may_evaluate);
                self.terminal(
                    ui,
                    &scene,
                    terminal,
                    evaluation.as_ref(),
                    column,
                    origin,
                    &mut clicked,
                );
            }
        });
        self.offset = output.state.offset;
        self.arrangement = Some(arrangement);

        show_in_design |= clicked.show_in_design.is_some();
        Outcome {
            page: clicked.page.unwrap_or(self.page),
            picked: clicked.show_in_design.or(clicked.select),
            show_in_design,
        }
    }

    /// Every terminal profile, targets first, and whether it is shown.
    /// Without targets the measured terminals and the project's own are; the
    /// ISO minimums repeat dimensions already among them.
    fn terminals(&mut self, settings: &TerminalSettings) -> Vec<(TerminalEntry, bool)> {
        if self.targets != settings.selected {
            self.targets.clone_from(&settings.selected);
            self.overrides.clear();
        }
        settings
            .targets_first()
            .into_iter()
            .map(|entry| {
                let default = if settings.selected.is_empty() {
                    !entry.builtin || entry.profile.touchscreen.is_some()
                } else {
                    settings.is_selected(&entry.id)
                };
                let shown = self.overrides.get(&entry.id).copied().unwrap_or(default);
                (entry, shown)
            })
            .collect()
    }

    fn terminal_choice(&mut self, ui: &mut egui::Ui, terminals: &[(TerminalEntry, bool)]) {
        for (terminal, shown) in terminals {
            let mut shown = *shown;
            if ui.checkbox(&mut shown, &terminal.profile.name).changed() {
                self.overrides.insert(terminal.id.clone(), shown);
            }
        }
    }

    fn mask_choice(
        &self,
        ui: &mut egui::Ui,
        project: &EditorProject,
        pool: &ObjectPool,
        view: &mut MaskViewState,
    ) {
        let name = |id| object(pool, id).map(|object| project.object_display_name(object));
        ui.add_enabled_ui(!self.designators, |ui| {
            egui::ComboBox::from_id_salt("terminal_comparison_mask")
                .selected_text(self.mask.and_then(name).unwrap_or_else(|| "No mask".into()))
                .show_ui(ui, |ui| {
                    for id in masks(pool) {
                        if ui
                            .selectable_label(self.mask == Some(id), name(id).unwrap_or_default())
                            .clicked()
                        {
                            view.focus(id);
                        }
                    }
                });
        });
    }

    fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        project: &EditorProject,
        terminals: &[(TerminalEntry, bool)],
    ) {
        self.to_top |= ui
            .checkbox(&mut self.designators, "Designators")
            .on_hover_text(
                "Show the Working Set, every key and every auxiliary object instead of the mask",
            )
            .changed();
        ui.separator();
        for (shown, label, hint) in [
            (
                Shown::Unscaled,
                "Unscaled",
                "The design uploaded without changes, cut off where the terminal ends",
            ),
            (
                Shown::Adapted,
                "Adapted",
                "The design scaled and converted for each terminal, as it is exported for it",
            ),
            (Shown::Both, "Both", "Unscaled above adapted"),
        ] {
            ui.selectable_value(&mut self.shown, shown, label)
                .on_hover_text(hint);
        }
        ui.separator();
        ui.checkbox(&mut self.highlight, "Findings")
            .on_hover_text("Outline objects with errors or warnings on a terminal");
        ui.separator();
        if ui
            .selectable_label(self.zoom.is_none(), "Fit")
            .on_hover_text("Show all terminals as large as possible")
            .clicked()
        {
            self.zoom = None;
        }
        if ui
            .selectable_label(self.zoom == Some(1.0), "1:1")
            .on_hover_text("Native pixels: one terminal pixel per point")
            .clicked()
        {
            self.zoom = Some(1.0);
        }
        let mut percent = self.current_zoom() * 100.0;
        if ui
            .add(
                egui::Slider::new(
                    &mut percent,
                    arrange::MIN_ZOOM * 100.0..=arrange::MAX_ZOOM * 100.0,
                )
                .logarithmic(true)
                // Limiting the decimals would round the fitted zoom.
                .custom_formatter(|percent, _| format!("{percent:.0}"))
                .suffix("%"),
            )
            .on_hover_text("Zoom all terminals. Also Ctrl and the mouse wheel; drag to pan")
            .changed()
        {
            self.zoom = Some(percent / 100.0);
        }
        if !project.terminal_settings().selected.is_empty() {
            let count = terminals.iter().filter(|(_, shown)| *shown).count();
            egui::containers::menu::MenuButton::new(format!("Terminals ({count})"))
                .config(
                    egui::containers::menu::MenuConfig::new()
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                )
                .ui(ui, |ui| {
                    ui.weak("Only for this view. Targets are set in Project Settings.");
                    self.terminal_choice(ui, terminals);
                });
        }
    }

    /// Page buttons for soft keys that do not fit the terminal at once.
    fn page_choice(&mut self, ui: &mut egui::Ui, project: &EditorProject, pool: &ObjectPool) {
        let Some(root) = self.mask.filter(|_| !self.designators) else {
            return;
        };
        let keys = softkeys::build(project, pool, root, self.page);
        self.page = keys.page;
        if let Some(error) = &keys.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if keys.pages < 2 {
            return;
        }
        if ui
            .add_enabled(keys.page > 0, egui::Button::new("Previous keys"))
            .clicked()
        {
            self.page -= 1;
        }
        ui.label(format!("{}/{}", keys.page + 1, keys.pages));
        if ui
            .add_enabled(keys.page + 1 < keys.pages, egui::Button::new("Next keys"))
            .clicked()
        {
            self.page += 1;
        }
    }

    fn current_zoom(&self) -> f32 {
        self.zoom
            .or_else(|| self.arrangement.as_ref().map(|last| last.zoom))
            .unwrap_or(1.0)
    }

    fn soft_keys(
        &self,
        project: &EditorProject,
        pool: &ObjectPool,
        root: u16,
        terminal: &TerminalEntry,
    ) -> SoftKeys {
        softkeys::build_with_settings(
            pool,
            root,
            self.page,
            terminal.profile.mask_size,
            terminal.profile.designator(),
            project.soft_key_layout(),
            project.object_id_format(),
        )
    }

    /// Place the terminals for this frame. Also returns the scroll offset
    /// that keeps the zoomed spot in place when the zoom changed. A view that
    /// is not scrolled stays that way, so the first heading remains visible.
    fn arrange(
        &mut self,
        ui: &egui::Ui,
        viewport: Rect,
        shown: &[TerminalEntry],
        contents: &[Content],
    ) -> (Arrangement, Option<Vec2>) {
        let row = ui.text_style_height(&egui::TextStyle::Body);
        let metrics = Metrics {
            caption: 3.0 * row + 12.0,
            stage_label: row + 8.0,
        };
        let collapsed = ui.spacing().interact_size.y;
        let mut columns: Vec<_> = contents
            .iter()
            .map(|content| Column {
                stages: vec![*content; self.shown.stages().len()],
                details: collapsed,
            })
            .collect();
        // Opened details scroll; they do not shrink the terminals.
        let (per_row, fitted) = arrange::fit(&columns, metrics, available(ui, viewport));
        for (column, terminal) in columns.iter_mut().zip(shown) {
            column.details = self.details.get(&terminal.id).copied().unwrap_or(collapsed);
        }

        let pointer = ui
            .rect_contains_pointer(viewport)
            .then(|| ui.input(|input| input.pointer.hover_pos()))
            .flatten();
        let wheel = ui.input(|input| input.zoom_delta());
        let wheel = if pointer.is_some() { wheel } else { 1.0 };
        if wheel != 1.0 {
            let current = self.zoom.unwrap_or(fitted);
            self.zoom = Some((current * wheel).clamp(arrange::MIN_ZOOM, arrange::MAX_ZOOM));
        }
        let zoom = self.zoom.unwrap_or(fitted);
        let arrangement = arrange::arrange(&columns, per_row, metrics, zoom);
        if std::mem::take(&mut self.to_top) {
            return (arrangement, Some(Vec2::ZERO));
        }
        let offset = self
            .arrangement
            .as_ref()
            .filter(|before| before.zoom != zoom)
            .map(|before| {
                if wheel == 1.0 && self.offset == Vec2::ZERO {
                    return Vec2::ZERO;
                }
                let anchor = if wheel != 1.0 { pointer } else { None };
                let anchor = anchor.unwrap_or(viewport.center()) - viewport.min;
                let padding = Vec2::splat(PADDING);
                let point = (self.offset + anchor - padding).to_pos2();
                let moved = arrange::follow(point, before, &arrangement);
                (moved.to_vec2() + padding - anchor).max(Vec2::ZERO)
            });
        (arrangement, offset)
    }

    /// The evaluation to show for a terminal. While others are evaluated, one
    /// of an earlier project state stays visible; `None` means not yet.
    fn evaluation(
        &mut self,
        ui: &egui::Ui,
        project: &EditorProject,
        terminal: &TerminalEntry,
        may_evaluate: &mut bool,
    ) -> Option<Held> {
        let state = state(project);
        let held = self
            .evaluations
            .get(&terminal.id)
            .filter(|held| held.terminal == *terminal && held.state.0 == state.0);
        if held.is_none_or(|held| held.state != state) && !std::mem::take(may_evaluate) {
            ui.ctx().request_repaint();
            return held.cloned();
        }
        // The project keeps the result until its state changes.
        let result = project
            .evaluate_terminal(terminal)
            .map_err(|error| error.to_string());
        let held = Held {
            state,
            terminal: terminal.clone(),
            result,
        };
        self.evaluations.insert(terminal.id.clone(), held.clone());
        Some(held)
    }

    /// Caption, stages and details of one terminal.
    #[allow(clippy::too_many_arguments)]
    fn terminal(
        &mut self,
        ui: &mut egui::Ui,
        scene: &Scene,
        terminal: &TerminalEntry,
        held: Option<&Held>,
        column: &PlacedColumn,
        origin: Vec2,
        clicked: &mut Clicked,
    ) {
        let evaluated = held.and_then(|held| held.result.as_ref().ok());
        let child = |ui: &mut egui::Ui, part: &str, rect: Rect| {
            ui.new_child(
                egui::UiBuilder::new()
                    .id_salt((terminal.id.as_str(), part))
                    .max_rect(rect),
            )
        };
        let caption_rect = column.caption.translate(origin);
        caption(
            &mut child(ui, "caption", caption_rect),
            terminal,
            evaluated.map(|evaluation| evaluation.report()),
        );
        for (stage, placed) in self.shown.stages().iter().zip(&column.stages) {
            let part = stage_name(*stage);
            let content = placed.content.translate(origin);
            let mut label = child(ui, part, placed.label.translate(origin));
            label.set_max_width(placed.label.width());
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt((terminal.id.as_str(), part, "content"))
                    .max_rect(content),
            );
            match held.map(|held| (held.state, &held.result)) {
                Some((state, Ok(evaluation))) => self.stage(
                    &mut body, &mut label, scene, evaluation, state, *stage, clicked,
                ),
                Some((_, Err(error))) => {
                    label.strong(part);
                    body.set_max_width(column.caption.width());
                    crate::ui_style::error_text(&mut body, error);
                }
                None => {
                    label.strong(part);
                    body.painter().rect_stroke(
                        content,
                        0.0,
                        body.visuals().widgets.noninteractive.bg_stroke,
                        egui::StrokeKind::Inside,
                    );
                    body.centered_and_justified(|ui| ui.weak("Evaluating…"));
                }
            }
        }
        if let Some(evaluation) = evaluated {
            let mut body = child(ui, "details", column.details.translate(origin));
            egui::CollapsingHeader::new("Details")
                .id_salt("details")
                .icon(crate::ui_style::collapsing_icon)
                .show(&mut body, |ui| {
                    details::show(ui, evaluation, |identity| {
                        object_name(scene.project, evaluation.unscaled_pool(), identity)
                    });
                });
            let height = body.min_rect().height();
            let previous = self.details.insert(terminal.id.clone(), height);
            if previous.is_none_or(|previous| (previous - height).abs() > 0.5) {
                ui.ctx().request_repaint();
            }
        }
    }

    /// One pool on one terminal, with its label, outlines and interaction.
    #[allow(clippy::too_many_arguments)]
    fn stage(
        &mut self,
        ui: &mut egui::Ui,
        label: &mut egui::Ui,
        scene: &Scene,
        evaluation: &TerminalEvaluation,
        state: State,
        design_stage: DesignStage,
        clicked: &mut Clicked,
    ) {
        let report = evaluation.report();
        let pool: &ObjectPool = match design_stage {
            DesignStage::Unscaled => evaluation.unscaled_pool(),
            DesignStage::Adapted => evaluation.adapted_pool(),
        };
        let surface = Surface {
            pool,
            mask_size: report.terminal.mask_size,
            soft_key_size: report.terminal.designator(),
            version: report.terminal.vt_version(),
        };
        let content = ui.max_rect();
        let viewport = ui.clip_rect();
        let transform = TSTransform::new(content.min.to_vec2(), scene.zoom);
        let name = |identity: &ObjectIdentity| object_name(scene.project, pool, identity);
        // Where each area is on the design canvas.
        let mut places = Vec::new();
        let (areas, keys) = match scene.root {
            Some(root) => {
                let keys = softkeys::build_with_settings(
                    pool,
                    root,
                    self.page,
                    surface.mask_size,
                    surface.soft_key_size,
                    scene.project.soft_key_layout(),
                    scene.project.object_id_format(),
                );
                stage::paint_mask(ui, surface, root, viewport, transform, &keys);
                let areas = mask_areas(surface, root, &keys);
                let (areas, paths): (Vec<_>, Vec<_>) = areas.into_iter().unzip();
                places = paths;
                (areas, Some(keys))
            }
            None => {
                let areas = gallery_areas(surface, scene);
                for area in &areas {
                    paint_tile(
                        ui,
                        surface,
                        area,
                        transform,
                        &name(&identity(report, area.object_id)),
                    );
                }
                (areas, None)
            }
        };
        let items = geometry::placed_objects(surface, &areas);
        let path = |item: usize| {
            let (area, below) = items[item].path.split_first()?;
            Some([places.get(*area)?, below].concat())
        };
        let highlights = if self.highlight {
            findings::highlights(&items, pool, &report.diagnostics, design_stage)
        } else {
            Vec::new()
        };

        let response = ui.interact(content, ui.id().with("stage"), Sense::click());
        let pointer = response
            .hover_pos()
            .map(|pos| transform.inverse() * pos)
            .filter(|_| !response.context_menu_opened());
        let slot = pointer.and_then(|pos| {
            let keys = keys.as_ref()?;
            keys.slots.iter().find(|slot| slot.rect.contains(pos))
        });
        // Nothing else is in the keys that turn the page, but the contents of
        // the key beside them can be within the margin.
        let turns_page = slot.is_some_and(|slot| {
            use softkeys::SlotContent::{Next, Previous};
            matches!(slot.content, Previous | Next)
        });
        let margin = if turns_page {
            0.0
        } else {
            HIT_MARGIN / scene.zoom
        };
        let hovered = pointer.and_then(|pos| {
            findings::topmost(
                highlights.iter().filter_map(|highlight| {
                    Some((highlight, findings::visible_rect(&items[highlight.item])?))
                }),
                pos,
                margin,
            )
        });
        self.paint_outlines(ui, scene, &items, path, &highlights, hovered, transform);

        let page = slot.and_then(|slot| keys.as_ref()?.page_after(&slot.content));
        let target = hovered
            .map(|highlight| (highlight.item, highlight.object_id))
            .or_else(|| {
                let item = object_at(&items, &areas, pointer?, margin)?;
                Some((item, items[item].selection_id))
            })
            .map(|(item, object)| Picked {
                object,
                path: path(item),
                state,
            });
        if target.is_some() || page.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            clicked.page = clicked.page.or(page);
            clicked.select = clicked.select.take().or(target);
        } else if response.secondary_clicked() {
            self.menu_object = target;
        }
        if let Some(highlight) = hovered {
            let item = &items[highlight.item];
            response.clone().on_hover_ui_at_pointer(|ui| {
                findings_tooltip(ui, highlight, item, report, name);
            });
        }
        response.context_menu(|ui| match &self.menu_object {
            Some(picked) => {
                ui.strong(name(&identity(report, picked.object)));
                if ui.button("Show in design").clicked() {
                    clicked.show_in_design = Some(picked.clone());
                    ui.close();
                }
            }
            None => {
                ui.weak("No object here");
            }
        });

        let cut_off: Vec<_> = findings::cut_off(&items)
            .into_iter()
            .map(|index| Picked {
                object: items[index].selection_id,
                path: path(index),
                state,
            })
            .collect();
        stage_label(
            label,
            design_stage,
            report,
            &cut_off,
            |id| name(&identity(report, id)),
            &mut clicked.select,
        );
    }

    /// Outline findings by severity and the selected object.
    #[allow(clippy::too_many_arguments)]
    fn paint_outlines(
        &self,
        ui: &egui::Ui,
        scene: &Scene,
        items: &[SceneItem],
        path: impl Fn(usize) -> Option<Vec<usize>>,
        highlights: &[findings::Highlight],
        hovered: Option<&findings::Highlight>,
        transform: TSTransform,
    ) {
        let visuals = ui.visuals();
        let outline = |item: &SceneItem, width: f32, colour, gap: f32| {
            let Some(rect) = findings::visible_rect(item) else {
                return;
            };
            let rect = transform * rect;
            // Lines and objects without a size still need something to hit.
            let rect = Rect::from_center_size(rect.center(), rect.size().max(Vec2::splat(4.0)));
            ui.painter().rect_stroke(
                rect.expand(gap),
                0.0,
                Stroke::new(width, colour),
                egui::StrokeKind::Outside,
            );
        };
        for highlight in highlights {
            let colour = if highlight.is_error() {
                visuals.error_fg_color
            } else {
                visuals.warn_fg_color
            };
            let is_hovered = hovered.is_some_and(|hovered| hovered.item == highlight.item);
            let width = if is_hovered { 3.0 } else { 1.5 };
            outline(&items[highlight.item], width, colour, 0.0);
        }
        let selected = scene.project.get_mut_selected().get().0;
        // Of an object placed more than once, only the selected placement. An
        // object of a component is selected below the instance's placement.
        let is_selected = |index| match path(index) {
            Some(path) if !scene.selected.is_empty() => {
                scene.selected.iter().any(|place| path.starts_with(place))
            }
            _ => true,
        };
        for (index, item) in items.iter().enumerate() {
            let ids = [item.object_id, item.selection_id];
            if selected.is_some_and(|id| ids.contains(&id.value())) && is_selected(index) {
                outline(item, 1.5, visuals.selection.stroke.color, 3.0);
            }
        }
    }
}

/// Name, dimensions and export readiness of a terminal.
fn caption(ui: &mut egui::Ui, terminal: &TerminalEntry, report: Option<&TerminalReport>) {
    ui.spacing_mut().item_spacing.y = 2.0;
    let line = |ui: &mut egui::Ui, text: egui::RichText| {
        ui.add(egui::Label::new(text).truncate());
    };
    let profile = &terminal.profile;
    line(ui, egui::RichText::new(&profile.name).strong());
    let (width, height) = profile.designator();
    let mask = profile.mask_size;
    line(
        ui,
        egui::RichText::new(format!(
            "VT{} · mask {mask}×{mask} · keys {width}×{height}",
            profile.vt_version
        ))
        .weak(),
    );
    let Some(report) = report else {
        return;
    };
    let errors = report
        .diagnostics
        .iter()
        .filter(|finding| finding.blocks_export())
        .count();
    if report.export_ready {
        line(ui, egui::RichText::new("Ready for export"));
    } else {
        let text = format!("Export blocked by {}", counted(errors, "error"));
        line(
            ui,
            egui::RichText::new(text).color(ui.visuals().error_fg_color),
        );
    }
}

/// Which pool is shown, what is wrong with it, and what cannot be seen.
fn stage_label(
    ui: &mut egui::Ui,
    stage: DesignStage,
    report: &TerminalReport,
    cut_off: &[Picked],
    name: impl Fn(u16) -> String,
    select: &mut Option<Picked>,
) {
    let count = |severity| {
        report
            .diagnostics
            .iter()
            .filter(|finding| finding.stage == stage && finding.severity == severity)
            .count()
    };
    let (errors, warnings) = (
        count(ValidationSeverity::Error),
        count(ValidationSeverity::Warning),
    );
    let (error_colour, warning_colour) = (ui.visuals().error_fg_color, ui.visuals().warn_fg_color);
    let small = |text: String| egui::RichText::new(text).small();
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.strong(stage_name(stage));
        let hint = "Findings in the whole project on this terminal";
        if errors > 0 {
            ui.colored_label(error_colour, small(counted(errors, "error")))
                .on_hover_text(hint);
        }
        if warnings > 0 {
            ui.colored_label(warning_colour, small(counted(warnings, "warning")))
                .on_hover_text(hint);
        }
        if errors + warnings == 0 {
            ui.weak(small("No errors or warnings".into()))
                .on_hover_text(hint);
        }
        if !cut_off.is_empty() {
            let link = ui
                .link(small(format!("{} cut off", cut_off.len())))
                .on_hover_text("Objects entirely outside the visible area");
            egui::Popup::menu(&link).show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for picked in cut_off {
                            if ui.button(name(picked.object)).clicked() {
                                *select = Some(picked.clone());
                            }
                        }
                    });
            });
        }
    });
}

fn findings_tooltip(
    ui: &mut egui::Ui,
    highlight: &findings::Highlight,
    item: &SceneItem,
    report: &TerminalReport,
    name: impl Fn(&ObjectIdentity) -> String,
) {
    ui.set_max_width(360.0);
    ui.strong(name(&identity(report, item.selection_id)));
    for finding in highlight.findings.iter().take(TOOLTIP_FINDINGS) {
        let colour = if finding.severity == ValidationSeverity::Error {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().warn_fg_color
        };
        // Findings about a font or an alias say which object they mean.
        let message = match finding.objects.first() {
            Some(object) if ![item.object_id, item.selection_id].contains(&object.id) => {
                format!("{}: {}", name(object), finding.message)
            }
            _ => finding.message.clone(),
        };
        ui.colored_label(colour, message);
        if !finding.guidance.is_empty() {
            ui.weak(&finding.guidance);
        }
    }
    let more = highlight.findings.len().saturating_sub(TOOLTIP_FINDINGS);
    if more > 0 {
        ui.weak(format!("{more} more"));
    }
}

/// One designator with its name above it.
fn paint_tile(
    ui: &mut egui::Ui,
    surface: Surface,
    area: &Area,
    transform: TSTransform,
    name: &str,
) {
    let rect = transform * area.rect;
    let width = arrange::tile_label_width(area.rect.size(), transform.scaling);
    let mut text = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        egui::TextStyle::Small.resolve(ui.style()),
        ui.visuals().weak_text_color(),
    );
    text.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(text);
    let position = rect.min - vec2(0.0, galley.size().y + 1.0);
    ui.painter()
        .galley(position, galley, ui.visuals().weak_text_color());
    ui.painter().rect_stroke(
        rect,
        0.0,
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Outside,
    );
    let viewport = ui.clip_rect();
    stage::paint_object(
        ui,
        surface,
        area.object_id,
        area.rect,
        viewport,
        transform,
        ("designator", area.object_id),
    );
}

/// The mask and its keys, each with its path in the scene of the design canvas.
fn mask_areas(surface: Surface, root: u16, keys: &SoftKeys) -> Vec<(Area, Vec<usize>)> {
    let mask = Area {
        object_id: root,
        selection_id: root,
        rect: surface.mask_rect(),
        is_mask: true,
    };
    let keys = keys.slots.iter().filter_map(|slot| match slot.content {
        SlotContent::Key { id, selection_id } => Some((
            Area {
                object_id: id,
                selection_id,
                rect: slot.rect,
                is_mask: false,
            },
            vec![softkeys::PATH_PREFIX, slot.index],
        )),
        _ => None,
    });
    std::iter::once((mask, Vec::new())).chain(keys).collect()
}

fn gallery_areas(surface: Surface, scene: &Scene) -> Vec<Area> {
    let designator = size(surface.soft_key_size);
    scene
        .designators
        .iter()
        .enumerate()
        .map(|(index, id)| Area {
            object_id: *id,
            selection_id: *id,
            rect: arrange::tile_rect(index, scene.gallery_columns, designator, scene.zoom),
            is_mask: false,
        })
        .collect()
}

/// The topmost visible item at a position. The mask itself is background.
fn object_at(items: &[SceneItem], areas: &[Area], pos: Pos2, margin: f32) -> Option<usize> {
    let is_mask = |item: &SceneItem| matches!(item.path[..], [area] if areas[area].is_mask);
    findings::topmost(
        items
            .iter()
            .enumerate()
            .filter(|(_, item)| !is_mask(item))
            .filter_map(|(index, item)| Some((index, findings::visible_rect(item)?))),
        pos,
        margin,
    )
}

/// Everything drawn in a soft key designator: the Working Set, then Keys and
/// auxiliary functions and inputs in pool order.
fn designators(pool: &ObjectPool) -> Vec<u16> {
    let rank = |object: &Object| match object {
        Object::WorkingSet(_) => Some(0),
        Object::Key(_) => Some(1),
        Object::AuxiliaryFunctionType1(_) | Object::AuxiliaryFunctionType2(_) => Some(2),
        Object::AuxiliaryInputType1(_) | Object::AuxiliaryInputType2(_) => Some(3),
        _ => None,
    };
    let mut ranked: Vec<_> = pool
        .objects()
        .iter()
        .filter_map(|object| Some((rank(object)?, object.id().value())))
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, id)| id).collect()
}

fn masks(pool: &ObjectPool) -> impl Iterator<Item = u16> + '_ {
    pool.objects()
        .iter()
        .filter(|object| matches!(object, Object::DataMask(_) | Object::AlarmMask(_)))
        .map(|object| object.id().value())
}

/// The focused mask, else a visible one, else the one the design starts with.
pub(super) fn focused_mask(pool: &ObjectPool, view: &MaskViewState) -> Option<u16> {
    let active = pool
        .working_set_object()
        .map(|working_set| working_set.active_mask.value());
    view.focused
        .into_iter()
        .chain(view.visible.iter().copied())
        .chain(active)
        .find(|id| masks(pool).any(|mask| mask == *id))
        .or_else(|| masks(pool).next())
}

/// Room for the terminals inside the padding and scroll bars.
fn available(ui: &egui::Ui, viewport: Rect) -> Vec2 {
    let bars = ui.spacing().scroll.allocated_width();
    viewport.size() - Vec2::splat(2.0 * PADDING + bars)
}

/// Deleting the selection is an edit, so the Delete key does nothing while
/// the pointer is over this view and no other widget has the keyboard.
fn protect_selection(ui: &egui::Ui, viewport: Rect) {
    if ui.rect_contains_pointer(viewport) && !ui.ctx().egui_wants_keyboard_input() {
        ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Delete));
    }
}

fn stage_name(stage: DesignStage) -> &'static str {
    match stage {
        DesignStage::Unscaled => "Unscaled",
        DesignStage::Adapted => "Adapted",
    }
}

/// `1 error`, `2 errors`.
fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn size((width, height): (u16, u16)) -> Vec2 {
    vec2(width.into(), height.into())
}

fn object(pool: &ObjectPool, id: u16) -> Option<&Object> {
    pool.object_by_id(ObjectId::new(id).ok()?)
}

fn identity(report: &TerminalReport, id: u16) -> ObjectIdentity {
    // The report lists its objects by ID.
    report
        .objects
        .binary_search_by_key(&id, |mapping| mapping.object.id)
        .map_or(ObjectIdentity { id, name: None }, |index| {
            report.objects[index].object.clone()
        })
}

/// The editor's name for an object, including those of component instances.
fn object_name(project: &EditorProject, pool: &ObjectPool, identity: &ObjectIdentity) -> String {
    match (&identity.name, object(pool, identity.id)) {
        (Some(name), _) if project.show_object_ids() => {
            format!("{name} ({})", project.format_object_id(identity.id))
        }
        (Some(name), _) => name.clone(),
        (None, Some(object)) => project.object_display_name(object),
        (None, None) => format!("Object {}", project.format_object_id(identity.id)),
    }
}
