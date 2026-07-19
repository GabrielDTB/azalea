use azalea_client::test_utils::prelude::*;
use azalea_core::position::{BlockPos, ChunkPos, Vec3};
use azalea_entity::LookDirection;
use azalea_protocol::{
    common::movements::{MoveFlags, PositionMoveRotation, RelativeMovements},
    packets::{
        ConnectionProtocol,
        game::{
            ClientboundBlockUpdate, ClientboundPlayerPosition, ClientboundSetChunkCacheCenter,
            ServerboundGamePacket, ServerboundMovePlayerPosRot,
        },
    },
};
use azalea_registry::builtin::BlockKind;

/// Accepting a server teleport reports the target back (the
/// MovePlayerPosRot echo, like vanilla) — and nothing more: the teleport
/// target is also send_position's baseline, so a stationary player stays
/// silent afterwards. Diffing against a stale baseline (on login,
/// LastSentPosition's default — the world origin) emits a move packet in a
/// window where a vanilla client sends nothing, which movement anticheats
/// flag.
#[test]
fn test_no_spurious_move_after_teleport() {
    let _lock = init();

    let mut simulation = Simulation::new(ConnectionProtocol::Game);
    let sent_packets = SentPackets::new(&mut simulation);

    simulation.receive_packet(default_login_packet());
    simulation.tick();

    // load a chunk with a floor and spawn the player there
    simulation.receive_packet(ClientboundSetChunkCacheCenter { x: 1, z: 23 });
    simulation.receive_packet(make_basic_empty_chunk(
        ChunkPos::new(1, 23),
        (384 + 64) / 16,
    ));
    simulation.receive_packet(ClientboundBlockUpdate {
        pos: BlockPos::new(31, 63, 370),
        block_state: BlockKind::Stone.into(),
    });
    simulation.receive_packet(ClientboundPlayerPosition {
        id: 1,
        change: PositionMoveRotation {
            pos: Vec3::new(31.5, 64., 370.5),
            delta: Vec3::ZERO,
            look_direction: LookDirection::default(),
        },
        relative: RelativeMovements::all_absolute(),
    });
    simulation.tick();
    simulation.tick();
    sent_packets.clear();

    // teleport to a far-away location the player then stands still at (the
    // target chunk isn't loaded, so physics doesn't move them)
    let target = Vec3::new(10000.5, 70.0, 0.5);
    simulation.receive_packet(ClientboundPlayerPosition {
        id: 2,
        change: PositionMoveRotation {
            pos: target,
            delta: Vec3::ZERO,
            look_direction: LookDirection::default(),
        },
        relative: RelativeMovements::all_absolute(),
    });
    simulation.tick();

    sent_packets.expect("AcceptTeleportation", |p| {
        matches!(p, ServerboundGamePacket::AcceptTeleportation(_))
    });
    sent_packets.expect("MovePlayerPosRot", |p| {
        matches!(
            p,
            ServerboundGamePacket::MovePlayerPosRot(p)
            if p == &ServerboundMovePlayerPosRot {
                pos: target,
                flags: MoveFlags::default(),
                look_direction: LookDirection::default(),
            }
        )
    });
    // the player hasn't moved since the teleport, so the only thing left to
    // report is the on_ground transition (standing before the teleport,
    // airborne after), which vanilla sends as a status-only packet — not a
    // move from a stale baseline
    sent_packets.expect("MovePlayerStatusOnly", |p| {
        matches!(
            p,
            ServerboundGamePacket::MovePlayerStatusOnly(p)
            if p.flags == MoveFlags {
                on_ground: false,
                horizontal_collision: false
            }
        )
    });
    sent_packets.expect_tick_end();
    sent_packets.expect_empty();
}
