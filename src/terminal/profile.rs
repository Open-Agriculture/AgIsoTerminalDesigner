//! Terminal profiles: built-in measurements and project-specific terminals.

use ag_iso_stack::object_pool::{
    object_attributes::NonProportionalFontSize, vt_version::VtVersion,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Common square data mask sizes, offered next to custom dimensions.
pub const COMMON_MASK_SIZES: [u16; 6] = [200, 240, 320, 400, 480, 800];

/// Every fixed font size, smallest first.
pub const FIXED_FONT_SIZES: [NonProportionalFontSize; 15] = [
    NonProportionalFontSize::Px6x8,
    NonProportionalFontSize::Px8x8,
    NonProportionalFontSize::Px8x12,
    NonProportionalFontSize::Px12x16,
    NonProportionalFontSize::Px16x16,
    NonProportionalFontSize::Px16x24,
    NonProportionalFontSize::Px24x32,
    NonProportionalFontSize::Px32x32,
    NonProportionalFontSize::Px32x48,
    NonProportionalFontSize::Px48x64,
    NonProportionalFontSize::Px64x64,
    NonProportionalFontSize::Px64x96,
    NonProportionalFontSize::Px96x128,
    NonProportionalFontSize::Px128x128,
    NonProportionalFontSize::Px128x192,
];

/// The capabilities of one physical terminal. `None` means the terminal did
/// not report the capability; it is never silently treated as known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalProfile {
    pub name: String,
    /// VT2 through VT6.
    pub vt_version: u8,
    /// Side of the square data mask in terminal pixels.
    pub mask_size: u16,
    /// Soft key designator width in terminal pixels.
    pub designator_width: u16,
    pub designator_height: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touchscreen: Option<bool>,
    /// Supported fixed font sizes, stored as `"6x8"`. 6×8 is always supported.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "font_size_names"
    )]
    pub font_sizes: Option<Vec<NonProportionalFontSize>>,
}

impl TerminalProfile {
    pub fn vt_version(&self) -> VtVersion {
        VtVersion::try_from(self.vt_version).unwrap_or(VtVersion::Version6)
    }

    pub fn designator(&self) -> (u16, u16) {
        (self.designator_width, self.designator_height)
    }

    /// Fixed sizes usable on this terminal, smallest first. Unreported font
    /// support assumes every size; 6×8 is always included.
    pub fn usable_font_sizes(&self) -> Vec<NonProportionalFontSize> {
        FIXED_FONT_SIZES
            .into_iter()
            .filter(|size| {
                *size == NonProportionalFontSize::Px6x8
                    || self
                        .font_sizes
                        .as_ref()
                        .is_none_or(|supported| supported.contains(size))
            })
            .collect()
    }

    /// Every capability that is assumed, not known.
    pub fn assumptions(&self) -> Vec<Assumption> {
        [
            (self.font_sizes.is_none(), Assumption::FixedFontSizes),
            (self.vt_version >= 4, Assumption::ProportionalFonts),
            (self.touchscreen.is_none(), Assumption::Touchscreen),
        ]
        .into_iter()
        .filter_map(|(assumed, assumption)| assumed.then_some(assumption))
        .collect()
    }

    pub fn validate(&self) -> Result<(), String> {
        if terminal_id(&self.name).is_empty() {
            return Err("A terminal name needs at least one letter or digit.".into());
        }
        if self.name.chars().any(char::is_control) || self.name.trim() != self.name {
            return Err(format!(
                "Terminal name {:?} must not contain control characters or outer spaces.",
                self.name
            ));
        }
        if !(2..=6).contains(&self.vt_version) {
            return Err(format!(
                "Terminal {}: choose VT2 through VT6, not VT{}.",
                self.name, self.vt_version
            ));
        }
        if self.mask_size == 0 || self.designator_width == 0 || self.designator_height == 0 {
            return Err(format!(
                "Terminal {}: mask and designator dimensions must be greater than zero.",
                self.name
            ));
        }
        Ok(())
    }
}

/// A capability a profile does not state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assumption {
    FixedFontSizes,
    ProportionalFonts,
    Touchscreen,
}

impl Assumption {
    pub fn text(self) -> &'static str {
        match self {
            Self::FixedFontSizes => {
                "Supported font sizes are not reported; all standard fixed sizes are assumed."
            }
            Self::ProportionalFonts => "Proportional fonts are assumed to be supported.",
            Self::Touchscreen => "Touchscreen availability is not reported.",
        }
    }

    pub fn guidance(self) -> &'static str {
        match self {
            Self::FixedFontSizes | Self::Touchscreen => {
                "Enter the terminal's reported capabilities in a custom profile."
            }
            Self::ProportionalFonts => "Check proportional text on the physical terminal.",
        }
    }
}

