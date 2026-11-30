//! Readable authoring of VT strings while retaining their wire encoding.

use ag_iso_stack::object_pool::{object::VtString, object_attributes::FontType};
use serde_json::Value;
use std::collections::HashMap;

/// Encode readable text into an explicitly encoded VT string property value.
/// `utf16le` includes the required BOM; other encodings use standard `FontType`
/// names. Unsupported character sets and unrepresentable characters fail.
pub fn encode(text: &str, encoding: &str) -> Result<Value, String> {
    let bytes = if encoding == "utf16le" {
        VtString::Text(text.to_owned()).wire_bytes()
    } else {
        let font: FontType = serde_json::from_value(Value::String(encoding.to_owned()))
            .map_err(|_| format!("Unknown string encoding '{encoding}'; choose utf16le, Latin1, Latin9, Latin2, Latin4, Cyrillic, or Greek"))?;
        let mut characters = HashMap::new();
        for byte in 0..=u8::MAX {
            let decoded = VtString::Encoded {
                encoded_bytes: vec![byte],
            }
            .decode(font)
            .map_err(|message| format!("{encoding}: {message}"))?;
            let mut chars = decoded.chars();
            if let (Some(character), None) = (chars.next(), chars.next()) {
                // Undefined table entries decode to U+FFFD. That replacement
                // character is not a representable character in these sets.
                if character != char::REPLACEMENT_CHARACTER {
                    characters.entry(character).or_insert(byte);
                }
            }
        }
        text.chars()
            .map(|character| {
                characters.get(&character).copied().ok_or_else(|| {
                    format!(
                        "Character U+{:04X} is not representable in {encoding}",
                        character as u32
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    serde_json::to_value(VtString::Encoded {
        encoded_bytes: bytes,
    })
    .map_err(|error| error.to_string())
}

/// Return an exact readable `(encoding, text)` for an encoded VT string value,
/// or `None` for ordinary property values. Invalid UTF-16 is rejected rather
/// than normalized. Legacy byte strings use the bijective Latin1 mapping.
pub fn export_value(value: &Value) -> Result<Option<(String, String)>, String> {
    if value.get("encoded_bytes").is_none() {
        return Ok(None);
    }
    let VtString::Encoded {
        encoded_bytes: bytes,
    } = serde_json::from_value::<VtString>(value.clone())
        .map_err(|error| format!("Invalid encoded VT string: {error}"))?
    else {
        return Ok(None);
    };
    let (encoding, text) = if bytes.starts_with(&[0xff, 0xfe]) {
        if bytes.len() % 2 != 0 {
            return Err("Encoded UTF-16LE string has an odd byte count".into());
        }
        let words = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
        let text = char::decode_utf16(words)
            .collect::<Result<String, _>>()
            .map_err(|_| "Encoded UTF-16LE string contains an unpaired surrogate".to_owned())?;
        ("utf16le".to_owned(), text)
    } else {
        (
            "Latin1".to_owned(),
            bytes.iter().map(|byte| char::from(*byte)).collect(),
        )
    };
    if encode(&text, &encoding)? != *value {
        return Err("Encoded VT string cannot be reproduced exactly as readable text".into());
    }
    Ok(Some((encoding, text)))
}

/// No VT string holds more than 65535 bytes.
fn check_length(length: usize) -> Result<(), String> {
    if length > usize::from(u16::MAX) {
        return Err(format!(
            "length={length} is longer than a VT string can be (65535)"
        ));
    }
    Ok(())
}

/// Pad text with trailing spaces to exactly `length` characters. Text that is
/// already longer is refused instead of cut off.
pub fn pad_text(text: &str, length: usize) -> Result<String, String> {
    check_length(length)?;
    let count = text.chars().count();
    if count > length {
        return Err(format!(
            "Text is {count} characters, longer than length={length}: '{text}'"
        ));
    }
    let mut padded = text.to_owned();
    padded.extend(std::iter::repeat_n(' ', length - count));
    Ok(padded)
}

/// Pad a string property value (plain text or encoded bytes) with trailing
/// spaces to `length` characters. UTF-16LE values grow by two bytes per space;
/// single-byte encodings by one (space is 0x20 in every VT code page).
pub fn pad_value(value: &Value, length: usize) -> Result<Value, String> {
    check_length(length)?;
    match serde_json::from_value::<VtString>(value.clone())
        .map_err(|_| "length= applies to string values only".to_owned())?
    {
        VtString::Text(text) => Ok(Value::String(pad_text(&text, length)?)),
        VtString::Encoded { mut encoded_bytes } => {
            let wide = encoded_bytes.starts_with(&[0xff, 0xfe]);
            let count = if wide {
                if encoded_bytes.len() % 2 != 0 {
                    return Err("Encoded UTF-16LE string has an odd byte count".into());
                }
                char::decode_utf16(
                    encoded_bytes[2..]
                        .chunks_exact(2)
                        .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
                )
                .collect::<Result<String, _>>()
                .map_err(|_| "Encoded UTF-16LE string contains an unpaired surrogate".to_owned())?
                .chars()
                .count()
            } else {
                encoded_bytes.len()
            };
            if count > length {
                return Err(format!(
                    "Text is {count} characters, longer than length={length}"
                ));
            }
            let space: &[u8] = if wide { &[b' ', 0] } else { b" " };
            encoded_bytes.extend(space.repeat(length - count));
            serde_json::to_value(VtString::Encoded { encoded_bytes })
                .map_err(|error| error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_plain_and_encoded_values_to_the_requested_length() {
        assert_eq!(pad_text("READY", 8).unwrap(), "READY   ");
        assert!(pad_text("TOO LONG", 3).is_err());
        assert_eq!(
            pad_value(&Value::String("OK".into()), 4).unwrap(),
            Value::String("OK  ".into())
        );
        let latin = encode("Ab", "Latin1").unwrap();
        assert_eq!(
            pad_value(&latin, 4).unwrap(),
            encode("Ab  ", "Latin1").unwrap()
        );
        let wide = encode("Ab", "utf16le").unwrap();
        assert_eq!(
            pad_value(&wide, 3).unwrap(),
            encode("Ab ", "utf16le").unwrap()
        );
        let dangling = serde_json::json!({"encoded_bytes": [0xff, 0xfe, 0x41, 0x00, 0x42]});
        assert!(pad_value(&dangling, 3).is_err());
    }
}
