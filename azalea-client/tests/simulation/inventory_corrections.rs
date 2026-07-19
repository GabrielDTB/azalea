use azalea_client::test_utils::prelude::*;
use azalea_core::position::ChunkPos;
use azalea_entity::inventory::Inventory;
use azalea_inventory::ItemStack;
use azalea_protocol::packets::{
    ConnectionProtocol,
    game::{
        ClientboundContainerSetContent, ClientboundSetChunkCacheCenter, ClientboundSetCursorItem,
        ClientboundSetPlayerInventory,
    },
};
use azalea_registry::builtin::ItemKind;

/// The server heals a diverged client model with `set_cursor_item`,
/// `set_player_inventory`, and `container_set_content` (which re-baselines
/// the menu *including* the carried stack and `state_id`, like vanilla's
/// `initializeContents`). All three must actually be applied — a dropped
/// correction makes every simulation divergence permanent.
#[test]
fn test_inventory_corrections_are_applied() {
    let _lock = init();

    let mut simulation = Simulation::new(ConnectionProtocol::Game);
    simulation.receive_packet(default_login_packet());
    simulation.tick();
    // receive a chunk so the player is "loaded" now
    simulation.receive_packet(ClientboundSetChunkCacheCenter { x: 1, z: 23 });
    simulation.receive_packet(make_basic_empty_chunk(
        ChunkPos::new(1, 23),
        (384 + 64) / 16,
    ));
    simulation.tick();

    // set_cursor_item corrects the carried stack
    let dirt = ItemStack::new(ItemKind::Dirt, 5);
    simulation.receive_packet(ClientboundSetCursorItem {
        contents: dirt.clone(),
    });
    simulation.tick();
    simulation.with_component(|inventory: &Inventory| {
        assert_eq!(
            inventory.carried, dirt,
            "set_cursor_item must correct the carried stack"
        );
    });

    // set_player_inventory corrects a slot through vanilla Inventory
    // addressing: 0-8 is the hotbar
    let stone = ItemStack::new(ItemKind::Stone, 7);
    simulation.receive_packet(ClientboundSetPlayerInventory {
        slot: 2,
        contents: stone.clone(),
    });
    simulation.tick();
    simulation.with_component(|inventory: &Inventory| {
        let hotbar_start = *inventory.menu().hotbar_slots_range().start();
        assert_eq!(
            inventory.menu().slot(hotbar_start + 2),
            Some(&stone),
            "set_player_inventory slot 2 must write hotbar slot 2"
        );
    });

    // container_set_content for window 0 re-baselines the player inventory
    // including carried_item and state_id
    let planks = ItemStack::new(ItemKind::SprucePlanks, 3);
    let carried = ItemStack::new(ItemKind::Diamond, 2);
    let mut items = vec![ItemStack::Empty; 46];
    items[9] = planks.clone();
    simulation.receive_packet(ClientboundContainerSetContent {
        container_id: 0,
        state_id: 5,
        items,
        carried_item: carried.clone(),
    });
    simulation.tick();
    simulation.with_component(|inventory: &Inventory| {
        assert_eq!(inventory.inventory_menu.slot(9), Some(&planks));
        assert_eq!(
            inventory.carried, carried,
            "container_set_content must apply carried_item"
        );
        assert_eq!(
            inventory.state_id, 5,
            "container_set_content must apply state_id"
        );
    });
}
