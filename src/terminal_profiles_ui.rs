//! The terminal profiles in the project settings window.

use ag_iso_stack::object_pool::object_attributes::NonProportionalFontSize;
use ag_iso_terminal_designer::{
    terminal::{
        builtin_terminals,
        profile::{font_size_name, terminal_id, FIXED_FONT_SIZES},
        TerminalProfile, TerminalSettings, COMMON_MASK_SIZES,
    },
    ui_style, EditorProject,
};
use eframe::egui;
use std::collections::{BTreeMap, HashMap};

/// Make every built-in terminal a target, next to those already selected.
pub fn add_builtin_targets(project: &mut EditorProject) -> Result<(), String> {
    let mut settings = project.terminal_settings().clone();
    for terminal in builtin_terminals() {
        if !settings.is_selected(&terminal.id) {
            settings.set_selected(&terminal.id, true)?;
        }
    }
    project
        .set_terminal_settings(settings)
        .map_err(|error| error.to_string())
}

/// Identifies a row while its name, and therefore its terminal ID, changes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RowKey {
    Builtin(String),
    Custom(u64),
}

#[derive(Clone, Debug)]
struct CustomRow {
    key: u64,
    profile: TerminalProfile,
}

/// Terminal profiles and targets being edited. Nothing reaches the project
/// until the settings are applied, so names may be incomplete or taken.
#[derive(Clone, Debug)]
pub struct TerminalsDraft {
    /// The project's terminals this draft started from.
    base: TerminalSettings,
    custom: Vec<CustomRow>,
    /// Target terminals in selection order.
    selected: Vec<RowKey>,
    editing: Option<u64>,
    next_key: u64,
}

impl TerminalsDraft {
    pub fn new(settings: &TerminalSettings) -> Self {
        let custom: Vec<_> = (0..)
            .zip(&settings.custom)
            .map(|(key, profile)| CustomRow {
                key,
                profile: profile.clone(),
            })
            .collect();
        let builtin = builtin_terminals();
        let selected = settings
            .selected
            .iter()
            .filter_map(|id| {
                if builtin.iter().any(|entry| entry.id == *id) {
                    return Some(RowKey::Builtin(id.clone()));
                }
                custom
                    .iter()
                    .find(|row| terminal_id(&row.profile.name) == *id)
                    .map(|row| RowKey::Custom(row.key))
            })
            .collect();
        Self {
            base: settings.clone(),
            next_key: custom.len() as u64,
            custom,
            selected,
            editing: None,
        }
    }

    /// Take over terminals changed elsewhere, for example by undo, unless
    /// this draft has edits of its own.
    pub fn follow(&mut self, current: &TerminalSettings) {
        if self.base != *current && self.settings() == self.base {
            *self = Self::new(current);
        }
    }

    /// The edited settings, or the first problem with them.
    pub fn to_settings(&self) -> Result<TerminalSettings, String> {
        let settings = self.settings();
        settings.validate()?;
        Ok(settings)
    }

    fn settings(&self) -> TerminalSettings {
        let custom: Vec<_> = self.custom.iter().map(CustomRow::trimmed).collect();
        let selected = self
            .selected
            .iter()
            .filter_map(|key| match key {
                RowKey::Builtin(id) => Some(id.clone()),
                RowKey::Custom(key) => self
                    .custom
                    .iter()
                    .position(|row| row.key == *key)
                    .map(|index| terminal_id(&custom[index].name)),
            })
            .collect();
        TerminalSettings { custom, selected }
    }

    /// What is wrong with each custom terminal, by row key.
    fn errors(&self) -> BTreeMap<u64, String> {
        let mut by_id = HashMap::new();
        let mut errors = BTreeMap::new();
        for row in &self.custom {
            let profile = row.trimmed();
            let id = terminal_id(&profile.name);
            // Only an earlier terminal with the same ID can conflict.
            let settings = TerminalSettings {
                custom: by_id
                    .get(&id)
                    .cloned()
                    .into_iter()
                    .chain([profile.clone()])
                    .collect(),
                selected: Vec::new(),
            };
            match settings.validate() {
                Ok(()) => {
                    by_id.insert(id, profile);
                }
                Err(message) => {
                    errors.insert(row.key, message);
                }
            }
        }
        errors
    }

