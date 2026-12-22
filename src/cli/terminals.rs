//! Terminal profile commands: edits, listings and readable compatibility text.

use crate::{
    terminal::{
        profile::{font_size_name, parse_font_size},
        AdaptationChange, ChangeKind, DesignStage, Exactness, ObjectIdentity, TerminalDiagnostic,
        TerminalEntry, TerminalProfile, TerminalReport, TerminalSettings,
    },
    EditorProject, ValidationSeverity,
};
use ag_iso_stack::object_pool::object_attributes::NonProportionalFontSize;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;

/// Profile values given to `terminal add` and `terminal edit`. Values that are
/// not given keep what the profile already has.
#[derive(Debug, Clone, Default, clap::Args, Serialize, Deserialize)]
pub struct TerminalValues {
    /// VT version, 2 through 6.
    #[arg(long, value_name = "VERSION", value_parser = clap::value_parser!(u8).range(2..=6))]
    pub vt: Option<u8>,
    /// Side of the square data mask in pixels.
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u16).range(1..))]
    pub mask: Option<u16>,
    /// Soft key designator size in pixels, for example 60x47.
    #[arg(long, value_name = "WxH", value_parser = parse_designator)]
    pub designator: Option<(u16, u16)>,
    /// The terminal has a touchscreen.
    #[arg(long, group = "touchscreen")]
    pub touch: bool,
    /// The terminal has no touchscreen.
    #[arg(long, group = "touchscreen")]
    pub no_touch: bool,
    /// The terminal did not report whether it has a touchscreen.
    #[arg(long, group = "touchscreen")]
    pub touch_unknown: bool,
    /// Supported fixed font sizes, for example 6x8,8x12. 6x8 is always
    /// supported; an empty list means no other size is.
    #[arg(long, value_name = "SIZES", value_parser = checked_font_sizes, conflicts_with = "fonts_unknown")]
    pub fonts: Option<String>,
    /// The terminal did not report its font sizes; all of them are assumed.
    #[arg(long)]
    pub fonts_unknown: bool,
}

impl TerminalValues {
    pub fn is_empty(&self) -> bool {
        self.vt.is_none()
            && self.mask.is_none()
            && self.designator.is_none()
            && !(self.touch || self.no_touch || self.touch_unknown)
            && self.fonts.is_none()
            && !self.fonts_unknown
    }

    /// A new profile from these values alone.
    pub fn new_profile(&self, name: String) -> Result<TerminalProfile, String> {
        let (Some(vt_version), Some(mask_size), Some((designator_width, designator_height))) =
            (self.vt, self.mask, self.designator)
        else {
            return Err(
                "A new terminal needs --vt, --mask and --designator, or --from NAME to copy \
                 another terminal's values"
                    .into(),
            );
        };
        let mut profile = TerminalProfile {
            name,
            vt_version,
            mask_size,
            designator_width,
            designator_height,
            touchscreen: None,
            font_sizes: None,
        };
        self.apply(&mut profile)?;
        Ok(profile)
    }

    fn apply(&self, profile: &mut TerminalProfile) -> Result<(), String> {
        profile.vt_version = self.vt.unwrap_or(profile.vt_version);
        profile.mask_size = self.mask.unwrap_or(profile.mask_size);
        (profile.designator_width, profile.designator_height) =
            self.designator.unwrap_or(profile.designator());
        if self.touch || self.no_touch || self.touch_unknown {
            profile.touchscreen = (!self.touch_unknown).then_some(self.touch);
        }
        if self.fonts_unknown {
            profile.font_sizes = None;
        } else if let Some(sizes) = &self.fonts {
            profile.font_sizes = Some(parse_font_sizes(sizes)?);
        }
        Ok(())
    }
}

fn parse_designator(text: &str) -> Result<(u16, u16), String> {
    text.to_lowercase()
        .replace('×', "x")
        .split_once('x')
        .and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)))
        .filter(|(width, height)| *width > 0 && *height > 0)
        .ok_or_else(|| "expected WIDTHxHEIGHT in pixels, for example 60x47".to_owned())
}

/// Sizes in the given order, so a rebuilt profile equals its source.
fn parse_font_sizes(text: &str) -> Result<Vec<NonProportionalFontSize>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    text.split(',').map(parse_font_size).collect()
}

fn checked_font_sizes(text: &str) -> Result<String, String> {
    parse_font_sizes(text).map(|_| text.to_owned())
}

fn font_size_list(sizes: &[NonProportionalFontSize]) -> String {
    sizes
        .iter()
        .copied()
        .map(font_size_name)
        .collect::<Vec<_>>()
        .join(",")
}

