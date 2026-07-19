use azalea_buf::AzBuf;
use azalea_protocol_macros::ClientboundGamePacket;
use azalea_registry::identifier::Identifier;

#[derive(AzBuf, ClientboundGamePacket, Clone, Debug, PartialEq)]
pub struct ClientboundCooldown {
    /// The cooldown group: an item's `use_cooldown` component group, or its
    /// registry key by default. Not an item id — the wire has carried an
    /// identifier string here since 1.21.2.
    pub cooldown_group: Identifier,
    #[var]
    pub duration: u32,
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// Since 1.21.2 the first field is a cooldown-group resource location
    /// (the `use_cooldown` component's group, defaulting to the item's own
    /// key), not an item id varint.
    #[test]
    fn test_read_write_cooldown() {
        let group = "minecraft:ender_pearl";
        let mut contents: Vec<u8> = Vec::new();
        contents.push(group.len() as u8);
        contents.extend(group.as_bytes());
        contents.push(20); // duration

        let mut buf = Cursor::new(contents.as_slice());
        let packet = ClientboundCooldown::azalea_read(&mut buf).unwrap();
        assert_eq!(buf.position() as usize, contents.len());
        assert_eq!(packet.cooldown_group, Identifier::new(group));
        assert_eq!(packet.duration, 20);

        let mut written = Vec::new();
        packet.azalea_write(&mut written).unwrap();
        assert_eq!(written, contents);
    }
}
