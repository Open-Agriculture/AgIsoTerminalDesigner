//! Small pools for the text and downgrade tests.

use crate::terminal::{
    downgrade::apply_downgrades, AdaptedPool, ReferenceDesign, TerminalDiagnostic, TerminalProfile,
};
use ag_iso_stack::object_pool::{
    object::*,
    object_attributes::{FontSize, NonProportionalFontSize, ObjectRef, Point, VerticalAlignment},
    vt_version::VtVersion,
    ObjectId, ObjectPool, ObjectType,
};
use std::collections::BTreeMap;

pub const MASK: u16 = 1;
pub const FONT: u16 = 2;

pub struct Fixture {
    pub pool: ObjectPool,
    pub names: BTreeMap<u16, String>,
    pub allowed_references: BTreeMap<u16, Vec<u16>>,
    pub profile: TerminalProfile,
}

impl Fixture {
    /// A VT3 terminal without touchscreen and a pool with one 12x16 font.
    pub fn new(objects: impl IntoIterator<Item = Object>) -> Self {
        let mut pool = ObjectPool::new();
        pool.add(font(FONT, NonProportionalFontSize::Px12x16));
        for object in objects {
            pool.add(object);
        }
        Self {
            pool,
            names: BTreeMap::new(),
            allowed_references: BTreeMap::new(),
            profile: TerminalProfile {
                name: "Test".into(),
                vt_version: 3,
                mask_size: 200,
                designator_width: 60,
                designator_height: 60,
                touchscreen: Some(false),
                font_sizes: None,
            },
        }
    }

    pub fn design(&self) -> ReferenceDesign<'_> {
        ReferenceDesign {
            pool: &self.pool,
            names: &self.names,
            allowed_references: &self.allowed_references,
            mask_size: self.profile.mask_size,
            soft_key_size: self.profile.designator(),
            vt_version: VtVersion::Version4,
        }
    }

    pub fn downgraded(&self) -> AdaptedPool {
        let mut adapted = AdaptedPool {
            pool: self.pool.clone(),
            changes: Vec::new(),
            diagnostics: Vec::new(),
        };
        apply_downgrades(&mut adapted, &self.design(), &self.profile);
        adapted
    }
}

pub fn get(pool: &ObjectPool, id: u16) -> &Object {
    pool.object_by_id(ObjectId::new(id).unwrap()).unwrap()
}

/// The messages of all diagnostics with this code for the object.
pub fn messages(diagnostics: &[TerminalDiagnostic], code: &str, id: u16) -> Vec<String> {
    diagnostics
        .iter()
        .filter(|d| d.code == code && d.objects[0].id == id)
        .map(|d| d.message.clone())
        .collect()
}

/// A default object with an ID, adjusted by `edit`.
macro_rules! builder {
    ($name:ident, $kind:ident) => {
        pub fn $name(id: u16, edit: impl FnOnce(&mut $kind)) -> Object {
            let mut object = crate::default_object(ObjectType::$kind);
            object.mut_id().set_value(id).unwrap();
            if let Object::$kind(object) = &mut object {
                edit(object);
            }
            object
        }
    };
}
builder!(working_set, WorkingSet);
builder!(data_mask, DataMask);
builder!(container, Container);
builder!(button, Button);
builder!(key, Key);
builder!(rectangle, OutputRectangle);
builder!(string_variable, StringVariable);
builder!(number_variable, NumberVariable);
builder!(font_attributes, FontAttributes);
builder!(object_pointer, ObjectPointer);
builder!(input_list, InputList);
builder!(output_string, OutputString);
builder!(input_string, InputString);
builder!(output_number, OutputNumber);
builder!(input_number, InputNumber);
builder!(macro_object, Macro);

pub fn font(id: u16, size: NonProportionalFontSize) -> Object {
    font_attributes(id, |font| font.font_size = FontSize::NonProportional(size))
}

pub fn children(refs: &[(u16, i16, i16)]) -> Vec<ObjectRef> {
    refs.iter()
        .map(|(id, x, y)| ObjectRef {
            id: ObjectId::new(*id).unwrap(),
            offset: Point { x: *x, y: *y },
        })
        .collect()
}

pub fn mask(refs: &[(u16, i16, i16)]) -> Object {
    data_mask(MASK, |mask| mask.object_refs = children(refs))
}

/// An Output String in font [`FONT`] with vertical middle justification.
pub fn middle(id: u16, size: (u16, u16), text: &str) -> Object {
    output_string(id, |object| {
        (object.width, object.height) = size;
        object.font_attributes = FONT.into();
        object.justification.vertical = VerticalAlignment::Middle;
        object.value = text.into();
    })
}

pub fn commands(id: u16, commands: &[&[u8]]) -> Object {
    macro_object(id, |object| object.commands = commands.concat())
}

/// Change String Value with raw text bytes.
pub fn change_string(target: u8, text: &[u8]) -> Vec<u8> {
    let mut command = vec![0xB3, target, 0, text.len() as u8, 0];
    command.extend(text);
    command.resize(command.len().max(8), 0xFF);
    command
}

pub fn utf16(text: &str) -> VtString {
    VtString::Encoded {
        encoded_bytes: VtString::Text(text.into()).wire_bytes(),
    }
}
