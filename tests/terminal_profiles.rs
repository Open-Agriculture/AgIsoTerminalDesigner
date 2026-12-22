//! Terminal profiles are project metadata: saved, undoable, and never part of
//! the pool or its ordinary export.

use ag_iso_stack::object_pool::object_attributes::NonProportionalFontSize;
use ag_iso_terminal_designer::{
    terminal::{TerminalProfile, TerminalSettings},
    EditorProject,
};

fn settings() -> TerminalSettings {
    let mut settings = TerminalSettings::default();
    let id = settings
        .add(TerminalProfile {
            name: "Compact".into(),
            vt_version: 3,
            mask_size: 320,
            designator_width: 60,
            designator_height: 47,
            touchscreen: Some(false),
            font_sizes: Some(vec![NonProportionalFontSize::Px8x12]),
        })
        .unwrap();
    settings.set_selected(&id, true).unwrap();
    settings.set_selected("minimum-vt2", true).unwrap();
    settings
}

#[test]
fn profiles_survive_save_reload_undo_and_redo_without_touching_the_pool() {
    let mut project = EditorProject::new_pool();
    project.mark_saved();
    let pool = project.get_pool().clone();
    let settings = settings();
    let revision = project.revision();
    project.set_terminal_settings(settings.clone()).unwrap();
    assert!(project.is_dirty());
    assert_ne!(project.revision(), revision);
    assert_eq!(
        project.undo_description().as_deref(),
        Some("Change terminals")
    );

    let reloaded = EditorProject::load_project(project.save_project().unwrap()).unwrap();
    assert_eq!(reloaded.terminal_settings(), &settings);
    assert!(!reloaded.is_dirty());

    project.undo();
    assert!(project.terminal_settings().is_empty());
    assert!(!project.is_dirty());
    project.redo();
    assert_eq!(project.terminal_settings(), &settings);
    assert_eq!(project.get_pool(), &pool);

    // Other settings edits keep the profiles.
    project.set_mask_size(480).unwrap();
    assert_eq!(project.terminal_settings(), &settings);
    project.undo();
    assert_eq!(project.terminal_settings(), &settings);
}

#[test]
fn projects_without_profiles_keep_their_saved_form() {
    let project = EditorProject::new_pool();
    let saved = String::from_utf8(project.save_project().unwrap()).unwrap();
    assert!(!saved.contains("terminals"), "{saved}");
    assert!(EditorProject::load_project(saved.into_bytes())
        .unwrap()
        .terminal_settings()
        .is_empty());
}

/// A saved project whose terminals were edited by hand, or saved by a version
/// with other built-in terminals.
fn saved_with(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let mut project = EditorProject::new_pool();
    project.set_terminal_settings(settings()).unwrap();
    let mut saved: serde_json::Value =
        serde_json::from_slice(&project.save_project().unwrap()).unwrap();
    edit(&mut saved["settings"]["terminals"]);
    serde_json::to_vec(&saved).unwrap()
}

#[test]
fn outdated_terminal_settings_do_not_stop_a_project_from_loading() {
    let saved = saved_with(|terminals| {
        terminals["custom"][0]["name"] = "Minimum VT6".into();
        terminals["selected"] = serde_json::json!([
            "minimum-vt6",
            "retired-terminal",
            "minimum-vt2",
            "minimum-vt2"
        ]);
    });
    let project = EditorProject::load_project(saved).unwrap();
    assert_eq!(project.get_pool(), EditorProject::new_pool().get_pool());
    let terminals = project.terminal_settings();
    assert_eq!(terminals.custom.len(), 1);
    assert_eq!(terminals.custom[0].name, "Minimum VT6 copy");
    assert_eq!(terminals.custom[0].mask_size, 320);
    assert_eq!(terminals.selected, ["minimum-vt6-copy", "minimum-vt2"]);
    // What was repaired is saved and loaded like anything else.
    let again = EditorProject::load_project(project.save_project().unwrap()).unwrap();
    assert_eq!(again.terminal_settings(), terminals);

    // Only the terminal whose name is taken gets another one.
    let saved = saved_with(|terminals| {
        let mut copy = terminals["custom"][0].clone();
        terminals["custom"][0]["name"] = "Minimum VT6".into();
        copy["name"] = "Minimum VT6 copy".into();
        copy["mask_size"] = 240.into();
        terminals["custom"].as_array_mut().unwrap().push(copy);
        terminals["selected"] = serde_json::json!(["minimum-vt6-copy", "minimum-vt6"]);
    });
    let project = EditorProject::load_project(saved).unwrap();
    let terminals = project.terminal_settings();
    let names: Vec<_> = terminals
        .custom
        .iter()
        .map(|terminal| (terminal.name.as_str(), terminal.mask_size))
        .collect();
    assert_eq!(
        names,
        [("Minimum VT6 copy 2", 320), ("Minimum VT6 copy", 240)]
    );
    assert_eq!(
        terminals.selected,
        ["minimum-vt6-copy", "minimum-vt6-copy-2"]
    );

    // A profile that cannot be used is still refused.
    let saved = saved_with(|terminals| terminals["custom"][0]["vt_version"] = 7.into());
    assert!(EditorProject::load_project(saved).is_err());
}

#[test]
fn invalid_profiles_change_nothing() {
    let mut project = EditorProject::new_pool();
    project.mark_saved();
    let mut invalid = settings();
    invalid.custom[0].mask_size = 0;
    assert_eq!(
        project.set_terminal_settings(invalid).unwrap_err().code,
        "INVALID_TERMINAL_PROFILE"
    );
    assert!(!project.is_dirty());
    assert!(!project.undo_available());
}

#[test]
fn evaluations_are_cached_until_the_project_changes() {
    let mut project = EditorProject::new_pool();
    project.set_terminal_settings(settings()).unwrap();
    let terminal = project.terminal_settings().targets().remove(0);
    let first = project.evaluate_terminal(&terminal).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &first,
        &project.evaluate_terminal(&terminal).unwrap()
    ));
    project.set_mask_size(480).unwrap();
    let second = project.evaluate_terminal(&terminal).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(second.report().reference.mask_size, 480);
}