/// `6x8` for a fixed font size.
pub fn font_size_name(size: NonProportionalFontSize) -> String {
    format!("{}x{}", size.width(), size.height())
}

/// Parse `6x8` (or `6×8`).
pub fn parse_font_size(text: &str) -> Result<NonProportionalFontSize, String> {
    let normalized = text.trim().to_lowercase().replace('×', "x");
    FIXED_FONT_SIZES
        .into_iter()
        .find(|size| font_size_name(*size) == normalized)
        .ok_or_else(|| {
            format!(
                "Unknown fixed font size '{text}'. Choose from: {}.",
                FIXED_FONT_SIZES.map(font_size_name).join(", ")
            )
        })
}

mod font_size_names {
    use super::*;
    use serde::{de::Error, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        sizes: &Option<Vec<NonProportionalFontSize>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        sizes
            .as_ref()
            .map(|sizes| {
                sizes
                    .iter()
                    .copied()
                    .map(font_size_name)
                    .collect::<Vec<_>>()
            })
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Vec<NonProportionalFontSize>>, D::Error> {
        Option::<Vec<String>>::deserialize(deserializer)?
            .map(|names| {
                names
                    .iter()
                    .map(|name| parse_font_size(name).map_err(D::Error::custom))
                    .collect()
            })
            .transpose()
    }
}

/// Stable identifier derived from a terminal name: lowercase words joined by
/// hyphens. It names the terminal in saved selections, CLI arguments and
/// export folders, so names differing only in case or separators are equal.
pub fn terminal_id(name: &str) -> String {
    let mut id = String::new();
    let mut separator = false;
    for c in name.chars().flat_map(char::to_lowercase) {
        let expanded: &str = match c {
            'ä' | 'æ' => "ae",
            'ö' | 'ø' | 'œ' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            'å' => "aa",
            c if c.is_alphanumeric() => {
                if separator && !id.is_empty() {
                    id.push('-');
                }
                separator = false;
                id.push(c);
                continue;
            }
            _ => {
                separator = true;
                continue;
            }
        };
        if separator && !id.is_empty() {
            id.push('-');
        }
        separator = false;
        id.push_str(expanded);
    }
    // Windows refuses these as folder names, with or without an extension.
    let reserved = matches!(id.as_str(), "con" | "prn" | "aux" | "nul")
        || (id.chars().count() == 4
            && (id.starts_with("com") || id.starts_with("lpt"))
            && id.ends_with(|c: char| c.is_ascii_digit()));
    if reserved {
        id.insert_str(0, "terminal-");
    }
    id
}

/// A profile with its stable identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TerminalEntry {
    pub id: String,
    pub builtin: bool,
    pub profile: TerminalProfile,
}

/// Terminals measured in the field (issue #37) and the ISO minimums. Hardware
/// facts nobody reported stay unknown.
pub fn builtin_terminals() -> Vec<TerminalEntry> {
    let entry = |id: &str, name: &str, vt_version, mask_size, designator: (u16, u16), touch| {
        TerminalEntry {
            id: id.into(),
            builtin: true,
            profile: TerminalProfile {
                name: name.into(),
                vt_version,
                mask_size,
                designator_width: designator.0,
                designator_height: designator.1,
                touchscreen: touch,
                font_sizes: None,
            },
        }
    };
    vec![
        entry(
            "agiso-virtual-terminal",
            "AgIsoVirtualTerminal",
            4,
            480,
            (60, 60),
            Some(true),
        ),
        entry(
            "mueller-basic",
            "Müller BASIC Terminal",
            3,
            400,
            (120, 80),
            Some(false),
        ),
        entry(
            "amazone-amatron-3",
            "Amazone AMATRON 3",
            2,
            200,
            (60, 47),
            Some(false),
        ),
        entry("minimum-vt2", "Minimum VT2", 2, 200, (60, 32), None),
        entry("minimum-vt6", "Minimum VT6", 6, 480, (60, 60), None),
    ]
}

/// The project's custom terminals and its selected targets. Editor metadata:
/// it is saved in `.aitp` files and never written to an IOP.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalSettings {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<TerminalProfile>,
    /// IDs of the terminals this project targets, in display order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected: Vec<String>,
}

impl TerminalSettings {
    pub fn is_empty(&self) -> bool {
        self.custom.is_empty() && self.selected.is_empty()
    }