    fn set_selected(&mut self, key: RowKey, selected: bool) {
        self.selected.retain(|current| *current != key);
        if selected {
            self.selected.push(key);
        }
    }

    /// Add a custom terminal and open it for editing.
    fn add(&mut self, profile: TerminalProfile) {
        let key = self.next_key;
        self.next_key += 1;
        self.custom.push(CustomRow { key, profile });
        self.editing = Some(key);
    }

    fn duplicate(&mut self, profile: &TerminalProfile) {
        let name = self.settings().unique_name(&profile.name);
        self.add(TerminalProfile {
            name,
            ..profile.clone()
        });
    }

    /// Add a terminal that starts with the project's own dimensions.
    fn add_new(&mut self, mut profile: TerminalProfile) {
        let settings = self.settings();
        profile.name = (1..)
            .map(|number| match number {
                1 => "New terminal".to_owned(),
                _ => format!("New terminal {number}"),
            })
            .find(|name| settings.find(name).is_none())
            .unwrap_or_default();
        self.add(profile);
    }

    fn remove(&mut self, key: u64) {
        self.custom.retain(|row| row.key != key);
        self.set_selected(RowKey::Custom(key), false);
        if self.editing == Some(key) {
            self.editing = None;
        }
    }
}

impl CustomRow {
    /// The profile without the outer spaces typed between two words.
    fn trimmed(&self) -> TerminalProfile {
        TerminalProfile {
            name: self.profile.name.trim().to_owned(),
            ..self.profile.clone()
        }
    }
}

fn touchscreen_label(touchscreen: Option<bool>) -> &'static str {
    match touchscreen {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unknown",
    }
}

fn fonts_label(profile: &TerminalProfile) -> String {
    if profile.font_sizes.is_none() {
        return "Unknown".into();
    }
    match profile.usable_font_sizes().as_slice() {
        [only] => format!("{} only", font_size_name(*only)),
        sizes => format!("{} sizes", sizes.len()),
    }
}

/// `VT3, mask 400 × 400 px, designator 120 × 80 px`
pub fn profile_summary(profile: &TerminalProfile) -> String {
    format!(
        "VT{}, mask {mask} × {mask} px, designator {} × {} px",
        profile.vt_version,
        profile.designator_width,
        profile.designator_height,
        mask = profile.mask_size,
    )
}

/// Add or remove one reported font size. The list stays sorted and keeps 6×8.
fn set_font_size(profile: &mut TerminalProfile, size: NonProportionalFontSize, supported: bool) {
    let mut sizes = profile.usable_font_sizes();
    sizes.retain(|current| *current != size || size == NonProportionalFontSize::Px6x8);
    if supported && !sizes.contains(&size) {
        sizes.push(size);
    }
    profile.font_sizes = Some(
        FIXED_FONT_SIZES
            .into_iter()
            .filter(|size| sizes.contains(size))
            .collect(),
    );
}

enum RowAction {
    Select(RowKey, bool),
    Edit(Option<u64>),
    Duplicate(TerminalProfile),
    Delete(u64),
}

