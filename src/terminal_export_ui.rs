//! The File → Export for Terminals… window.

use crate::{
    designer_settings::{height_above_footer, max_window_height},
    terminal_profiles_ui::profile_summary,
    terminal_report_ui::{change_text, counted, finding_text, readiness_label, Evaluations},
};
use ag_iso_terminal_designer::{
    terminal::{AdaptationChange, Exactness, TerminalDiagnostic, TerminalEntry, TerminalReport},
    ui_style, EditorProject,
};
use eframe::egui;
use std::collections::BTreeSet;

/// Entries listed per terminal; the exported report holds all of them.
const LISTED: usize = 50;

/// Chooses terminals and shows what an export would produce for each.
#[derive(Default)]
pub struct TerminalExport {
    open: bool,
    /// Chosen terminal IDs. Choosing here does not change the project targets.
    chosen: BTreeSet<String>,
    evaluations: Evaluations,
}

/// What matters before exporting to one terminal.
struct Readiness<'a> {
    ready: bool,
    blocking: Vec<&'a TerminalDiagnostic>,
    approximate: Vec<&'a AdaptationChange>,
    warnings: usize,
}

impl<'a> Readiness<'a> {
    fn new(report: &'a TerminalReport) -> Self {
        Self {
            ready: report.export_ready,
            blocking: report
                .diagnostics
                .iter()
                .filter(|finding| finding.blocks_export())
                .collect(),
            approximate: report
                .changes
                .iter()
                .filter(|change| change.exactness == Exactness::Approximate)
                .collect(),
            warnings: report.export_warnings(),
        }
    }
}

impl TerminalExport {
    /// Open the window with the project's targets chosen.
    pub fn open(&mut self, project: &EditorProject) {
        self.open = true;
        self.chosen = project
            .terminal_settings()
            .targets()
            .into_iter()
            .map(|terminal| terminal.id)
            .collect();
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Draw the window. Returns the terminals to export once confirmed.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        project: &EditorProject,
    ) -> Option<Vec<TerminalEntry>> {
        if !self.open {
            return None;
        }
        let terminals = project.terminal_settings().targets_first();
        if !self.evaluations.refresh(project, &terminals) {
            ctx.request_repaint();
        }
        let mut open = true;
        let mut cancel = false;
        let mut export = false;
        egui::Window::new("Export for Terminals")
            .open(&mut open)
            .collapsible(false)
            .default_size([560.0, 640.0])
            .max_height(max_window_height(ctx))
            .show(ctx, |ui| {
                ui.add(
                    egui::Label::new(
                        "Each chosen terminal gets a folder with an IOP adapted to its size and \
                         VT version, and a report of every change. All folders go into one ZIP.",
                    )
                    .wrap(),
                );
                ui.small("The project and the ordinary Export IOP… are not affected.");
                ui.separator();
                // The footer has the buttons and up to two lines of text.
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height(height_above_footer(ui, 96.0))
                    .show(ui, |ui| {
                        for terminal in &terminals {
                            self.terminal(ui, project, terminal);
                        }
                    });
                ui.separator();
                let chosen = self.chosen_terminals(&terminals);
                self.outcome(ui, &chosen);
                ui.horizontal(|ui| {
                    export = ui
                        .add_enabled(!chosen.is_empty(), egui::Button::new("Export ZIP…"))
                        .on_disabled_hover_text("Choose at least one terminal.")
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if cancel || !open {
            self.close();
        }
        export.then(|| self.chosen_terminals(&terminals))
    }

    /// The chosen terminals that still exist, in the order listed.
    fn chosen_terminals(&self, terminals: &[TerminalEntry]) -> Vec<TerminalEntry> {
        terminals
            .iter()
            .filter(|terminal| self.chosen.contains(&terminal.id))
            .cloned()
            .collect()
    }

    /// Say how many terminals are exported, and which will not get an IOP.
    fn outcome(&self, ui: &mut egui::Ui, chosen: &[TerminalEntry]) {
        let blocked = chosen
            .iter()
            .filter(|terminal| {
                matches!(
                    self.evaluations.get(&terminal.id),
                    Some(Ok(evaluation)) if !evaluation.report().export_ready
                )
            })
            .count();
        let mut text = egui::RichText::new(outcome_text(chosen.len(), blocked));
        if blocked > 0 {
            text = text.color(ui.visuals().warn_fg_color);
        }
        ui.add(egui::Label::new(text).wrap());
    }

    fn terminal(&mut self, ui: &mut egui::Ui, project: &EditorProject, terminal: &TerminalEntry) {
        let mut chosen = self.chosen.contains(&terminal.id);
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut chosen, &terminal.profile.name).changed() {
                if chosen {
                    self.chosen.insert(terminal.id.clone());
                } else {
                    self.chosen.remove(&terminal.id);
                }
            }
            match self.evaluations.get(&terminal.id) {
                None => {
                    ui.weak("Checking…");
                }
                Some(Err(_)) => {
                    ui.colored_label(ui.visuals().error_fg_color, "Not checked");
                }
                Some(Ok(evaluation)) => readiness_label(ui, evaluation.report().export_ready),
            }
        });
        ui.push_id(&terminal.id, |ui| {
            ui.indent("details", |ui| {
                ui.weak(profile_summary(&terminal.profile));
                match self.evaluations.get(&terminal.id) {
                    None => {}
                    Some(Err(error)) => {
                        ui_style::error_text(ui, error);
                    }
                    Some(Ok(evaluation)) => readiness(ui, project, evaluation.report()),
                }
            });
        });
    }
}

fn readiness(ui: &mut egui::Ui, project: &EditorProject, report: &TerminalReport) {
    let readiness = Readiness::new(report);
    if !readiness.ready {
        ui.label("Exports the report only, without an IOP.");
        listed(
            ui,
            "blocking",
            &counted(readiness.blocking.len(), "blocking error"),
            true,
            readiness
                .blocking
                .iter()
                .map(|finding| finding_text(project, finding)),
        );
    }
    if readiness.approximate.is_empty() {
        ui.label("No approximations");
    } else {
        listed(
            ui,
            "approximate",
            &counted(readiness.approximate.len(), "approximation"),
            false,
            readiness
                .approximate
                .iter()
                .map(|change| format!("{}. {}", change_text(project, change), change.reason)),
        );
    }
    if readiness.warnings > 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            counted(readiness.warnings, "warning"),
        );
    }
}

