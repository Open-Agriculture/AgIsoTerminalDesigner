//! Terminal profiles, compatibility reports, previews and adapted exports
//! through the standalone CLI.
#![cfg(not(target_arch = "wasm32"))]

use ag_iso_stack::object_pool::{vt_version::VtVersion, ObjectPool};
use ag_iso_terminal_designer::{
    cli::{commands::parse_commands, editing::execute_batch, terminal_export},
    EditorProject,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{Mutex, MutexGuard},
};

// CLI sessions are keyed by the calling process, so tests that share this
// process take turns.
static CLI_SESSION: Mutex<()> = Mutex::new(());

const VALIDATION_FAILED: i32 = 5;
const INVALID_USAGE: i32 = 2;

/// A design that every VT version accepts. `Fill` covers most of the mask, and
/// each designator object has a child that fits a 60×60 designator.
const DESIGN: &str = "\
project settings set mask_size=480 soft_key_width=60 soft_key_height=60
object create WorkingSet WS
object create DataMask Main
object create SoftKeyMask Keys
object create Key Start
object create OutputRectangle Fill
object create OutputRectangle Tag
object create FillAttributes Blue
object create LineAttributes Line
object create LineAttributes 'Tag line'
reference set WS active_mask Main
reference set Main soft_key_mask Keys
list insert Keys 0 Start
object set Main background_colour=#FFFFFF
object set Fill width=400 height=400
object set Tag width=30 height=20
object set Blue fill_type=2 fill_colour=#0000FF
reference set Fill fill_attributes Blue
reference set Fill line_attributes Line
reference set Tag fill_attributes Blue
reference set Tag line_attributes 'Tag line'
placement add Main Fill 50 50
placement add WS Tag 5 5
placement add Start Tag 5 5
terminal add Compact --vt 3 --mask 320 --designator 60x47 --no-touch --fonts 6x8,8x12
";

/// An AUX-N input, which VT2 does not define.
const LEVER: &str = "\
object create AuxiliaryInputType2 Lever
placement add Lever Tag 5 5
";

struct Workspace {
    directory: PathBuf,
    _session: MutexGuard<'static, ()>,
}

impl Workspace {
    fn new(commands: &str) -> Self {
        let session = CLI_SESSION
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let directory =
            std::env::temp_dir().join(format!("aitd-terminals-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let workspace = Self {
            directory,
            _session: session,
        };
        workspace.success(&["project", "new", "--discard"]);
        workspace.run(commands);
        workspace
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    fn text(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_aitd"))
            .current_dir(&self.directory)
            .args(args)
            .output()
            .unwrap()
    }

    fn json(&self, args: &[&str]) -> Output {
        self.text(&[&["--json"], args].concat())
    }

    fn success(&self, args: &[&str]) -> Value {
        let output = self.json(args);
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["success"], true, "{value}");
        value["result"].clone()
    }

    fn failure(&self, exit_code: i32, args: &[&str]) -> Value {
        let output = self.json(args);
        assert_eq!(
            output.status.code(),
            Some(exit_code),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output)
        );
        assert!(output.stdout.is_empty());
        serde_json::from_slice(&output.stderr).unwrap()
    }

    fn run(&self, commands: &str) -> Value {
        std::fs::write(self.path("edit.aitcmd"), commands).unwrap();
        self.success(&["run", "--file", "edit.aitcmd"])
    }