    /// Built-in terminals followed by the project's own.
    pub fn all(&self) -> Vec<TerminalEntry> {
        let mut entries = builtin_terminals();
        entries.extend(self.custom.iter().map(|profile| TerminalEntry {
            id: terminal_id(&profile.name),
            builtin: false,
            profile: profile.clone(),
        }));
        entries
    }

    /// Find a terminal by ID or by name, ignoring case and separators.
    pub fn find(&self, query: &str) -> Option<TerminalEntry> {
        let query = terminal_id(query);
        self.all()
            .into_iter()
            .find(|entry| entry.id == query || terminal_id(&entry.profile.name) == query)
    }

    /// The selected target terminals, in selection order.
    pub fn targets(&self) -> Vec<TerminalEntry> {
        let all = self.all();
        self.selected
            .iter()
            .filter_map(|id| all.iter().find(|entry| entry.id == *id).cloned())
            .collect()
    }

    /// Every terminal: the targets, then the others in table order.
    pub fn targets_first(&self) -> Vec<TerminalEntry> {
        let mut entries = self.targets();
        let others = self.all().into_iter();
        entries.extend(others.filter(|entry| !self.is_selected(&entry.id)));
        entries
    }

    pub fn is_selected(&self, id: &str) -> bool {
        self.selected.iter().any(|selected| selected == id)
    }

    /// Select or deselect a terminal by ID. Unknown IDs are refused.
    pub fn set_selected(&mut self, id: &str, selected: bool) -> Result<(), String> {
        if !self.all().iter().any(|entry| entry.id == id) {
            return Err(format!("Unknown terminal '{id}'."));
        }
        self.selected.retain(|current| current != id);
        if selected {
            self.selected.push(id.to_owned());
        }
        Ok(())
    }

    /// Add a custom terminal and return its ID.
    pub fn add(&mut self, profile: TerminalProfile) -> Result<String, String> {
        let mut candidate = self.clone();
        let id = terminal_id(&profile.name);
        candidate.custom.push(profile);
        candidate.validate()?;
        *self = candidate;
        Ok(id)
    }

    /// Replace a custom terminal; a renamed terminal stays selected.
    pub fn replace(&mut self, id: &str, profile: TerminalProfile) -> Result<String, String> {
        let mut candidate = self.clone();
        let index = candidate.custom_index(id)?;
        let new_id = terminal_id(&profile.name);
        candidate.custom[index] = profile;
        for selected in &mut candidate.selected {
            if selected == id {
                selected.clone_from(&new_id);
            }
        }
        candidate.validate()?;
        *self = candidate;
        Ok(new_id)
    }

    /// Remove a custom terminal, also from the selection.
    pub fn remove(&mut self, id: &str) -> Result<TerminalProfile, String> {
        let index = self.custom_index(id)?;
        self.selected.retain(|selected| selected != id);
        Ok(self.custom.remove(index))
    }

    fn custom_index(&self, id: &str) -> Result<usize, String> {
        if let Some(builtin) = builtin_terminals().into_iter().find(|entry| entry.id == id) {
            return Err(format!(
                "{} is a built-in terminal; duplicate it to make changes.",
                builtin.profile.name
            ));
        }
        self.custom
            .iter()
            .position(|profile| terminal_id(&profile.name) == id)
            .ok_or_else(|| format!("Unknown terminal '{id}'."))
    }

    /// A free name for a copy of `name`: `name copy`, `name copy 2`, …
    pub fn unique_name(&self, name: &str) -> String {
        if self.find(name).is_none() {
            return name.to_owned();
        }
        (1..)
            .map(|number| match number {
                1 => format!("{name} copy"),
                _ => format!("{name} copy {number}"),
            })
            .find(|candidate| self.find(candidate).is_none())
            .expect("an unbounded sequence has a free name")
    }

