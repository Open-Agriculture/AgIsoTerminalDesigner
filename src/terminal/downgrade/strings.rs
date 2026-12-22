//! Unicode strings in the 8-bit character sets of VT2 and VT3.

use super::{Change, Downgrade};
use crate::terminal::{
    report::Exactness,
    text_fit::{
        pool_view::PoolView,
        texts::{self, TextBox},
    },
};
use ag_iso_stack::object_pool::{
    object::{Object, VtString},
    object_attributes::FontType,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Convert UTF-16 strings to text that the export encodes in the character set
/// of the fonts showing it. Strings with other characters keep their bytes,
/// and validation reports them.
pub(super) fn replace_wide_strings(downgrade: &mut Downgrade<'_>) {
    let mut converter = Converter::default();
    let mut values = Vec::new();
    let mut commands = Vec::new();
    {
        let view = PoolView::new(&downgrade.adapted.pool);
        let consumers = consumers(&view);
        let shown: HashSet<_> = view
            .pool
            .objects()
            .iter()
            .filter_map(TextBox::of)
            .filter_map(|text_box| text_box.variable.0.map(|id| id.value()))
            .collect();
        for (index, object) in view.pool.objects().iter().enumerate() {
            let id = object.id().value();
            let value = match object {
                Object::StringVariable(o) => &o.value,
                // The exported record has no own value next to a variable.
                Object::InputString(o) if o.variable_reference.0.is_none() => &o.value,
                Object::OutputString(o) if o.variable_reference.0.is_none() => &o.value,
                _ => continue,
            };
            if let VtString::Encoded { encoded_bytes } = value {
                let Some(converted) = converter.convert(encoded_bytes, &consumers, id) else {
                    continue;
                };
                // Text only gets the character set of the fonts that show it
                // from the start; the export stores other text as ISO 8859-1.
                let has_font = !matches!(object, Object::StringVariable(_)) || shown.contains(&id);
                if has_font || converter.latin1(&converted.text).as_ref() == Some(&converted.bytes)
                {
                    values.push((index, id, converted));
                }
            }
        }
        for command in view.commands().iter().filter(|c| c.bytes[0] == 0xB3) {
            let target = command.u16_at(1);
            if !holds_string(view.get(target)) {
                continue;
            }
            if let Some(converted) = converter.convert(command.string_bytes(), &consumers, target) {
                commands.push((
                    command.macro_id,
                    (command.object_index, command.position),
                    change_string_command(target, &converted.bytes),
                    converted.encoding,
                ));
            }
        }
    }
    const REASON: &str = "Unicode strings require VT4; every character exists in the font's \
                          8-bit character set";
    for (index, id, converted) in values {
        match &mut downgrade.adapted.pool.objects_mut()[index] {
            Object::StringVariable(o) => o.value = VtString::Text(converted.text),
            Object::InputString(o) => o.value = VtString::Text(converted.text),
            Object::OutputString(o) => o.value = VtString::Text(converted.text),
            _ => continue,
        }
        let change = Change::new("value.encoding", "UTF-16", converted.encoding);
        downgrade.record(id, change, Exactness::Exact, REASON);
        downgrade.note(
            id,
            Exactness::Exact,
            format!("Unicode text is stored as {}", converted.encoding),
        );
    }
    let mut edits = BTreeMap::new();
    for (id, address, bytes, encoding) in commands {
        edits.insert(address, bytes);
        let property = format!("commands[{}].value.encoding", address.1);
        let change = Change::new(&property, "UTF-16", encoding);
        downgrade.record(id, change, Exactness::Exact, REASON);
        downgrade.note(
            id,
            Exactness::Exact,
            format!(
                "Unicode text in command {} is stored as {encoding}",
                address.1 + 1
            ),
        );
    }
    downgrade.rewrite_commands(edits);
}

fn holds_string(object: Option<&Object>) -> bool {
    matches!(
        object,
        Some(Object::InputString(_) | Object::OutputString(_) | Object::StringVariable(_))
    )
}

/// Character sets that show each string, by the object holding the string.
/// `None` when a font is missing, so the character set is unknown.
fn consumers(view: &PoolView<'_>) -> HashMap<u16, Option<Vec<FontType>>> {
    let mut consumers: HashMap<u16, Option<Vec<FontType>>> = HashMap::new();
    for text_box in view.pool.objects().iter().filter_map(TextBox::of) {
        let fonts = texts::fonts(view, &text_box);
        for (id, _) in text_box.value_objects(view) {
            let types = consumers.entry(id).or_insert_with(|| Some(Vec::new()));
            match (types.as_mut(), &fonts) {
                (Some(types), Some(fonts)) => types.extend(fonts.iter().map(|font| font.font_type)),
                _ => *types = None,
            }
        }
    }
    consumers
}

struct Converted {
    text: String,
    bytes: Vec<u8>,
    encoding: &'static str,
}

#[derive(Default)]
struct Converter {
    encoders: HashMap<u8, HashMap<char, u8>>,
}

impl Converter {
    /// Convert UTF-16 bytes when all character sets showing the string encode
    /// it as the same bytes. A string that nothing shows uses ISO 8859-1, as
    /// the export does.
    fn convert(
        &mut self,
        bytes: &[u8],
        consumers: &HashMap<u16, Option<Vec<FontType>>>,
        id: u16,
    ) -> Option<Converted> {
        if !texts::is_wide(bytes) {
            return None;
        }
        let font_types = match consumers.get(&id) {
            Some(types) => types.as_deref()?,
            None => &[FontType::Latin1],
        };
        let text = VtString::Encoded {
            encoded_bytes: bytes.to_vec(),
        }
        .decode(FontType::Latin1)
        .ok()?;
        let bytes =
            crate::vt_strings::encode_for_consumers(&text, font_types, &mut self.encoders).ok()?;
        Some(Converted {
            text,
            bytes,
            encoding: encoding_name(*font_types.first()?),
        })
    }

    fn latin1(&mut self, text: &str) -> Option<Vec<u8>> {
        crate::vt_strings::encode_for_consumers(text, &[FontType::Latin1], &mut self.encoders).ok()
    }
}

fn encoding_name(font_type: FontType) -> &'static str {
    match font_type {
        FontType::Latin1 => "ISO 8859-1",
        FontType::Latin9 => "ISO 8859-15",
        FontType::Latin2 => "ISO 8859-2",
        FontType::Latin4 => "ISO 8859-4",
        FontType::Cyrillic => "ISO 8859-5",
        FontType::Greek => "ISO 8859-7",
        FontType::Reserved(_) | FontType::Proprietary(_) => "8-bit",
    }
}

/// A Change String Value command. A UTF-16 text becomes shorter, so its length
/// always fits.
fn change_string_command(target: u16, text: &[u8]) -> Vec<u8> {
    let mut command = vec![0xB3];
    command.extend(target.to_le_bytes());
    command.extend((text.len() as u16).to_le_bytes());
    command.extend(text);
    command.resize(command.len().max(8), 0xFF);
    command
}
