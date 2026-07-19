use azalea_buf::AzBuf;
use azalea_core::position::Vec3;
use azalea_entity::LookDirection;
use azalea_protocol_macros::ServerboundGamePacket;

#[derive(AzBuf, Clone, Debug, PartialEq, ServerboundGamePacket)]
pub struct ServerboundMoveVehicle {
    pub pos: Vec3,
    pub look_direction: LookDirection,
    /// Present since 1.21.4; the server's decoder requires it (a plain bool,
    /// not the packed flags byte the move_player packets use).
    pub on_ground: bool,
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// The vanilla layout: three position doubles, two look floats, and a
    /// trailing on_ground bool (present since 1.21.4; a plain bool, not the
    /// packed flags byte the move_player packets use).
    #[test]
    fn test_read_write_move_vehicle() {
        let mut contents: Vec<u8> = Vec::new();
        for v in [1.5f64, 65.0, -8.25] {
            contents.extend(v.to_be_bytes());
        }
        for v in [90.0f32, -12.5] {
            contents.extend(v.to_be_bytes());
        }
        contents.push(0x01); // on_ground: true

        let mut buf = Cursor::new(contents.as_slice());
        let packet = ServerboundMoveVehicle::azalea_read(&mut buf).unwrap();
        // the trailing byte must be consumed for the stream to stay framed
        assert_eq!(buf.position() as usize, contents.len());

        let mut written = Vec::new();
        packet.azalea_write(&mut written).unwrap();
        assert_eq!(written, contents);
    }
}
