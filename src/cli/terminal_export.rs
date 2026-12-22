//! Adapted exports for several terminals, packaged the same way for the CLI,
//! the desktop editor and the web app. Nothing here touches the filesystem.

use crate::{
    components::{ComponentError, ComponentResult},
    terminal::TerminalEntry,
    EditorProject,
};
use std::collections::BTreeMap;

/// One file of a terminal export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalExportFile {
    /// Relative, slash-separated path: `<terminal id>/project.iop` or
    /// `<terminal id>/report.json`.
    pub path: String,
    pub bytes: Vec<u8>,
}

/// The adapted IOP and report of each terminal, sorted by path. A terminal
/// that is not ready for export only gets its report. The same project and
/// terminals always give the same bytes.
pub fn terminal_export_files(
    project: &EditorProject,
    terminals: &[TerminalEntry],
) -> ComponentResult<Vec<TerminalExportFile>> {
    let mut files = BTreeMap::new();
    for terminal in terminals {
        let evaluation = project.evaluate_terminal(terminal)?;
        let failed = |message: String| {
            ComponentError::new(
                "TERMINAL_EXPORT_FAILED",
                format!("{}: {message}", terminal.profile.name),
            )
        };
        let report = evaluation.report();
        files.insert(
            format!("{}/report.json", terminal.id),
            report
                .to_json()
                .map_err(|error| failed(error.to_string()))?,
        );
        if report.export_ready {
            files.insert(
                format!("{}/project.iop", terminal.id),
                evaluation.export_iop().map_err(failed)?,
            );
        }
    }
    Ok(files
        .into_iter()
        .map(|(path, bytes)| TerminalExportFile { path, bytes })
        .collect())
}

/// [`terminal_export_files`] in a ZIP archive under `terminal-exports/`, with
/// fixed timestamps so repeated exports are byte-identical.
pub fn terminal_export_zip(
    project: &EditorProject,
    terminals: &[TerminalEntry],
) -> ComponentResult<Vec<u8>> {
    let files = terminal_export_files(project, terminals)?
        .into_iter()
        .map(|file| (format!("terminal-exports/{}", file.path), file.bytes))
        .collect();
    super::zip::CliProjectArchive { files }
        .to_zip()
        .map_err(|message| ComponentError::new("TERMINAL_EXPORT_FAILED", message))
}
