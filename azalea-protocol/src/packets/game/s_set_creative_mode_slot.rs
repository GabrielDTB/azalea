use azalea_buf::AzBuf;
use azalea_inventory::ItemStack;
use azalea_protocol_macros::ServerboundGamePacket;

#[derive(AzBuf, Clone, Debug, PartialEq, ServerboundGamePacket)]
pub struct ServerboundSetCreativeModeSlot {
    pub slot_num: u16,
    pub item_stack: ItemStack,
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