/// A terminal edit with symbolic targets, resolved when its batch is applied so
/// earlier commands in the batch can add or rename the terminal.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalEdit {
    Add {
        name: String,
        /// Copy the values that are not given from this terminal.
        from: Option<String>,
        values: TerminalValues,
    },
    Edit {
        terminal: String,
        name: Option<String>,
        values: TerminalValues,
    },
    Remove {
        terminal: String,
    },
    Select {
        terminals: Vec<String>,
        selected: bool,
    },
}

pub(crate) fn apply(project: &mut EditorProject, edit: TerminalEdit) -> Result<(), String> {
    let mut settings = project.terminal_settings().clone();
    match edit {
        TerminalEdit::Add { name, from, values } => {
            let profile = match from {
                Some(from) => {
                    let mut profile = find(&settings, &from)?.profile;
                    profile.name = name;
                    values.apply(&mut profile)?;
                    profile
                }
                None => values.new_profile(name)?,
            };
            settings.add(profile)?;
        }
        TerminalEdit::Edit {
            terminal,
            name,
            values,
        } => {
            let mut entry = custom(&settings, &terminal)?;
            if let Some(name) = name {
                entry.profile.name = name;
            }
            values.apply(&mut entry.profile)?;
            settings.replace(&entry.id, entry.profile)?;
        }
        TerminalEdit::Remove { terminal } => {
            let id = custom(&settings, &terminal)?.id;
            settings.remove(&id)?;
        }
        TerminalEdit::Select {
            terminals,
            selected,
        } => {
            for terminal in terminals {
                let id = find(&settings, &terminal)?.id;
                // Selecting a target again keeps its place in the order.
                if settings.is_selected(&id) != selected {
                    settings.set_selected(&id, selected)?;
                }
            }
        }
    }
    project
        .set_terminal_settings(settings)
        .map_err(|error| error.message)
}

/// Find a terminal by name or ID, ignoring case and separators.
pub fn find(settings: &TerminalSettings, query: &str) -> Result<TerminalEntry, String> {
    settings.find(query).ok_or_else(|| {
        let ids: Vec<_> = settings.all().into_iter().map(|entry| entry.id).collect();
        format!(
            "Unknown terminal '{query}'. Choose from: {}",
            ids.join(", ")
        )
    })
}

fn custom(settings: &TerminalSettings, query: &str) -> Result<TerminalEntry, String> {
    let entry = find(settings, query)?;
    if entry.builtin {
        return Err(format!(
            "{} is a built-in terminal and cannot be changed. Copy it with `terminal add NAME \
             --from {}`",
            entry.profile.name, entry.id
        ));
    }
    Ok(entry)
}

/// The terminals a command works on.
pub struct TerminalSelection {
    /// `named`, `targets`, or `all` when the project has no targets.
    pub kind: &'static str,
    pub terminals: Vec<TerminalEntry>,
}

impl TerminalSelection {
    /// The named terminals, each once, in the given order.
    pub fn named(settings: &TerminalSettings, names: &[String]) -> Result<Self, String> {
        let mut terminals: Vec<TerminalEntry> = Vec::new();
        for name in names {
            let entry = find(settings, name)?;
            if !terminals.contains(&entry) {
                terminals.push(entry);
            }
        }
        Ok(Self {
            kind: "named",
            terminals,
        })
    }

    /// The project's targets, or every terminal when none are selected.
    pub fn targets(settings: &TerminalSettings) -> Self {
        let targets = settings.targets();
        if targets.is_empty() {
            Self {
                kind: "all",
                terminals: settings.all(),
            }
        } else {
            Self {
                kind: "targets",
                terminals: targets,
            }
        }
    }

    /// A sentence for readable output when the choice was not the user's.
    pub fn note(&self) -> Option<&'static str> {
        (self.kind == "all").then_some(
            "No target terminals are selected, so every terminal is used. Choose targets with \
             `aitd terminal select NAME...`.",
        )
    }
}

/// Column order of readable `terminal list` output.
const COLUMNS: [&str; 10] = [
    "name",
    "id",
    "vt_version",
    "mask_size",
    "designator_width",
    "designator_height",
    "touchscreen",
    "font_sizes",
    "builtin",
    "selected",
];

/// One terminal's values. Capabilities it did not report are null.
fn terminal_value(settings: &TerminalSettings, entry: &TerminalEntry) -> Value {
    let profile = &entry.profile;
    json!({
        "id": entry.id,
        "name": profile.name,
        "builtin": entry.builtin,
        "selected": settings.is_selected(&entry.id),
        "vt_version": profile.vt_version,
        "mask_size": profile.mask_size,
        "designator_width": profile.designator_width,
        "designator_height": profile.designator_height,
        "touchscreen": profile.touchscreen,
        "font_sizes": profile.font_sizes.as_ref().map(|sizes| {
            sizes.iter().copied().map(font_size_name).collect::<Vec<_>>()
        }),
    })
}