    /// Resolve what depends on the built-in terminals of the version that saved
    /// a project. A custom terminal whose name is taken gets a free one and
    /// stays selected; unknown and repeated targets are dropped.
    pub fn repair(&mut self) {
        let saved = std::mem::take(self);
        let mut ids = HashMap::new();
        // Terminals that keep their name come first, so that no other one gets
        // it.
        let mut names = Self::default();
        let keeps_name: Vec<bool> = saved
            .custom
            .iter()
            .map(|profile| {
                let free = names.find(&profile.name).is_none();
                if free {
                    names.custom.push(profile.clone());
                }
                free
            })
            .collect();
        for (mut profile, keeps_name) in saved.custom.into_iter().zip(keeps_name) {
            let id = terminal_id(&profile.name);
            if !keeps_name {
                profile.name = names.unique_name(&profile.name);
                names.custom.push(profile.clone());
            }
            ids.entry(id).or_insert_with(|| terminal_id(&profile.name));
            self.custom.push(profile);
        }
        let all = self.all();
        for id in saved.selected {
            let id = ids.get(&id).cloned().unwrap_or(id);
            if all.iter().any(|entry| entry.id == id) && !self.selected.contains(&id) {
                self.selected.push(id);
            }
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        for (index, profile) in self.custom.iter().enumerate() {
            profile.validate()?;
            let id = terminal_id(&profile.name);
            let taken = builtin_terminals()
                .iter()
                .any(|entry| entry.id == id || terminal_id(&entry.profile.name) == id)
                || self.custom[..index]
                    .iter()
                    .any(|other| terminal_id(&other.name) == id);
            if taken {
                return Err(format!(
                    "Another terminal is already called '{}' (case and separators are ignored).",
                    profile.name
                ));
            }
        }
        let all = self.all();
        for (index, id) in self.selected.iter().enumerate() {
            if !all.iter().any(|entry| entry.id == *id) {
                return Err(format!("Unknown selected terminal '{id}'."));
            }
            if self.selected[..index].contains(id) {
                return Err(format!("Terminal '{id}' is selected twice."));
            }
        }
        Ok(())
    }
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

    #[test]
    fn builtin_terminals_match_the_reported_measurements() {
        let rows: Vec<_> = builtin_terminals()
            .into_iter()
            .map(|entry| {
                let p = entry.profile;
                p.validate().unwrap();
                (
                    entry.id,
                    p.vt_version,
                    p.mask_size,
                    p.designator(),
                    p.touchscreen,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "agiso-virtual-terminal".to_owned(),
                    4,
                    480,
                    (60, 60),
                    Some(true)
                ),
                ("mueller-basic".to_owned(), 3, 400, (120, 80), Some(false)),
                (
                    "amazone-amatron-3".to_owned(),
                    2,
                    200,
                    (60, 47),
                    Some(false)
                ),
                ("minimum-vt2".to_owned(), 2, 200, (60, 32), None),
                ("minimum-vt6".to_owned(), 6, 480, (60, 60), None),
            ]
        );
    }

    #[test]
    fn unknown_capabilities_are_disclosed_and_6x8_is_always_usable() {
        let unknown = builtin_terminals().remove(3).profile;
        assert_eq!(unknown.usable_font_sizes().len(), FIXED_FONT_SIZES.len());
        assert_eq!(unknown.assumptions().len(), 2);
        let compact = compact();
        assert_eq!(
            compact.usable_font_sizes(),
            [
                NonProportionalFontSize::Px6x8,
                NonProportionalFontSize::Px8x12
            ]
        );
        assert!(compact.assumptions().is_empty());
    }

    #[test]
    fn profiles_round_trip_with_readable_font_sizes() {
        let settings = TerminalSettings {
            custom: vec![compact()],
            selected: vec!["compact".into(), "mueller-basic".into()],
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"8x12\""), "{json}");
        assert_eq!(
            serde_json::from_str::<TerminalSettings>(&json).unwrap(),
            settings
        );
        settings.validate().unwrap();
        assert_eq!(settings.targets()[0].profile.name, "Compact");
    }

    #[test]
    fn names_are_unique_ignoring_case_and_separators() {
        let mut settings = TerminalSettings::default();
        assert_eq!(settings.add(compact()).unwrap(), "compact");
        for name in ["COMPACT", "amazone_amatron 3", "Mueller Basic", " x", "--"] {
            let duplicate = TerminalProfile {
                name: name.into(),
                ..compact()
            };
            assert!(settings.add(duplicate).is_err(), "{name}");
        }
        assert_eq!(settings.custom.len(), 1);
        assert_eq!(settings.unique_name("Compact"), "Compact copy");
        assert_eq!(terminal_id("COM1"), "terminal-com1");
    }

    #[test]
    fn renaming_keeps_the_selection_and_removing_clears_it() {
        let mut settings = TerminalSettings::default();
        let id = settings.add(compact()).unwrap();
        settings.set_selected(&id, true).unwrap();
        let renamed = TerminalProfile {
            name: "Cab Left".into(),
            ..compact()
        };
        assert_eq!(settings.replace(&id, renamed).unwrap(), "cab-left");
        assert_eq!(settings.selected, ["cab-left"]);
        settings.remove("cab-left").unwrap();
        assert!(settings.is_empty());
        assert!(settings.remove("minimum-vt2").is_err());
    }
}