/// The table of all terminals and the editor of the opened custom one.
/// `template` holds the project's dimensions, which new terminals start with.
pub fn show(ui: &mut egui::Ui, draft: &mut TerminalsDraft, template: TerminalProfile) {
    ui.add(
        egui::Label::new(
            "Tick the terminals this project must work on. Terminals do not change the design \
             or the ordinary IOP export.",
        )
        .wrap(),
    );
    let errors = draft.errors();
    let action = egui::ScrollArea::horizontal()
        .id_salt("terminal_profiles_scroll")
        .show(ui, |ui| table(ui, draft, &errors))
        .inner;
    ui.small(
        "Unknown means not reported. Reports then assume every standard font size and say so.",
    );
    if ui.button("Add terminal").clicked() {
        draft.add_new(template);
    }
    match action {
        Some(RowAction::Select(key, selected)) => draft.set_selected(key, selected),
        Some(RowAction::Edit(key)) => draft.editing = key,
        Some(RowAction::Duplicate(profile)) => draft.duplicate(&profile),
        Some(RowAction::Delete(key)) => draft.remove(key),
        None => {}
    }
    for (key, message) in &errors {
        if draft.editing != Some(*key) {
            ui_style::error_text(ui, message);
        }
    }
    let editing = draft.editing;
    if let Some(row) = draft.custom.iter_mut().find(|row| Some(row.key) == editing) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.push_id(("terminal_editor", row.key), |ui| {
                editor(ui, &mut row.profile, errors.get(&row.key));
            });
        });
    }
}

fn table(
    ui: &mut egui::Ui,
    draft: &TerminalsDraft,
    errors: &BTreeMap<u64, String>,
) -> Option<RowAction> {
    let mut action = None;
    egui::Grid::new("terminal_profiles")
        .num_columns(7)
        .striped(true)
        .show(ui, |ui| {
            for heading in ["Target", "VT", "Mask", "Designator", "Touch", "Fonts", ""] {
                ui.strong(heading);
            }
            ui.end_row();
            for entry in builtin_terminals() {
                let key = RowKey::Builtin(entry.id);
                action = row(ui, draft, key, &entry.profile, false).or(action.take());
            }
            for custom in &draft.custom {
                let key = RowKey::Custom(custom.key);
                let invalid = errors.contains_key(&custom.key);
                action = row(ui, draft, key, &custom.profile, invalid).or(action.take());
            }
        });
    action
}

fn row(
    ui: &mut egui::Ui,
    draft: &TerminalsDraft,
    key: RowKey,
    profile: &TerminalProfile,
    invalid: bool,
) -> Option<RowAction> {
    let mut action = None;
    let name = if profile.name.trim().is_empty() {
        "(no name)"
    } else {
        profile.name.as_str()
    };
    let mut text = egui::RichText::new(name);
    if invalid {
        text = text.color(ui.visuals().error_fg_color);
    }
    let mut selected = draft.selected.contains(&key);
    if ui.checkbox(&mut selected, text).changed() {
        action = Some(RowAction::Select(key.clone(), selected));
    }
    ui.label(profile.vt_version.to_string());
    ui.label(format!("{0} × {0}", profile.mask_size));
    ui.label(format!(
        "{} × {}",
        profile.designator_width, profile.designator_height
    ));
    ui.label(touchscreen_label(profile.touchscreen));
    ui.label(fonts_label(profile))
        .on_hover_text(match profile.font_sizes {
            Some(_) => profile
                .usable_font_sizes()
                .into_iter()
                .map(font_size_name)
                .collect::<Vec<_>>()
                .join(", "),
            None => "Not reported. Reports assume every standard size and say so.".into(),
        });
    ui.horizontal(|ui| {
        if let RowKey::Custom(key) = key {
            let editing = draft.editing == Some(key);
            if ui
                .add(egui::Button::new("Edit").selected(editing))
                .clicked()
            {
                action = Some(RowAction::Edit((!editing).then_some(key)));
            }
        }
        let duplicate = ui.button("Duplicate");
        if matches!(key, RowKey::Builtin(_)) {
            duplicate
                .clone()
                .on_hover_text("Built-in terminals are read-only. Edit a copy instead.");
        }
        if duplicate.clicked() {
            action = Some(RowAction::Duplicate(profile.clone()));
        }
        if let RowKey::Custom(key) = key {
            if ui.button("Delete").clicked() {
                action = Some(RowAction::Delete(key));
            }
        }
    });
    ui.end_row();
    action
}