pub fn list(settings: &TerminalSettings) -> Value {
    let terminals: Vec<_> = settings
        .all()
        .iter()
        .map(|entry| terminal_value(settings, entry))
        .collect();
    json!({"terminals": terminals, "columns": COLUMNS})
}

/// One terminal with the assumptions made about it: a list of sentences, or
/// one paragraph for readable output.
pub fn show(settings: &TerminalSettings, name: &str, readable: bool) -> Result<Value, String> {
    let entry = find(settings, name)?;
    let mut terminal = terminal_value(settings, &entry);
    let assumptions: Vec<_> = entry
        .profile
        .assumptions()
        .into_iter()
        .map(|assumption| assumption.text())
        .collect();
    terminal["assumptions"] = if readable {
        json!(assumptions.join(" "))
    } else {
        json!(assumptions)
    };
    Ok(json!({"terminal": terminal}))
}

/// The command that recreates a custom terminal exactly.
pub(crate) fn add_command(profile: &TerminalProfile) -> Vec<String> {
    let mut tokens: Vec<String> = vec!["terminal".into(), "add".into()];
    // A name such as `--vt` must follow `--` to be read as a name.
    let last = profile.name.starts_with('-');
    if !last {
        tokens.push(profile.name.clone());
    }
    tokens.extend([
        "--vt".into(),
        profile.vt_version.to_string(),
        "--mask".into(),
        profile.mask_size.to_string(),
        "--designator".into(),
        format!("{}x{}", profile.designator_width, profile.designator_height),
    ]);
    match profile.touchscreen {
        Some(true) => tokens.push("--touch".into()),
        Some(false) => tokens.push("--no-touch".into()),
        None => (),
    }
    if let Some(sizes) = &profile.font_sizes {
        tokens.extend(["--fonts".into(), font_size_list(sizes)]);
    }
    if last {
        tokens.extend(["--".into(), profile.name.clone()]);
    }
    tokens
}