    fn terminals(&self) -> Vec<Value> {
        self.success(&["terminal", "list"])["terminals"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn terminal(&self, id: &str) -> Option<Value> {
        self.terminals().into_iter().find(|row| row["id"] == id)
    }

    fn custom_ids(&self) -> Vec<String> {
        self.terminals()
            .iter()
            .filter(|row| row["builtin"] == false)
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    }

    fn image(&self, name: &str) -> image::RgbaImage {
        image::open(self.path(name)).unwrap().to_rgba8()
    }

    /// Names of everything in the working directory except the command file.
    fn files(&self) -> BTreeSet<String> {
        std::fs::read_dir(&self.directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "edit.aitcmd")
            .collect()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn edit(project: &mut EditorProject, commands: &str) -> Result<Value, String> {
    let actions = parse_commands(commands, Path::new("."), &|_| Err("no assets".into()))
        .map_err(|error| error.to_string())?;
    execute_batch(project, json!({"actions": actions})).map_err(|error| error.message)
}

fn design(extra: &str) -> EditorProject {
    let mut project = EditorProject::new_pool();
    edit(&mut project, &format!("{DESIGN}{extra}")).unwrap();
    project
}

#[test]
fn unusable_arguments_are_usage_errors_and_change_nothing() {
    let cli = Workspace::new(DESIGN);
    let before = cli.terminals();
    for args in [
        "terminal add New --vt 3 --mask 320",
        "terminal add New",
        "terminal add New --vt 1 --mask 320 --designator 60x47",
        "terminal add New --vt 7 --mask 320 --designator 60x47",
        "terminal add New --vt 3 --mask 0 --designator 60x47",
        "terminal add New --vt 3 --mask 320 --designator 60",
        "terminal add New --vt 3 --mask 320 --designator 0x47",
        "terminal add New --vt 3 --mask 320 --designator 60x47x2",
        "terminal add New --from Compact --fonts 7x9",
        "terminal add New --from Compact --touch --no-touch",
        "terminal edit Compact",
        "terminal edit Compact --touch --touch-unknown",
        "terminal edit Compact --fonts 6x8 --fonts-unknown",
        "terminal select",
        "validate --terminal Compact --all-terminals",
        "preview --mode unscaled --output a.png",
        "preview --terminal Compact --mode stretched --output a.png",
        "preview --mask Main --designator Start --output a.png",
        "--check terminal list",
        "--check validate --all-terminals",
    ] {
        let args: Vec<_> = args.split(' ').collect();
        cli.failure(INVALID_USAGE, &args);
    }
    assert_eq!(cli.terminals(), before);
    assert!(cli.files().is_empty());
}

#[test]
fn terminals_are_found_by_name_or_id_ignoring_case_and_separators() {
    let cli = Workspace::new(
        "terminal add 'Kabine Süd' --vt 4 --mask 240 --designator 64x48 --touch\n\
         terminal select kabine_sued 'MÜLLER basic TERMINAL' mueller-basic\n",
    );
    for query in ["Kabine Süd", "KABINE-SÜD", "kabine_sued", "kabine-sued"] {
        let terminal = cli.success(&["terminal", "show", query])["terminal"].clone();
        assert_eq!(terminal["name"], "Kabine Süd", "{query}");
        assert_eq!(terminal["id"], "kabine-sued");
    }
    assert_eq!(
        cli.terminal("mueller-basic").unwrap()["selected"],
        true,
        "a built-in terminal is found by its name and its shorter ID"
    );
    cli.success(&["terminal", "deselect", "Mueller Basic"]);
    assert_eq!(cli.terminal("mueller-basic").unwrap()["selected"], false);

    let error = cli.failure(1, &["terminal", "show", "Kabine"]);
    assert_eq!(error["error"]["code"], "TERMINAL_NOT_FOUND");
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains("kabine-sued"), "{message}");
    for args in [
        ["validate", "--terminal", "nope"].as_slice(),
        &["preview", "--terminal", "nope", "--output", "a.png"],
        &["export", "terminal", "nope", "--output", "a.iop"],
    ] {
        assert_eq!(
            cli.failure(1, args)["error"]["code"],
            "TERMINAL_NOT_FOUND",
            "{args:?}"
        );
    }
}

#[test]
fn terminals_are_listed_with_null_for_unreported_capabilities() {
    let cli = Workspace::new(DESIGN);
    assert_eq!(
        cli.terminal("compact").unwrap(),
        json!({
            "id": "compact", "name": "Compact", "builtin": false, "selected": false,
            "vt_version": 3, "mask_size": 320, "designator_width": 60, "designator_height": 47,
            "touchscreen": false, "font_sizes": ["6x8", "8x12"],
        })
    );
    let minimum = cli.success(&["terminal", "show", "minimum-vt2"])["terminal"].clone();
    assert_eq!(minimum["touchscreen"], Value::Null);
    assert_eq!(minimum["font_sizes"], Value::Null);
    assert_eq!(minimum["assumptions"].as_array().unwrap().len(), 2);
    assert_eq!(
        cli.terminals().len(),
        6,
        "five built-in terminals and one custom"
    );

    let text = cli.text(&["terminal", "list"]);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains("Compact  compact  3  320  60  47  false  6x8, 8x12  false  false"),
        "{text}"
    );
    assert!(
        text.contains("Minimum VT2  minimum-vt2  2  200  60  32  -  -  true  false"),
        "{text}"
    );
}

#[test]
fn profiles_are_copied_edited_renamed_and_removed() {
    let cli = Workspace::new(DESIGN);
    cli.run(
        "terminal add Wide --from Compact --designator 120x80 --touch\n\
         terminal select compact wide\n\
         terminal edit wide --name 'Wide 2' --vt 5 --mask 640 --fonts-unknown\n",
    );
    let wide = cli.terminal("wide-2").unwrap();
    assert_eq!(wide["name"], "Wide 2");
    assert_eq!(wide["vt_version"], 5);
    assert_eq!(wide["mask_size"], 640);
    assert_eq!(wide["designator_width"], 120);
    assert_eq!(wide["designator_height"], 80);
    assert_eq!(wide["touchscreen"], true);
    assert_eq!(wide["font_sizes"], Value::Null);
    assert_eq!(wide["selected"], true, "a renamed target stays a target");

    cli.success(&["terminal", "edit", "Wide 2", "--touch-unknown"]);
    assert_eq!(cli.terminal("wide-2").unwrap()["touchscreen"], Value::Null);
    // Copies are independent of their source.
    let compact = cli.terminal("compact").unwrap();
    assert_eq!(compact["font_sizes"], json!(["6x8", "8x12"]));
    assert_eq!(compact["mask_size"], 320);

    cli.success(&["terminal", "remove", "wide_2"]);
    assert_eq!(cli.custom_ids(), ["compact"]);

    for args in [
        ["terminal", "edit", "minimum-vt6", "--mask", "500"].as_slice(),
        &["terminal", "remove", "minimum-vt6"],
        &["terminal", "remove", "wide-2"],
        &["terminal", "select", "compact", "nope"],
        &["terminal", "add", "COMPACT", "--from", "minimum-vt2"],
        &["terminal", "add", "Amazone AMATRON-3", "--from", "compact"],
        &["terminal", "add", "New", "--from", "nope"],
        &["terminal", "add", "--from", "compact", "--", "--"],
    ] {
        let error = cli.failure(VALIDATION_FAILED, args);
        assert_eq!(error["error"]["code"], "VALIDATION_FAILED", "{args:?}");
    }
    assert_eq!(cli.custom_ids(), ["compact"]);
}

#[test]
fn profile_commands_are_atomic_and_honour_check() {
    let cli = Workspace::new(DESIGN);
    let commands = "terminal add Second --from compact\nterminal select second compact\n";
    std::fs::write(cli.path("edit.aitcmd"), commands).unwrap();
    let checked = cli.success(&["--check", "run", "--file", "edit.aitcmd"]);
    assert_eq!(checked["check"], true);
    cli.success(&["--check", "terminal", "remove", "Compact"]);
    assert_eq!(cli.custom_ids(), ["compact"]);
    assert_eq!(
        cli.success(&["status"])["dirty"],
        true,
        "the fixture itself is unsaved"
    );

    // The last command fails, so nothing before it is kept.
    std::fs::write(
        cli.path("edit.aitcmd"),
        format!("{commands}terminal remove missing\n"),
    )
    .unwrap();
    let error = cli.failure(VALIDATION_FAILED, &["run", "--file", "edit.aitcmd"]);
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.starts_with("line 3: "), "{message}");
    assert_eq!(cli.custom_ids(), ["compact"]);

    std::fs::write(cli.path("edit.aitcmd"), "terminal list\n").unwrap();
    let error = cli.failure(1, &["run", "--file", "edit.aitcmd"]);
    assert_eq!(error["error"]["code"], "SCRIPT_COMMAND_UNSUPPORTED");
}

#[test]
fn a_batch_of_profile_commands_is_one_undo_step() {
    let mut project = design("");
    let before = project.terminal_settings().clone();
    let pool = project.get_pool().clone();
    edit(
        &mut project,
        "terminal add Second --from compact --vt 6\n\
         terminal edit second --name Third\n\
         terminal select third minimum-vt2 compact\n\
         terminal remove compact\n",
    )
    .unwrap();
    let after = project.terminal_settings().clone();
    assert_eq!(after.selected, ["third", "minimum-vt2"]);
    assert_eq!(after.custom.len(), 1);
    assert_eq!(after.custom[0].vt_version, 6);

    project.undo();
    assert_eq!(project.terminal_settings(), &before);
    project.redo();
    assert_eq!(project.terminal_settings(), &after);
    assert_eq!(project.get_pool(), &pool);

    // Selecting a target again keeps the order and records nothing.
    let result = edit(&mut project, "terminal select third\n").unwrap();
    assert_eq!(result["transaction_id"], Value::Null);
    assert_eq!(project.terminal_settings(), &after);
}

#[test]
fn profiles_and_targets_survive_saving_and_loading() {
    let cli = Workspace::new(DESIGN);
    cli.success(&["terminal", "select", "minimum-vt2", "compact"]);
    let before = cli.terminals();
    cli.success(&["project", "save", "saved.aitp"]);
    cli.success(&["project", "new"]);
    assert!(cli.custom_ids().is_empty());
    cli.success(&["project", "load", "saved.aitp"]);
    assert_eq!(cli.terminals(), before);
    cli.success(&["terminal", "deselect", "compact"]);
    assert_eq!(cli.success(&["status"])["dirty"], true);
}

#[test]
fn validation_reports_every_requested_terminal() {
    let cli = Workspace::new(&format!("{DESIGN}{LEVER}"));
    // The project's own validation keeps its exact output.
    let plain = cli.json(&["validate"]);
    assert_eq!(
        String::from_utf8(plain.stdout).unwrap(),
        "{\"result\":{\"diagnostics\":[],\"valid\":true},\"success\":true}\n"
    );
    let plain = cli.text(&["validate"]);
    assert_eq!(
        String::from_utf8(plain.stdout).unwrap(),
        "diagnostics: \nvalid: true\n"
    );

    let result = cli.success(&["validate", "--terminal", "Compact", "--terminal", "COMPACT"]);
    assert_eq!(result["selection"], "named");
    assert_eq!(result["valid"], true);
    assert_eq!(result["terminals"].as_array().unwrap().len(), 1);
    let report = &result["terminals"][0];
    assert_eq!(report["terminal_id"], "compact");
    assert_eq!(report["terminal"]["mask_size"], 320);
    assert_eq!(report["reference"]["mask_size"], 480);
    assert_eq!(report["lowest_compatible_vt_version"], 3);
    assert_eq!(report["compatible_vt_versions"], json!([3, 4, 5, 6]));
    assert_eq!(report["export_ready"], true);
    for list in ["changes", "diagnostics", "objects", "assumptions"] {
        assert!(report[list].is_array(), "{list}");
    }

    // The blocked terminal comes first; the ready one is still reported.
    cli.success(&["terminal", "select", "amazone-amatron-3", "compact"]);
    let response = cli.failure(VALIDATION_FAILED, &["validate", "--all-terminals"]);
    assert_eq!(response["success"], false);
    assert_eq!(response["error"]["code"], "VALIDATION_FAILED");
    assert_eq!(response["result"]["selection"], "targets");
    assert_eq!(response["result"]["valid"], false);
    let reports = response["result"]["terminals"].as_array().unwrap();
    let ready: Vec<_> = reports
        .iter()
        .map(|report| {
            (
                report["terminal_id"].as_str(),
                report["export_ready"].as_bool(),
            )
        })
        .collect();
    assert_eq!(
        ready,
        [
            (Some("amazone-amatron-3"), Some(false)),
            (Some("compact"), Some(true))
        ]
    );
    let message = response["error"]["message"].as_str().unwrap();
    assert!(message.contains("Amazone AMATRON 3"), "{message}");
    assert!(!message.contains("Compact"), "{message}");

    cli.success(&["terminal", "deselect", "amazone-amatron-3", "compact"]);
    let response = cli.failure(VALIDATION_FAILED, &["validate", "--all-terminals"]);
    assert_eq!(response["result"]["selection"], "all");
    assert_eq!(response["result"]["terminals"].as_array().unwrap().len(), 6);
}

#[test]
fn readable_validation_groups_findings_by_terminal_with_errors_first() {
    let cli = Workspace::new(&format!("{DESIGN}{LEVER}"));
    let output = cli.text(&[
        "validate",
        "--terminal",
        "compact",
        "--terminal",
        "minimum-vt2",
    ]);
    assert_eq!(output.status.code(), Some(VALIDATION_FAILED));
    let text = stderr(&output);
    let compact = text.find("Compact (compact): VT3, mask 320×320, designator 60×47");
    let minimum = text.find("Minimum VT2 (minimum-vt2): VT2, mask 200×200, designator 60×32");
    assert!(compact.unwrap() < minimum.unwrap(), "{text}");
    let (first, second) = text.split_at(minimum.unwrap());
    assert!(first.contains("Ready to export: yes"), "{first}");
    assert!(
        first.contains("accepted by: VT3, VT4, VT5, VT6 (lowest VT3)"),
        "{first}"
    );
    assert!(second.contains("Ready to export: no"), "{second}");
    assert!(
        second.contains("error [adapted] VT_OBJECT_UNSUPPORTED Lever ("),
        "{second}"
    );
    assert!(second.contains("Remove the object, or target"), "{second}");
    let last_error = second.rfind("\n  error [").unwrap();
    let first_info = second.find("\n  info [").unwrap();
    assert!(last_error < first_info, "{second}");
    assert!(
        text.trim_end()
            .ends_with("VALIDATION_FAILED: Not ready to export: Minimum VT2"),
        "{text}"
    );
    // Changes are counted, not dumped, and the choice of terminals is only
    // explained when it was not the user's.
    assert_eq!(text.matches("  Changes: ").count(), 2, "{text}");
    assert!(!text.contains("No target terminals are selected"));
    let all = stderr(&cli.text(&["validate", "--all-terminals"]));
    assert!(all.starts_with("No target terminals are selected"), "{all}");
}

#[test]
fn a_disabled_button_blocks_vt3_but_not_vt4() {
    let cli = Workspace::new(&format!(
        "{DESIGN}object create Button Stop\n\
         object set Stop width=100 height=40\n\
         object field Stop options disabled=true\n\
         placement add Main Stop 60 60\n"
    ));
    let response = cli.failure(VALIDATION_FAILED, &["validate", "--terminal", "compact"]);
    let report = &response["result"]["terminals"][0];
    assert_eq!(report["export_ready"], false);
    assert_eq!(report["lowest_compatible_vt_version"], 4);
    assert!(
        report["diagnostics"].as_array().unwrap().iter().any(|d| {
            d["stage"] == "adapted" && d["severity"] == "Error" && d["objects"][0]["name"] == "Stop"
        }),
        "{report}"
    );
    cli.success(&["validate", "--terminal", "agiso-virtual-terminal"]);
}

#[test]
fn previews_have_the_terminals_dimensions() {
    let cli = Workspace::new(&format!(
        "{DESIGN}{LEVER}terminal add Large --vt 6 --mask 800 --designator 120x80\n"
    ));
    for mode in ["adapted", "unscaled"] {
        let name = format!("{mode}.png");
        let result = cli.success(&[
            "preview",
            "--terminal",
            "Compact",
            "--mode",
            mode,
            "--output",
            &name,
        ]);
        assert_eq!(result["terminal"], "compact");
        assert_eq!(result["mode"], mode);
        assert_eq!(result["width"], 320);
        assert_eq!(result["scale"], 1.0);
        assert_eq!(cli.image(&name).dimensions(), (320, 320));
    }
    // Unscaled, the 400-pixel rectangle at (50, 50) runs off the terminal.
    let unscaled = cli.image("unscaled.png");
    assert_eq!(unscaled.get_pixel(10, 10).0, [255, 255, 255, 255]);
    assert_eq!(unscaled.get_pixel(319, 319).0, [0, 0, 255, 255]);

    let result = cli.success(&[
        "preview",
        "--terminal",
        "large",
        "--mask",
        "main",
        "--output",
        "large.png",
    ]);
    assert_eq!(result["mode"], "adapted", "adapted is the default");
    assert_eq!(cli.image("large.png").dimensions(), (600, 600));
    assert!((result["scale"].as_f64().unwrap() - 800.0 / 600.0).abs() < 1e-6);

    for object in ["WS", "Start", "Lever"] {
        cli.success(&[
            "preview",
            "--terminal",
            "compact",
            "--designator",
            object,
            "--output",
            "designator.png",
            "--force",
        ]);
        let image = cli.image("designator.png");
        assert_eq!(image.dimensions(), (60, 47), "{object}");
        // The Tag inside it, whatever its scale, is drawn.
        assert!(
            image.pixels().any(|pixel| pixel.0 == [0, 0, 255, 255]),
            "{object}"
        );
    }
    // Without a terminal the project's own designator size applies.
    let result = cli.success(&["preview", "--designator", "Lever", "--output", "own.png"]);
    assert_eq!(cli.image("own.png").dimensions(), (60, 60));
    assert!(result["designator_id"].is_u64());
    assert!(result.get("mask_id").is_none());
    assert!(result.get("terminal").is_none());

    // A blocked export can still be looked at.
    let result = cli.success(&[
        "preview",
        "--terminal",
        "amazone-amatron-3",
        "--output",
        "blocked.png",
    ]);
    assert_eq!(result["export_ready"], false);
    assert_eq!(cli.image("blocked.png").dimensions(), (200, 200));

    for args in [
        ["preview", "--designator", "Main", "--output", "no.png"].as_slice(),
        &["preview", "--designator", "Fill", "--output", "no.png"],
        &["preview", "--mask", "Start", "--output", "no.png"],
    ] {
        cli.failure(1, args);
    }
    assert!(!cli.path("no.png").exists());
}

#[test]
fn type_1_auxiliary_designators_can_be_previewed_on_a_vt2_terminal() {
    let cli = Workspace::new(&format!(
        "{DESIGN}project settings set vt_version=2\n\
         object create AuxiliaryFunctionType1 Pump\n\
         object create AuxiliaryInputType1 Switch\n\
         placement add Pump Tag 0 0\nplacement add Switch Tag 0 0\n"
    ));
    for object in ["Pump", "Switch"] {
        cli.success(&[
            "preview",
            "--terminal",
            "minimum-vt2",
            "--designator",
            object,
            "--output",
            "aux.png",
            "--force",
        ]);
        let image = cli.image("aux.png");
        assert_eq!(image.dimensions(), (60, 32), "{object}");
        assert!(image.pixels().any(|pixel| pixel.0 == [0, 0, 255, 255]));
    }
}

#[test]
fn terminal_previews_keep_outlines_and_overwrite_protection() {
    let cli = Workspace::new(DESIGN);
    let magenta = [255, 0, 255, 255];
    cli.success(&[
        "preview",
        "--terminal",
        "compact",
        "--mode",
        "unscaled",
        "--outlines",
        "--output",
        "mask.png",
    ]);
    let image = cli.image("mask.png");
    assert_eq!(image.get_pixel(50, 200).0, magenta, "left edge of Fill");
    assert_eq!(image.get_pixel(200, 50).0, magenta, "top edge of Fill");
    assert_eq!(image.get_pixel(319, 200).0, [0, 0, 255, 255]);
    cli.success(&[
        "preview",
        "--terminal",
        "compact",
        "--mode",
        "unscaled",
        "--designator",
        "Start",
        "--outlines",
        "--output",
        "key.png",
    ]);
    let image = cli.image("key.png");
    for (x, y) in [(5, 5), (34, 5), (5, 24), (34, 24)] {
        assert_eq!(image.get_pixel(x, y).0, magenta, "corner ({x}, {y}) of Tag");
    }

    let before = std::fs::read(cli.path("key.png")).unwrap();
    let args = ["preview", "--terminal", "compact", "--output", "key.png"];
    let error = cli.failure(1, &args);
    assert_eq!(error["error"]["code"], "OUTPUT_EXISTS");
    assert_eq!(std::fs::read(cli.path("key.png")).unwrap(), before);
    cli.success(&[&args[..], &["--force"]].concat());
    assert_ne!(std::fs::read(cli.path("key.png")).unwrap(), before);
}

#[test]
fn preview_finds_objects_of_component_instances_by_name() {
    let cli = Workspace::new(&format!(
        "{DESIGN}object create Container Box\nobject set Box width=60 height=30\n\
         placement add Main Box 0 0\ncomponent capture Box Panel\n"
    ));
    let name = cli.success(&["object", "list", "--type", "Container"])["objects"][0]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(name.contains('/'), "{name}");
    // It resolves, and is refused for what it is rather than as unknown.
    for option in ["--mask", "--designator"] {
        let error = cli.failure(1, &["preview", option, &name, "--output", "no.png"]);
        assert_eq!(error["error"]["code"], "INSPECTION_FAILED", "{option}");
    }
}

fn object_ids(pool: &ObjectPool) -> BTreeSet<u16> {
    pool.objects().iter().map(|o| o.id().value()).collect()
}

#[test]
fn a_terminal_export_is_readable_by_that_terminal_and_keeps_every_id() {
    let cli = Workspace::new(&format!("{DESIGN}{LEVER}"));
    let export = [
        "export",
        "terminal",
        "Compact",
        "--output",
        "build/compact.iop",
        "--report",
        "build/compact.json",
    ];
    let result = cli.success(&export);
    assert_eq!(result["terminal"], "compact");
    assert_eq!(result["vt_version"], 3);
    assert_eq!(result["outputs"].as_array().unwrap().len(), 2);
    let iop = std::fs::read(cli.path("build/compact.iop")).unwrap();
    let pool = ObjectPool::try_from_iop_for_version(iop, VtVersion::Version3).unwrap();
    cli.success(&["project", "save", "source.aitp"]);
    let source =
        EditorProject::load_project(std::fs::read(cli.path("source.aitp")).unwrap()).unwrap();
    assert_eq!(object_ids(&pool), object_ids(source.get_pool()));
    let report: Value =
        serde_json::from_slice(&std::fs::read(cli.path("build/compact.json")).unwrap()).unwrap();
    assert_eq!(report["terminal_id"], "compact");
    assert_eq!(report["export_ready"], true);

    // One existing output refuses both; --force replaces them.
    std::fs::remove_file(cli.path("build/compact.iop")).unwrap();
    assert_eq!(cli.failure(1, &export)["error"]["code"], "OUTPUT_EXISTS");
    assert!(!cli.path("build/compact.iop").exists());
    cli.success(&[&export[..], &["--force"]].concat());
    assert!(cli.path("build/compact.iop").exists());

    for (output, report) in [("same.iop", "same.iop"), ("same.iop", "./same.iop")] {
        cli.failure(
            INVALID_USAGE,
            &[
                "export", "terminal", "compact", "--output", output, "--report", report,
            ],
        );
    }
    assert!(!cli.files().iter().any(|name| name.contains("same.iop")));
}

#[test]
fn export_warnings_count_only_the_adapted_design() {
    let cli = Workspace::new(DESIGN);
    let warnings = |unscaled: bool, expected: u64| {
        cli.success(&["terminal", "select", "compact"]);
        let report = cli.success(&["validate", "--terminal", "compact"]);
        let stages: BTreeSet<_> = report["terminals"][0]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|finding| finding["severity"] == "Warning")
            .map(|finding| finding["stage"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(stages.contains("unscaled"), unscaled, "{report}");
        assert_eq!(stages.contains("adapted"), expected > 0, "{report}");
        let one = cli.success(&[
            "export", "terminal", "compact", "--output", "a.iop", "--force",
        ]);
        assert_eq!(one["warnings"], expected);
        let directory = format!("all-{expected}");
        let all = cli.success(&["export", "terminals", "--output-dir", &directory]);
        assert_eq!(all["terminals"][0]["warnings"], expected);
    };
    // 400×400 at (50, 50) leaves a 320×320 mask until it is scaled.
    warnings(true, 0);

    cli.run(
        "\
terminal edit Compact --mask 480 --designator 60x60
object create FontAttributes Font
object create OutputString Long
object set Font font_size='{\"NonProportional\":\"Px16x24\"}'
object set Long width=40 height=24 value='Too long'
reference set Long font_attributes Font
placement add Main Long 0 0
",
    );
    warnings(true, 1);
}

#[test]
fn a_blocked_terminal_export_writes_only_the_requested_report() {
    let cli = Workspace::new(&format!("{DESIGN}{LEVER}"));
    let export = ["export", "terminal", "minimum-vt2", "--output", "a.iop"];
    let response = cli.failure(VALIDATION_FAILED, &export);
    assert_eq!(response["result"]["export_ready"], false);
    assert!(
        response["result"]["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|error| error["code"] == "VT_OBJECT_UNSUPPORTED"),
        "{response}"
    );
    assert!(cli.files().is_empty());

    let output = cli.text(&[&export[..], &["--report", "a.json"]].concat());
    assert_eq!(output.status.code(), Some(VALIDATION_FAILED));
    let text = stderr(&output);
    assert!(text.contains("VT_OBJECT_UNSUPPORTED Lever ("), "{text}");
    assert!(text.contains("Report written to a.json"), "{text}");
    assert_eq!(cli.files(), BTreeSet::from(["a.json".to_owned()]));
}

#[test]
fn target_exports_publish_one_complete_new_directory() {
    let cli = Workspace::new(&format!("{DESIGN}{LEVER}"));
    cli.success(&["terminal", "select", "compact", "agiso-virtual-terminal"]);
    let export = ["export", "terminals", "--output-dir", "build/terminals"];
    let result = cli.success(&export);
    assert_eq!(result["selection"], "targets");
    assert_eq!(
        result["terminals"][0]["files"],
        json!(["compact/project.iop", "compact/report.json"])
    );
    for path in [
        "compact/project.iop",
        "compact/report.json",
        "agiso-virtual-terminal/project.iop",
        "agiso-virtual-terminal/report.json",
    ] {
        let bytes = std::fs::read(cli.path("build/terminals").join(path)).unwrap();
        assert!(!bytes.is_empty(), "{path}");
    }

    // An existing directory is refused, also when it is empty.
    std::fs::create_dir(cli.path("empty")).unwrap();
    for directory in ["build/terminals", "empty"] {
        let error = cli.failure(1, &["export", "terminals", "--output-dir", directory]);
        assert_eq!(error["error"]["code"], "OUTPUT_EXISTS");
    }
    assert_eq!(std::fs::read_dir(cli.path("empty")).unwrap().count(), 0);

    // A blocked target keeps its report and does not stop the others.
    cli.success(&["terminal", "select", "minimum-vt2"]);
    let response = cli.failure(
        VALIDATION_FAILED,
        &["export", "terminals", "--output-dir", "blocked"],
    );
    assert_eq!(response["result"]["terminals"][2]["export_ready"], false);
    assert_eq!(
        response["result"]["terminals"][2]["files"],
        json!(["minimum-vt2/report.json"])
    );
    assert!(cli.path("blocked/minimum-vt2/report.json").exists());
    assert!(!cli.path("blocked/minimum-vt2/project.iop").exists());
    for file in ["compact/project.iop", "compact/report.json"] {
        assert_eq!(
            std::fs::read(cli.path("blocked").join(file)).unwrap(),
            std::fs::read(cli.path("build/terminals").join(file)).unwrap(),
            "repeated exports are identical: {file}"
        );
    }
    assert_eq!(
        cli.files(),
        BTreeSet::from(["blocked", "build", "empty"].map(String::from)),
        "no staging directory is left behind"
    );

    cli.success(&[
        "terminal",
        "deselect",
        "compact",
        "agiso-virtual-terminal",
        "minimum-vt2",
    ]);
    let response = cli.failure(
        VALIDATION_FAILED,
        &["export", "terminals", "--output-dir", "all"],
    );
    assert_eq!(response["result"]["selection"], "all");
    assert_eq!(std::fs::read_dir(cli.path("all")).unwrap().count(), 6);
}

#[test]
fn packaged_exports_are_sorted_and_byte_identical_on_repeat() {
    let project = design(LEVER);
    let terminals = project.terminal_settings().all();
    let files = terminal_export::terminal_export_files(&project, &terminals).unwrap();
    let paths: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
    assert!(paths.is_sorted());
    assert!(paths.contains(&"compact/project.iop"));
    assert!(paths.contains(&"minimum-vt2/report.json"));
    assert!(!paths.contains(&"minimum-vt2/project.iop"));

    let bytes = terminal_export::terminal_export_zip(&project, &terminals).unwrap();
    // A reloaded project has none of the first one's cached evaluations.
    let reloaded = EditorProject::load_project(project.save_project().unwrap()).unwrap();
    assert_eq!(
        terminal_export::terminal_export_zip(&reloaded, &terminals).unwrap(),
        bytes
    );
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(archive.len(), files.len());
    for (index, file) in files.iter().enumerate() {
        let mut entry = archive.by_index(index).unwrap();
        assert_eq!(
            entry.name().unwrap(),
            format!("terminal-exports/{}", file.path)
        );
        let mut contents = Vec::new();
        entry.read_to_end(&mut contents).unwrap();
        assert_eq!(contents, file.bytes);
    }

    // A terminal listed twice is packaged once, and an empty list is no error.
    let twice = [terminals[0].clone(), terminals[0].clone()];
    let once = terminal_export::terminal_export_files(&project, &twice[..1]).unwrap();
    assert_eq!(
        terminal_export::terminal_export_files(&project, &twice).unwrap(),
        once
    );
    assert!(terminal_export::terminal_export_files(&project, &[])
        .unwrap()
        .is_empty());
}

#[test]
fn previews_reports_and_exports_leave_the_project_unchanged() {
    let cli = Workspace::new(&format!("{DESIGN}{LEVER}"));
    cli.success(&["project", "save", "before.aitp"]);
    cli.success(&["export", "iop", "--output", "before.iop"]);
    cli.failure(VALIDATION_FAILED, &["validate", "--all-terminals"]);
    cli.success(&[
        "preview",
        "--terminal",
        "compact",
        "--outlines",
        "--output",
        "a.png",
    ]);
    cli.success(&["export", "terminal", "compact", "--output", "a.iop"]);
    cli.failure(
        VALIDATION_FAILED,
        &["export", "terminals", "--output-dir", "all"],
    );
    assert_eq!(cli.success(&["status"])["dirty"], false);
    cli.success(&["export", "iop", "--output", "after.iop"]);
    cli.success(&["project", "save", "after.aitp"]);
    for extension in ["aitp", "iop"] {
        assert_eq!(
            std::fs::read(cli.path(&format!("before.{extension}"))).unwrap(),
            std::fs::read(cli.path(&format!("after.{extension}"))).unwrap(),
            "{extension}"
        );
    }
}

#[test]
fn terminal_commands_are_discoverable() {
    let cli = Workspace::new("terminal select minimum-vt2\n");
    let capabilities = cli.success(&["capabilities"]);
    let terminal = capabilities["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|command| command["name"] == "terminal")
        .unwrap();
    assert_eq!(
        terminal["subcommands"],
        json!(["list", "show", "add", "edit", "remove", "select", "deselect"])
    );
    let script = cli.success(&["completions", "bash"])["script"]
        .as_str()
        .unwrap()
        .to_owned();
    for path in ["'aitd terminal add'", "'aitd export terminals'"] {
        assert!(script.contains(path), "{path}");
    }
    assert!(script.contains("--touch-unknown"));

    cli.success(&["project", "close", "--discard"]);
    for args in [
        ["terminal", "list"].as_slice(),
        &["terminal", "select", "minimum-vt2"],
        &["validate", "--all-terminals"],
        &["export", "terminals", "--output-dir", "x"],
    ] {
        let error = cli.failure(3, args);
        assert_eq!(error["error"]["code"], "PROJECT_NOT_OPEN", "{args:?}");
    }
}