/// A collapsible list that states how many entries it leaves out.
fn listed(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    open: bool,
    entries: impl ExactSizeIterator<Item = String>,
) {
    let hidden = entries.len().saturating_sub(LISTED);
    egui::CollapsingHeader::new(title)
        .id_salt(id)
        .icon(ui_style::collapsing_icon)
        .default_open(open)
        .show(ui, |ui| {
            for entry in entries.take(LISTED) {
                ui.add(egui::Label::new(entry).wrap());
            }
            if hidden > 0 {
                ui.weak(format!("{hidden} more are listed in the exported report."));
            }
        });
}

/// What exporting `chosen` terminals gives.
fn outcome_text(chosen: usize, blocked: usize) -> String {
    let chosen_text = counted(chosen, "terminal");
    match (chosen, blocked) {
        (0, _) => "No terminals chosen.".into(),
        (_, 0) => format!("{chosen_text} chosen."),
        (chosen, blocked) if chosen == blocked => {
            format!("{chosen_text} chosen, all blocked: the ZIP will contain reports only.")
        }
        (_, 1) => format!("{chosen_text} chosen. 1 is blocked and gets a report without an IOP."),
        (_, blocked) => {
            format!("{chosen_text} chosen. {blocked} are blocked and get a report without an IOP.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ag_iso_terminal_designer::{terminal::DesignStage, ValidationSeverity};

    #[test]
    fn the_outcome_says_how_many_terminals_are_chosen_and_blocked() {
        for (chosen, blocked, expected) in [
            (0, 0, "No terminals chosen."),
            (1, 0, "1 terminal chosen."),
            (5, 0, "5 terminals chosen."),
            (
                1,
                1,
                "1 terminal chosen, all blocked: the ZIP will contain reports only.",
            ),
            (
                5,
                1,
                "5 terminals chosen. 1 is blocked and gets a report without an IOP.",
            ),
            (
                5,
                4,
                "5 terminals chosen. 4 are blocked and get a report without an IOP.",
            ),
        ] {
            assert_eq!(outcome_text(chosen, blocked), expected);
        }
    }

    #[test]
    fn readiness_counts_only_what_affects_the_exported_design() {
        use ag_iso_terminal_designer::terminal::{ChangeKind, DiagnosticCategory, ObjectIdentity};
        let project = crate::terminal_ui_tests::sample(1);
        let terminal = project.terminal_settings().find("minimum-vt6").unwrap();
        let mut report = project
            .evaluate_terminal(&terminal)
            .unwrap()
            .report()
            .clone();
        let finding = |severity, stage| {
            TerminalDiagnostic::new("CODE", severity, DiagnosticCategory::Text, stage, "message")
        };
        report.diagnostics = vec![
            finding(ValidationSeverity::Error, DesignStage::Unscaled),
            finding(ValidationSeverity::Error, DesignStage::Adapted),
            finding(ValidationSeverity::Warning, DesignStage::Unscaled),
            finding(ValidationSeverity::Warning, DesignStage::Adapted),
            finding(ValidationSeverity::Warning, DesignStage::Adapted),
            finding(ValidationSeverity::Info, DesignStage::Adapted),
        ];
        let change = |exactness| AdaptationChange {
            object: ObjectIdentity { id: 3, name: None },
            property: "width".into(),
            original: 2.into(),
            adapted: 1.into(),
            kind: ChangeKind::Geometry,
            exactness,
            reason: "Scaled".into(),
        };
        report.changes = vec![change(Exactness::Exact), change(Exactness::Approximate)];
        let readiness = Readiness::new(&report);
        assert_eq!(readiness.blocking.len(), 1);
        assert_eq!(readiness.warnings, 2);
        assert_eq!(readiness.approximate.len(), 1);
    }
}