fn editor(ui: &mut egui::Ui, profile: &mut TerminalProfile, error: Option<&String>) {
    ui.horizontal(|ui| {
        let label = ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut profile.name).desired_width(220.0))
            .labelled_by(label.id);
    });
    if let Some(error) = error {
        ui_style::error_text(ui, error);
    }
    ui.horizontal(|ui| {
        let label = ui.label("VT version");
        egui::ComboBox::from_id_salt("vt_version")
            .icon(ui_style::combo_box_icon)
            .selected_text(format!("VT{}", profile.vt_version))
            .show_ui(ui, |ui| {
                for number in 2..=6 {
                    ui.selectable_value(&mut profile.vt_version, number, format!("VT{number}"));
                }
            })
            .response
            .labelled_by(label.id);
    });
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Data/alarm mask");
        dimension(ui, &mut profile.mask_size, label.id);
        ui.label("px square");
        for size in COMMON_MASK_SIZES {
            ui.selectable_value(&mut profile.mask_size, size, size.to_string());
        }
    });
    ui.horizontal(|ui| {
        let width = ui.label("Designator width");
        dimension(ui, &mut profile.designator_width, width.id);
        let height = ui.label("height");
        dimension(ui, &mut profile.designator_height, height.id);
        ui.label("px");
    });
    ui.horizontal(|ui| {
        ui.label("Touchscreen");
        for value in [Some(true), Some(false), None] {
            ui.radio_value(&mut profile.touchscreen, value, touchscreen_label(value));
        }
    });
    ui.horizontal(|ui| {
        ui.label("Fixed fonts");
        let known = profile.font_sizes.is_some();
        if ui.radio(!known, "Unknown").clicked() {
            profile.font_sizes = None;
        }
        if ui.radio(known, "These sizes").clicked() && !known {
            profile.font_sizes = Some(vec![NonProportionalFontSize::Px6x8]);
        }
    });
    if profile.font_sizes.is_some() {
        font_sizes(ui, profile);
    }
}

fn dimension(ui: &mut egui::Ui, value: &mut u16, label: egui::Id) {
    ui.add(egui::DragValue::new(value).range(1..=u16::MAX))
        .labelled_by(label);
}

