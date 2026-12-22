//! Findings of the whole evaluation that depend on what the design can show.

use super::*;
use crate::terminal::{evaluate, TerminalEntry, TerminalReport};
use std::collections::BTreeSet;

impl Design {
    fn report(&self, profile: TerminalProfile) -> TerminalReport {
        let design = ReferenceDesign {
            pool: &self.pool,
            names: &self.names,
            allowed_references: &self.allowed,
            mask_size: self.mask_size,
            soft_key_size: self.designator,
            vt_version: self.version,
        };
        let terminal = TerminalEntry {
            id: "test".into(),
            builtin: false,
            profile,
        };
        evaluate(&design, &terminal, &[]).report().clone()
    }
}

/// Stage and objects of every finding with a code.
fn findings(report: &TerminalReport, code: &str) -> Vec<(DesignStage, Vec<u16>)> {
    report
        .diagnostics
        .iter()
        .filter(|finding| finding.code == code)
        .map(|finding| {
            let objects = finding.objects.iter().map(|object| object.id);
            (finding.stage, objects.collect())
        })
        .collect()
}

#[test]
fn a_loop_of_macros_gives_the_same_report_every_time() {
    let run = |id, next| {
        let commands = vec![0xBE, next, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        object!(Macro id, commands: commands)
    };
    let design = Design::new([object!(DataMask 1), run(5, 6), run(6, 7), run(7, 5)]);
    let reports: Vec<_> = (0..20).map(|_| design.report(small())).collect();
    let distinct: BTreeSet<_> = reports
        .iter()
        .map(|report| report.to_json().unwrap())
        .collect();
    assert_eq!(distinct.len(), 1);
    let loops = findings(&reports[0], "MACRO_EXECUTION_CYCLE");
    assert!(!loops.is_empty());
    for (_, objects) in loops {
        assert_eq!(objects, [5, 6, 7, 5]);
    }
}

/// An Input Boolean whose colour comes from a font, optionally also used by
/// text.
fn boolean(size: FontSize, text: bool) -> Design {
    let mut objects = vec![
        object!(DataMask 1, object_refs: children(&[(10, 0, 0), (11, 0, 96)])),
        object!(InputBoolean 10, width: 48, foreground_colour: null_or(20)),
        object!(FontAttributes 20, font_size: size),
    ];
    objects.push(if text {
        object!(OutputString 11, width: 240, height: 48, font_attributes: null_or(20))
    } else {
        object!(Container 11, width: 240, height: 48)
    });
    Design::new(objects)
}

#[test]
fn the_size_of_a_font_that_only_gives_a_colour_does_not_matter() {
    let smallest = fixed(NonProportionalFontSize::Px6x8);
    assert_eq!(boolean(smallest, false).scale(&small()).diagnostics, []);
    let adapted = boolean(smallest, true).scale(&small());
    assert_eq!(codes(&adapted), [("TERMINAL_FONT_MINIMUM", vec![20])]);
    // 200 pixels would become 333, which no font can have.
    let tall = FontSize::Proportional(200);
    let large = terminal(4, 800, (60, 60));
    assert_eq!(boolean(tall, false).scale(&large).diagnostics, []);
    assert!(blocked(&boolean(tall, true).scale(&large)));
    // Sizes the terminal does not have are still replaced.
    let old = terminal(3, 480, (60, 60));
    let adapted = boolean(FontSize::Proportional(20), false).scale(&old);
    assert_eq!(adapted.diagnostics, []);
    let font = converted!(adapted, FontAttributes 20);
    assert!(matches!(font.font_size, FontSize::NonProportional(_)));

    // The same goes for a macro that changes the colour, and has to give a size.
    let recoloured = |size, text, instruction: &str| {
        let mut design = boolean(size, text);
        let commands = macros::commands(&[instruction]);
        design.pool.add(object!(Macro 50, commands: commands));
        design
    };
    let to_6x8 = "change-font-attributes 20 4 0 0 0";
    let adapted = recoloured(smallest, false, to_6x8).scale(&small());
    assert_eq!(adapted.diagnostics, []);
    let adapted = recoloured(smallest, true, to_6x8).scale(&small());
    assert!(codes(&adapted).contains(&("TERMINAL_FONT_MINIMUM", vec![50, 20])));
    let to_200 = "change-font-attributes 20 4 200 0 128";
    let adapted = recoloured(tall, false, to_200).scale(&large);
    assert_eq!(adapted.diagnostics, []);
    assert!(blocked(&recoloured(tall, true, to_200).scale(&large)));
    let to_20 = "change-font-attributes 20 4 20 0 128";
    let adapted = recoloured(FontSize::Proportional(20), false, to_20).scale(&old);
    assert_eq!(adapted.diagnostics, []);
    let command = &converted!(adapted, Macro 50).commands;
    assert!(command[4] < 8 && command[6] == 0, "{command:?}");
}

#[test]
fn window_mask_children_outside_the_mask_are_reported() {
    let children = children(&[(12, 700, 10), (13, 100, 100)]);
    let rectangle = |id| object!(OutputRectangle id, width: 50, height: 50);
    let mut design = Design::new([
        object!(DataMask 1),
        object!(WindowMask 10, object_refs: children),
        rectangle(12),
        rectangle(13),
    ]);
    design.version = VtVersion::Version6;
    design.mask_size = 800;
    let report = design.report(terminal(6, 480, (60, 60)));
    assert_eq!(
        findings(&report, "TERMINAL_OUTSIDE_PARENT"),
        [(DesignStage::Unscaled, vec![12, 10])]
    );
}

#[test]
fn buttons_a_pointer_can_show_count_on_terminals_without_touch() {
    let buttons = |value, allowed: &[u16], commands: Vec<u8>| {
        let mut design = Design::new([
            object!(DataMask 1, object_refs: children(&[(10, 0, 0)])),
            object!(ObjectPointer 10, value: null_or(value)),
            object!(Container 11, width: 96, height: 48),
            object!(Container 12, width: 96, height: 48, object_refs: children(&[(13, 0, 0)])),
            object!(Button 13, width: 96, height: 48),
            object!(Macro 50, commands: commands),
        ]);
        design.allowed.insert(10, allowed.to_vec());
        let mut profile = small();
        profile.touchscreen = Some(false);
        let report = design.report(profile);
        findings(&report, "TERMINAL_BUTTONS_WITHOUT_TOUCH")
    };
    let nothing = || vec![0xAF, 1, 0, 1, 1, 0, 0, 0];
    let listed = [(DesignStage::Adapted, vec![13])];
    assert_eq!(buttons(12, &[], nothing()), listed);
    assert_eq!(buttons(11, &[], nothing()), []);
    assert_eq!(buttons(11, &[11, 12], nothing()), listed);
    // Change Numeric Value shows the container with the button.
    let show = vec![0xA8, 10, 0, 0xFF, 12, 0, 0, 0];
    assert_eq!(buttons(11, &[], show), listed);
}
