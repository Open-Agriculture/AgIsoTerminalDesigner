//! Read-only lookups over a pool and the commands in its Macro objects.

use ag_iso_stack::object_pool::{
    object::Object, vt_version::VtVersion, NullableObjectId, ObjectId, ObjectPool,
};
use std::collections::HashMap;

/// One command of a Macro object.
pub(in crate::terminal) struct MacroCommand<'a> {
    pub macro_id: u16,
    /// Position of the Macro in the pool's object list.
    pub object_index: usize,
    /// Position of the command in the Macro.
    pub position: usize,
    /// The whole command, padding included.
    pub bytes: &'a [u8],
}

impl MacroCommand<'_> {
    /// The object the command changes. Some commands start with another value.
    pub fn target(&self) -> Option<u16> {
        matches!(self.bytes[0], 0xA0..=0xA2 | 0xA5..=0xAD | 0xAF..=0xB8).then(|| self.u16_at(1))
    }

    pub fn u16_at(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.bytes[offset], self.bytes[offset + 1]])
    }

    /// The four-byte operand of Change Numeric Value and Change Attribute.
    pub fn value(&self) -> u32 {
        u32::from_le_bytes([self.bytes[4], self.bytes[5], self.bytes[6], self.bytes[7]])
    }

    /// The text bytes of Change String Value.
    pub fn string_bytes(&self) -> &[u8] {
        &self.bytes[5..5 + usize::from(self.u16_at(3))]
    }
}

/// A pool with its Macro commands indexed by the object they change.
///
/// Commands of Macros that cannot be decoded are left out: validation reports
/// such a Macro, and it blocks the export.
pub(in crate::terminal) struct PoolView<'a> {
    pub pool: &'a ObjectPool,
    commands: Vec<MacroCommand<'a>>,
    /// Commands by the object they change.
    by_target: HashMap<u16, Vec<usize>>,
    /// Change Child Location and Change Child Position commands by child.
    by_child: HashMap<u16, Vec<usize>>,
}

impl<'a> PoolView<'a> {
    pub fn new(pool: &'a ObjectPool) -> Self {
        let mut view = Self {
            pool,
            commands: Vec::new(),
            by_target: HashMap::new(),
            by_child: HashMap::new(),
        };
        for (object_index, object) in pool.objects().iter().enumerate() {
            if let Object::Macro(object) = object {
                view.add_commands(object_index, object.id.value(), &object.commands);
            }
        }
        view
    }

    fn add_commands(&mut self, object_index: usize, macro_id: u16, bytes: &'a [u8]) {
        let Ok(ranges) = crate::vt_macro_commands::macro_command_ranges(bytes, VtVersion::Version6)
        else {
            return;
        };
        for (position, range) in ranges.into_iter().enumerate() {
            let index = self.commands.len();
            let command = MacroCommand {
                macro_id,
                object_index,
                position,
                bytes: &bytes[range],
            };
            if let Some(target) = command.target() {
                self.by_target.entry(target).or_default().push(index);
            }
            if matches!(command.bytes[0], 0xA5 | 0xB4) {
                self.by_child
                    .entry(command.u16_at(3))
                    .or_default()
                    .push(index);
            }
            self.commands.push(command);
        }
    }

    pub fn get(&self, id: u16) -> Option<&'a Object> {
        self.pool.object_by_id(ObjectId::new(id).ok()?)
    }

    pub fn resolve(&self, id: NullableObjectId) -> Option<&'a Object> {
        self.pool.object_by_nullable_id(id)
    }

    /// Every readable Macro command, in pool order.
    pub fn commands(&self) -> &[MacroCommand<'a>] {
        &self.commands
    }

    /// Commands with this command byte that change the object, in pool order.
    pub fn commands_on(&self, id: u16, code: u8) -> impl Iterator<Item = &MacroCommand<'a>> {
        self.by_target
            .get(&id)
            .into_iter()
            .flatten()
            .map(|index| &self.commands[*index])
            .filter(move |command| command.bytes[0] == code)
    }

    /// Change Attribute commands for one attribute of the object.
    pub fn attribute_changes(&self, id: u16, aid: u8) -> impl Iterator<Item = &MacroCommand<'a>> {
        self.commands_on(id, 0xAF)
            .filter(move |command| command.bytes[3] == aid)
    }

    /// Commands that move the object within one of its parents.
    pub fn moves_of(&self, id: u16) -> impl Iterator<Item = &MacroCommand<'a>> {
        self.by_child
            .get(&id)
            .into_iter()
            .flatten()
            .map(|index| &self.commands[*index])
    }
}