fn font_sizes(ui: &mut egui::Ui, profile: &mut TerminalProfile) {
    let supported = profile.usable_font_sizes();
    egui::Grid::new("font_sizes").num_columns(5).show(ui, |ui| {
        for (index, size) in FIXED_FONT_SIZES.into_iter().enumerate() {
            let mut checked = supported.contains(&size);
            let required = size == NonProportionalFontSize::Px6x8;
            let response = ui.add_enabled(
                !required,
                egui::Checkbox::new(&mut checked, font_size_name(size)),
            );
            if required {
                response.on_disabled_hover_text("Every terminal supports 6x8.");
            } else if response.changed() {
                set_font_size(profile, size, checked);
            }
            if index % 5 == 4 {
                ui.end_row();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compact() -> TerminalProfile {
        TerminalProfile {
            name: "Compact".into(),
            vt_version: 3,
            mask_size: 320,
            designator_width: 60,
            designator_height: 47,
            touchscreen: Some(false),
            font_sizes: Some(vec![NonProportionalFontSize::Px8x12]),
        }
    }

    fn settings() -> TerminalSettings {
        TerminalSettings {
            custom: vec![
                compact(),
                TerminalProfile {
                    name: "Cab".into(),
                    ..compact()
                },
            ],
            selected: vec!["cab".into(), "minimum-vt2".into(), "compact".into()],
        }
    }

    #[test]
    fn an_unedited_draft_returns_the_same_settings() {
        for settings in [TerminalSettings::default(), settings()] {
            assert_eq!(
                TerminalsDraft::new(&settings).to_settings().unwrap(),
                settings
            );
        }
    }

    #[test]
    fn renaming_and_deleting_keep_the_other_targets_in_order() {
        let mut draft = TerminalsDraft::new(&settings());
        draft.custom[1].profile.name = " Cab left ".into();
        assert_eq!(
            draft.to_settings().unwrap().selected,
            ["cab-left", "minimum-vt2", "compact"]
        );
        draft.editing = Some(draft.custom[1].key);
        draft.remove(draft.custom[1].key);
        let edited = draft.to_settings().unwrap();
        assert_eq!(edited.custom, [compact()]);
        assert_eq!(edited.selected, ["minimum-vt2", "compact"]);
        assert_eq!(draft.editing, None);

        draft.set_selected(RowKey::Builtin("minimum-vt6".into()), true);
        draft.set_selected(RowKey::Builtin("minimum-vt2".into()), false);
        assert_eq!(
            draft.to_settings().unwrap().selected,
            ["compact", "minimum-vt6"]
        );
    }

    #[test]
    fn problems_are_reported_for_the_terminal_that_has_them() {
        let mut draft = TerminalsDraft::new(&settings());
        assert!(draft.errors().is_empty());
        // Swapping two names passes through a duplicate, blamed on one row.
        draft.custom[1].profile.name = "COMPACT".into();
        assert_eq!(draft.errors().keys().collect::<Vec<_>>(), [&1]);
        assert!(draft.to_settings().is_err());
        draft.custom[0].profile.name = "Cab".into();
        assert!(draft.errors().is_empty());
        assert_eq!(
            draft.to_settings().unwrap().selected,
            ["compact", "minimum-vt2", "cab"]
        );

        draft.custom[0].profile.name = "Mueller basic".into();
        draft.custom[1].profile.name = "  ".into();
        assert_eq!(draft.errors().keys().collect::<Vec<_>>(), [&0, &1]);
    }

    #[test]
    fn copies_and_new_terminals_get_free_names_and_open_for_editing() {
        let mut draft = TerminalsDraft::new(&settings());
        let builtin = builtin_terminals().remove(1).profile;
        draft.duplicate(&builtin);
        draft.duplicate(&builtin);
        draft.add_new(compact());
        draft.add_new(compact());
        let names: Vec<_> = draft.to_settings().unwrap().custom[2..]
            .iter()
            .map(|profile| profile.name.clone())
            .collect();
        assert_eq!(
            names,
            [
                "Müller BASIC Terminal copy",
                "Müller BASIC Terminal copy 2",
                "New terminal",
                "New terminal 2"
            ]
        );
        assert_eq!(draft.editing, draft.custom.last().map(|row| row.key));
        // A copy keeps unknown capabilities unknown.
        assert_eq!(draft.custom[2].profile.font_sizes, None);
        // Copies are not targets until ticked.
        assert_eq!(draft.to_settings().unwrap().selected.len(), 3);
    }

    #[test]
    fn a_draft_follows_the_project_until_it_is_edited() {
        let mut draft = TerminalsDraft::new(&TerminalSettings::default());
        draft.follow(&settings());
        assert_eq!(draft.to_settings().unwrap(), settings());
        draft.custom[0].profile.mask_size = 400;
        draft.follow(&TerminalSettings::default());
        assert_eq!(draft.to_settings().unwrap().custom[0].mask_size, 400);
    }

    #[test]
    fn font_sizes_stay_sorted_and_keep_6x8() {
        use NonProportionalFontSize::{Px16x16, Px6x8, Px8x12};
        let mut profile = compact();
        set_font_size(&mut profile, Px16x16, true);
        assert_eq!(profile.font_sizes, Some(vec![Px6x8, Px8x12, Px16x16]));
        set_font_size(&mut profile, Px8x12, false);
        set_font_size(&mut profile, Px6x8, false);
        assert_eq!(profile.font_sizes, Some(vec![Px6x8, Px16x16]));
        assert_eq!(fonts_label(&profile), "2 sizes");
        set_font_size(&mut profile, Px16x16, false);
        assert_eq!(fonts_label(&profile), "6x8 only");
        profile.font_sizes = None;
        assert_eq!(fonts_label(&profile), "Unknown");
    }
}
