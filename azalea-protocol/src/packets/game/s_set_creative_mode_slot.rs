use std::io::{self, Cursor, Write};

use azalea_buf::{AzBuf, AzBufVar, BufReadError};
use azalea_inventory::{
    DataComponentPatch, ItemStack, ItemStackData, components::DataComponentUnion,
};
use azalea_protocol_macros::ServerboundGamePacket;
use azalea_registry::builtin::{DataComponentKind, ItemKind};

#[derive(Clone, Debug, PartialEq, ServerboundGamePacket)]
pub struct ServerboundSetCreativeModeSlot {
    pub slot_num: u16,
    pub item_stack: ItemStack,
}

// Creative slots don't use the plain ItemStack codec: since 1.21.5 the
// "untrusted" item encoding prefixes every component body with its byte
// length, so servers (and proxies) can skip bodies without knowing their
// shape.
impl AzBuf for ServerboundSetCreativeModeSlot {
    fn azalea_read(buf: &mut Cursor<&[u8]>) -> Result<Self, BufReadError> {
        let slot_num = u16::azalea_read(buf)?;
        let count = i32::azalea_read_var(buf)?;
        if count <= 0 {
            return Ok(Self {
                slot_num,
                item_stack: ItemStack::Empty,
            });
        }
        let kind = ItemKind::azalea_read(buf)?;
        let with_data = u32::azalea_read_var(buf)?;
        let without_data = u32::azalea_read_var(buf)?;
        let mut component_patch = DataComponentPatch::default();
        for _ in 0..with_data {
            let component_kind = DataComponentKind::azalea_read(buf)?;
            // the length only matters for skipping unknown components, and
            // azalea knows all current ones
            let _length = u32::azalea_read_var(buf)?;
            let data = DataComponentUnion::azalea_read_as(component_kind, buf)?;
            // SAFETY: read with azalea_read_as for this same kind
            unsafe { component_patch.unchecked_insert_component(component_kind, Some(data)) };
        }
        for _ in 0..without_data {
            let component_kind = DataComponentKind::azalea_read(buf)?;
            // SAFETY: the value is None so the kind doesn't matter
            unsafe { component_patch.unchecked_insert_component(component_kind, None) };
        }
        Ok(Self {
            slot_num,
            item_stack: ItemStack::from(ItemStackData {
                count,
                kind,
                component_patch,
            }),
        })
    }

    fn azalea_write(&self, buf: &mut impl Write) -> io::Result<()> {
        self.slot_num.azalea_write(buf)?;
        let ItemStack::Present(item) = &self.item_stack else {
            return 0_i32.azalea_write_var(buf);
        };
        item.count.azalea_write_var(buf)?;
        item.kind.azalea_write(buf)?;

        let with_data = item.component_patch.iter().filter(|(_, c)| c.is_some()).count() as u32;
        let without_data = item.component_patch.iter().filter(|(_, c)| c.is_none()).count() as u32;
        with_data.azalea_write_var(buf)?;
        without_data.azalea_write_var(buf)?;

        let mut component_buf = Vec::new();
        for (kind, component) in item.component_patch.iter() {
            if let Some(component) = component {
                kind.azalea_write(buf)?;
                component_buf.clear();
                component.encode(&mut component_buf)?;
                (component_buf.len() as u32).azalea_write_var(buf)?;
                buf.write_all(&component_buf)?;
            }
        }
        for (kind, component) in item.component_patch.iter() {
            if component.is_none() {
                kind.azalea_write(buf)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use azalea_buf::AzBufVar;
    use azalea_registry::{
        Registry,
        builtin::{DataComponentKind, ItemKind},
    };

    use super::*;

    fn varint(value: u32) -> Vec<u8> {
        let mut out = Vec::new();
        value.azalea_write_var(&mut out).unwrap();
        out
    }

    /// Since 1.21.5 this packet uses the "untrusted" item encoding: count
    /// first, then kind, then the with-data/without-data component counts,
    /// with every with-data component body prefixed by its byte length so a
    /// server can skip bodies it doesn't understand.
    #[test]
    fn test_read_write_set_creative_mode_slot() {
        let mut contents: Vec<u8> = vec![0x00, 0x24]; // slot 36
        contents.extend(varint(1)); // count first
        contents.extend(varint(ItemKind::Diamond.to_u32()));
        contents.extend(varint(1)); // components with data
        contents.extend(varint(0)); // components without data
        contents.extend(varint(DataComponentKind::MaxStackSize.to_u32()));
        contents.extend(varint(1)); // body byte length
        contents.push(0x10); // max_stack_size: 16

        let mut buf = Cursor::new(contents.as_slice());
        let packet = ServerboundSetCreativeModeSlot::azalea_read(&mut buf).unwrap();
        assert_eq!(buf.position() as usize, contents.len());
        assert_eq!(packet.slot_num, 36);

        let mut written = Vec::new();
        packet.azalea_write(&mut written).unwrap();
        assert_eq!(written, contents);
    }
}