/// A readable compatibility report: totals, every finding with errors first,
/// and the changes that only approximate the design.
pub fn report_text(report: &TerminalReport) -> String {
    let profile = &report.terminal;
    let mut text = format!(
        "{} ({}): VT{}, mask {}×{}, designator {}×{}\n",
        profile.name,
        report.terminal_id,
        profile.vt_version,
        profile.mask_size,
        profile.mask_size,
        profile.designator_width,
        profile.designator_height,
    );
    let mut line = |line: String| {
        let _ = writeln!(text, "  {line}");
    };
    line(format!(
        "Ready to export: {}",
        if report.export_ready { "yes" } else { "no" }
    ));
    line(match report.lowest_compatible_vt_version {
        Some(lowest) => format!(
            "Unchanged design accepted by: {} (lowest VT{lowest})",
            report
                .compatible_vt_versions
                .iter()
                .map(|version| format!("VT{version}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        None => "Unchanged design accepted by: no VT version".into(),
    });
    line(change_counts(report));
    line(format!(
        "Findings: {}, {}, {} informational",
        plural(report.count(ValidationSeverity::Error), "error"),
        plural(report.count(ValidationSeverity::Warning), "warning"),
        report.count(ValidationSeverity::Info),
    ));
    for diagnostic in &report.diagnostics {
        for part in finding_lines(diagnostic) {
            line(part);
        }
    }
    for change in approximations(report) {
        line(format!(
            "approximation {}, {}: {} → {}",
            object_name(&change.object),
            change.property,
            change.original,
            change.adapted
        ));
        line(format!("  {}", change.reason));
    }
    text.truncate(text.trim_end().len());
    text
}

fn change_counts(report: &TerminalReport) -> String {
    let count = |kind| report.changes.iter().filter(|c| c.kind == kind).count();
    format!(
        "Changes: {} ({} geometry, {} font, {} presentation, {} macro), {} approximate",
        report.changes.len(),
        count(ChangeKind::Geometry),
        count(ChangeKind::Font),
        count(ChangeKind::Presentation),
        count(ChangeKind::Macro),
        approximations(report).count(),
    )
}

/// Changes after which the terminal shows something close to, but not exactly,
/// the design.
pub fn approximations(report: &TerminalReport) -> impl Iterator<Item = &AdaptationChange> {
    report
        .changes
        .iter()
        .filter(|change| change.exactness == Exactness::Approximate)
}

fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn object_name(object: &ObjectIdentity) -> String {
    match &object.name {
        Some(name) => format!("{name} ({})", object.id),
        None => format!("object {}", object.id),
    }
}

fn finding_lines(diagnostic: &TerminalDiagnostic) -> Vec<String> {
    let severity = match diagnostic.severity {
        ValidationSeverity::Error => "error",
        ValidationSeverity::Warning => "warning",
        ValidationSeverity::Info => "info",
    };
    let stage = match diagnostic.stage {
        DesignStage::Unscaled => "unscaled",
        DesignStage::Adapted => "adapted",
    };
    let objects: Vec<_> = diagnostic.objects.iter().map(object_name).collect();
    let objects = if objects.is_empty() {
        String::new()
    } else {
        format!(" {}", objects.join(", "))
    };
    let mut lines = vec![format!(
        "{severity} [{stage}] {}{objects}: {}",
        diagnostic.code, diagnostic.message
    )];
    if !diagnostic.guidance.is_empty() {
        lines.push(format!("  {}", diagnostic.guidance));
    }
    lines
}

/// Why a terminal's adapted pool cannot be exported, one finding per line.
pub fn blocking_errors_text(report: &TerminalReport) -> String {
    let mut lines = vec![format!("{} is not ready to export:", report.terminal.name)];
    lines.extend(
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.blocks_export())
            .flat_map(finding_lines)
            .map(|line| format!("  {line}")),
    );
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::DiagnosticCategory;

    fn report() -> TerminalReport {
        let project = EditorProject::new_pool();
        let terminal = find(project.terminal_settings(), "mueller-basic").unwrap();
        let mut report = project
            .evaluate_terminal(&terminal)
            .unwrap()
            .report()
            .clone();
        report.changes.clear();
        report.diagnostics.clear();
        report
    }

    fn change(kind: ChangeKind, exactness: Exactness, property: &str) -> AdaptationChange {
        AdaptationChange {
            object: ObjectIdentity {
                id: 12,
                name: Some("Title".into()),
            },
            property: property.into(),
            original: json!("Middle"),
            adapted: json!("Top"),
            kind,
            exactness,
            reason: "VT3 has no vertical justification.".into(),
        }
    }

    #[test]
    fn readable_reports_count_changes_and_list_only_approximations() {
        use {ChangeKind as K, Exactness as E};
        let mut report = report();
        report.changes = vec![
            change(K::Geometry, E::Exact, "width"),
            change(K::Geometry, E::Exact, "height"),
            change(K::Font, E::Approximate, "font_size"),
            change(K::Presentation, E::Exact, "justification"),
            change(K::Macro, E::Exact, "commands[0].width"),
        ];
        let text = report_text(&report);
        assert!(
            text.contains(
                "Changes: 5 (2 geometry, 1 font, 1 presentation, 1 macro), 1 approximate"
            ),
            "{text}"
        );
        assert!(
            text.ends_with(
                "approximation Title (12), font_size: \"Middle\" → \"Top\"\n    \
                 VT3 has no vertical justification."
            ),
            "{text}"
        );
        for exact in ["width", "height", "justification:", "commands[0]"] {
            assert!(!text.contains(exact), "{exact}: {text}");
        }
    }

    #[test]
    fn blocking_errors_leave_out_warnings_and_unscaled_findings() {
        let mut report = report();
        let finding = |code: &str, severity, stage| {
            TerminalDiagnostic::new(
                code,
                severity,
                DiagnosticCategory::Compatibility,
                stage,
                "Too new",
            )
            .object(ObjectIdentity { id: 7, name: None })
            .guidance("Remove it.")
        };
        report.diagnostics = vec![
            finding("UNSCALED", ValidationSeverity::Error, DesignStage::Unscaled),
            finding("BLOCKING", ValidationSeverity::Error, DesignStage::Adapted),
            finding("WARNING", ValidationSeverity::Warning, DesignStage::Adapted),
        ];
        assert_eq!(
            blocking_errors_text(&report),
            "Müller BASIC Terminal is not ready to export:\n  \
             error [adapted] BLOCKING object 7: Too new\n    Remove it."
        );
        assert!(report_text(&report).contains("Findings: 2 errors, 1 warning, 0 informational"));
    }

    #[test]
    fn values_parse_as_documented() {
        assert_eq!(parse_designator("60x47"), Ok((60, 47)));
        assert_eq!(parse_designator("120X80"), Ok((120, 80)));
        assert_eq!(parse_designator("120×80"), Ok((120, 80)));
        for invalid in [
            "", "60", "x47", "60x", "60x0", "-60x47", "60x47x1", "70000x1",
        ] {
            assert!(parse_designator(invalid).is_err(), "{invalid}");
        }
        assert_eq!(parse_font_sizes(""), Ok(Vec::new()));
        assert_eq!(
            parse_font_sizes("8x12, 6×8").map(|sizes| font_size_list(&sizes)),
            Ok("8x12,6x8".into())
        );
        assert!(parse_font_sizes("6x8,").is_err());
    }
}
