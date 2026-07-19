use std::{cmp, collections::HashSet};

use azalea_chat::FormattedText;
use azalea_inventory::{
    ItemStack, ItemStackData, Menu,
    components::EquipmentSlot,
    item::MaxStackSizeExt,
    operations::{
        ClickOperation, CloneClick, PickupAllClick, PickupClick, QuickCraftKind, QuickCraftStatus,
        QuickCraftStatusKind, QuickMoveClick, ThrowClick,
    },
};

use crate::PlayerAbilities;

/// A local player's inventory and related data, including the container that
/// they may have opened.
#[cfg_attr(feature = "bevy_ecs", derive(bevy_ecs::component::Component))]
#[derive(Clone, Debug)]
pub struct Inventory {
    /// The player's inventory menu. This is guaranteed to be a `Menu::Player`.
    ///
    /// We keep it as a [`Menu`] since `Menu` has some useful functions that
    /// bare [`azalea_inventory::Player`] doesn't have.
    pub inventory_menu: azalea_inventory::Menu,

    /// The ID of the container that's currently open.
    ///
    /// Its value is not guaranteed to be anything specific, and it may change
    /// every time you open a container (unless it's 0, in which case it
    /// means that no container is open).
    pub id: i32,
    /// The current container menu that the player has open, or `None` if no
    /// container is open.
    pub container_menu: Option<azalea_inventory::Menu>,
    /// The custom name of the menu that's currently open.
    ///
    /// This can only be `Some` when `container_menu` is `Some`.
    pub container_menu_title: Option<FormattedText>,
    /// The item that is currently held by the cursor, or `Slot::Empty` if
    /// nothing is currently being held.
    ///
    /// This is different from [`Self::selected_hotbar_slot`], which is the
    /// item that's selected in the hotbar.
    pub carried: ItemStack,
    /// An identifier used by the server to track client inventory desyncs.
    ///
    /// This is sent on every container click, and it's only ever updated when
    /// the server sends a new container update.
    pub state_id: u32,

    pub quick_craft_status: QuickCraftStatusKind,
    pub quick_craft_kind: QuickCraftKind,
    /// A set of the indexes of the slots that have been right clicked in
    /// this "quick craft".
    pub quick_craft_slots: HashSet<u16>,

    /// The index of the item in the hotbar that's currently being held by the
    /// player. This must be in the range 0..=8.
    ///
    /// In a vanilla client this is changed by pressing the number keys or using
    /// the scroll wheel.
    pub selected_hotbar_slot: u8,
}

impl Inventory {
    /// Returns a reference to the currently active menu.
    ///
    /// If a container is open then it'll return [`Self::container_menu`],
    /// otherwise [`Self::inventory_menu`].
    ///
    /// Use [`Self::menu_mut`] if you need a mutable reference.
    pub fn menu(&self) -> &azalea_inventory::Menu {
        match &self.container_menu {
            Some(menu) => menu,
            _ => &self.inventory_menu,
        }
    }

    /// Returns a mutable reference to the currently active menu.
    ///
    /// If a container is open then it'll return [`Self::container_menu`],
    /// otherwise [`Self::inventory_menu`].
    ///
    /// Use [`Self::menu`] if you don't need a mutable reference.
    pub fn menu_mut(&mut self) -> &mut azalea_inventory::Menu {
        match &mut self.container_menu {
            Some(menu) => menu,
            _ => &mut self.inventory_menu,
        }
    }

    /// Modify the inventory as if the given operation was performed on it.
    pub fn simulate_click(
        &mut self,
        operation: &ClickOperation,
        player_abilities: &PlayerAbilities,
    ) {
        if let ClickOperation::QuickCraft(quick_craft) = operation {
            let last_status = self.quick_craft_status.clone();
            self.quick_craft_status = quick_craft.status.clone().into();

            // the only transition a drag may make without starting over is
            // Add -> End; any other out-of-order status resets the drag
            if !(last_status == QuickCraftStatusKind::Add
                && self.quick_craft_status == QuickCraftStatusKind::End)
                && last_status != self.quick_craft_status
            {
                return self.reset_quick_craft();
            }
            if self.carried.is_empty() {
                return self.reset_quick_craft();
            }

            match &quick_craft.status {
                QuickCraftStatus::Start => {
                    self.quick_craft_kind = quick_craft.kind.clone();
                    // left/right drags are always valid; middle drags are
                    // creative-only (vanilla isValidQuickcraftType)
                    if self.quick_craft_kind != QuickCraftKind::Middle
                        || player_abilities.instant_break
                    {
                        self.quick_craft_status = QuickCraftStatusKind::Add;
                        self.quick_craft_slots.clear();
                    } else {
                        self.reset_quick_craft();
                    }
                }
                QuickCraftStatus::Add { slot } => {
                    let slot = *slot;
                    if let Some(slot_item) = self.menu().slot(slot as usize)
                        && let ItemStack::Present(carried) = &self.carried
                        // vanilla also checks menu.can_drag_to(slot), which
                        // only excludes the crafting result slots
                        && can_item_quick_replace(slot_item, &self.carried, true)
                        && self.menu().may_place(slot as usize, carried)
                        && (self.quick_craft_kind == QuickCraftKind::Middle
                            || (carried.count as usize) > self.quick_craft_slots.len())
                    {
                        self.quick_craft_slots.insert(slot);
                    }
                }
                QuickCraftStatus::End => {
                    if self.quick_craft_slots.len() == 1 {
                        // a one-slot drag redispatches as a plain click of the
                        // drag's own button (a middle drag redispatches with
                        // button 2, which no Pickup branch accepts: no-op)
                        let slot = *self.quick_craft_slots.iter().next().unwrap();
                        let kind = self.quick_craft_kind.clone();
                        self.reset_quick_craft();
                        match kind {
                            QuickCraftKind::Left => self.simulate_click(
                                &PickupClick::Left { slot: Some(slot) }.into(),
                                player_abilities,
                            ),
                            QuickCraftKind::Right => self.simulate_click(
                                &PickupClick::Right { slot: Some(slot) }.into(),
                                player_abilities,
                            ),
                            QuickCraftKind::Middle => {}
                        }
                        return;
                    }

                    if !self.quick_craft_slots.is_empty()
                        && let ItemStack::Present(carried_snapshot) = self.carried.clone()
                    {
                        // every dragged-over slot gets the same share, dealt
                        // from a snapshot of the carried stack; whatever the
                        // deal doesn't consume stays on the cursor
                        let mut remaining = carried_snapshot.count;
                        let slot_count = self.quick_craft_slots.len();
                        let dragged_slots: Vec<u16> =
                            self.quick_craft_slots.iter().copied().collect();
                        for slot_index in dragged_slots {
                            let Some(slot_item) = self.menu().slot(slot_index as usize) else {
                                continue;
                            };
                            let Some(carried) = self.carried.as_present() else {
                                continue;
                            };
                            if !(can_item_quick_replace(slot_item, &self.carried, true)
                                && self.menu().may_place(slot_index as usize, carried)
                                && (self.quick_craft_kind == QuickCraftKind::Middle
                                    || carried.count >= slot_count as i32))
                            {
                                continue;
                            }
                            let existing = slot_item.count();
                            // per-slot stack limits aren't modeled (same stub
                            // as max_stack_size); the item's own max is the cap
                            let place = i32::min(
                                quick_craft_place_count(
                                    slot_count,
                                    &self.quick_craft_kind,
                                    &carried_snapshot,
                                ) + existing,
                                carried_snapshot.kind.max_stack_size(),
                            );
                            remaining -= place - existing;
                            *self.menu_mut().slot_mut(slot_index as usize).unwrap() =
                                ItemStack::Present(ItemStackData {
                                    count: place,
                                    ..carried_snapshot.clone()
                                });
                        }
                        // a fully-dealt cursor is an empty cursor (vanilla
                        // models it as a zero-count stack)
                        let mut new_carried = ItemStack::Present(ItemStackData {
                            count: remaining,
                            ..carried_snapshot
                        });
                        new_carried.update_empty();
                        self.carried = new_carried;
                    }
                    self.reset_quick_craft();
                }
            }
            return;
        }
        // the quick craft status should always be in start if we're not in quick craft
        // mode
        if self.quick_craft_status != QuickCraftStatusKind::Start {
            return self.reset_quick_craft();
        }

        match operation {
            // left clicking outside inventory
            ClickOperation::Pickup(PickupClick::Left { slot: None })
                if self.carried.is_present() =>
            {
                // vanilla has `player.drop`s but they're only used
                // server-side
                // they're included as comments here in case you want to adapt this for a server
                // implementation

                // player.drop(self.carried, true);
                self.carried = ItemStack::Empty;
            }
            ClickOperation::Pickup(PickupClick::Right { slot: None })
                if self.carried.is_present() =>
            {
                let _item = self.carried.split(1);
                // player.drop(item, true);
            }
            &ClickOperation::Pickup(
                // lol
                ref pickup @ (PickupClick::Left { slot: Some(slot) }
                | PickupClick::Right { slot: Some(slot) }),
            ) => {
                let slot = slot as usize;
                let Some(slot_item) = self.menu().slot(slot) else {
                    return;
                };

                if self.try_item_click_behavior_override(operation, slot) {
                    return;
                }

                let is_left_click = matches!(pickup, PickupClick::Left { .. });

                match slot_item {
                    ItemStack::Empty => {
                        if self.carried.is_present() {
                            let place_count = if is_left_click {
                                self.carried.count()
                            } else {
                                1
                            };
                            self.carried =
                                self.safe_insert(slot, self.carried.clone(), place_count);
                        }
                    }
                    ItemStack::Present(_) => {
                        if !self.menu().may_pickup(slot) {
                            return;
                        }
                        if let ItemStack::Present(carried) = self.carried.clone() {
                            let slot_is_same_item_as_carried = slot_item
                                .as_present()
                                .is_some_and(|s| carried.is_same_item_and_components(s));

                            if self.menu().may_place(slot, &carried) {
                                if slot_is_same_item_as_carried {
                                    let place_count = if is_left_click { carried.count } else { 1 };
                                    self.carried =
                                        self.safe_insert(slot, self.carried.clone(), place_count);
                                } else if carried.count
                                    <= self
                                        .menu()
                                        .max_stack_size(slot)
                                        .min(carried.kind.max_stack_size())
                                {
                                    // swap slot_item and carried
                                    self.carried = slot_item.clone();
                                    let slot_item = self.menu_mut().slot_mut(slot).unwrap();
                                    *slot_item = carried.into();
                                }
                            } else if slot_is_same_item_as_carried
                                && let Some(removed) = self.try_remove(
                                    slot,
                                    slot_item.count(),
                                    carried.kind.max_stack_size() - carried.count,
                                )
                            {
                                self.carried.as_present_mut().unwrap().count += removed.count();
                                // slot.onTake(player, removed);
                            }
                        } else {
                            let pickup_count = if is_left_click {
                                slot_item.count()
                            } else {
                                (slot_item.count() + 1) / 2
                            };
                            if let Some(new_slot_item) =
                                self.try_remove(slot, pickup_count, i32::MAX)
                            {
                                self.carried = new_slot_item;
                                // slot.onTake(player, newSlot);
                            }
                        }
                    }
                }
            }
            &ClickOperation::QuickMove(
                QuickMoveClick::Left { slot } | QuickMoveClick::Right { slot },
            ) => {
                // in vanilla it also tests if QuickMove has a slot index of -999
                // but i don't think that's ever possible so it's not covered here
                let slot = slot as usize;
                loop {
                    let new_slot_item = self.menu_mut().quick_move_stack(slot);
                    let slot_item = self.menu().slot(slot).unwrap();
                    if new_slot_item.is_empty() || slot_item.kind() != new_slot_item.kind() {
                        break;
                    }
                }
            }
            ClickOperation::Swap(s) => {
                let source_slot_index = s.source_slot as usize;
                let target_slot_index = s.target_slot as usize;

                let Some(source_slot) = self.menu().slot(source_slot_index) else {
                    return;
                };
                let Some(target_slot) = self.menu().slot(target_slot_index) else {
                    return;
                };
                if source_slot.is_empty() && target_slot.is_empty() {
                    return;
                }

                if target_slot.is_empty() {
                    if self.menu().may_pickup(source_slot_index) {
                        let source_slot = source_slot.clone();
                        let target_slot = self.menu_mut().slot_mut(target_slot_index).unwrap();
                        *target_slot = source_slot;
                    }
                } else if source_slot.is_empty() {
                    let target_item = target_slot
                        .as_present()
                        .expect("target slot was already checked to not be empty");
                    if self.menu().may_place(source_slot_index, target_item) {
                        // get the target_item but mutable
                        let source_max_stack_size = self.menu().max_stack_size(source_slot_index);

                        let target_slot = self.menu_mut().slot_mut(target_slot_index).unwrap();
                        let new_source_slot =
                            target_slot.split(source_max_stack_size.try_into().unwrap());
                        *self.menu_mut().slot_mut(source_slot_index).unwrap() = new_source_slot;
                    }
                } else if self.menu().may_pickup(source_slot_index) {
                    let ItemStack::Present(target_item) = target_slot else {
                        unreachable!("target slot is not empty but is not present");
                    };
                    if self.menu().may_place(source_slot_index, target_item) {
                        let source_max_stack = self.menu().max_stack_size(source_slot_index);
                        if target_slot.count() > source_max_stack {
                            // if there's more than the max stack size in the target slot

                            let target_slot = self.menu_mut().slot_mut(target_slot_index).unwrap();
                            let new_source_slot =
                                target_slot.split(source_max_stack.try_into().unwrap());
                            *self.menu_mut().slot_mut(source_slot_index).unwrap() = new_source_slot;
                            // if !self.inventory_menu.add(new_source_slot) {
                            //     player.drop(new_source_slot, true);
                            // }
                        } else {
                            // normal swap
                            let new_target_slot = source_slot.clone();
                            let new_source_slot = target_slot.clone();

                            let target_slot = self.menu_mut().slot_mut(target_slot_index).unwrap();
                            *target_slot = new_target_slot;

                            let source_slot = self.menu_mut().slot_mut(source_slot_index).unwrap();
                            *source_slot = new_source_slot;
                        }
                    }
                }
            }
            ClickOperation::Clone(CloneClick { slot }) => {
                if !player_abilities.instant_break || self.carried.is_present() {
                    return;
                }
                let Some(source_slot) = self.menu().slot(*slot as usize) else {
                    return;
                };
                let ItemStack::Present(source_item) = source_slot else {
                    return;
                };
                let mut new_carried = source_item.clone();
                new_carried.count = new_carried.kind.max_stack_size();
                self.carried = ItemStack::Present(new_carried);
            }
            ClickOperation::Throw(c) => {
                if self.carried.is_present() {
                    return;
                }

                let (ThrowClick::Single { slot: slot_index }
                | ThrowClick::All { slot: slot_index }) = c;
                let slot_index = *slot_index as usize;

                let Some(slot) = self.menu_mut().slot_mut(slot_index) else {
                    return;
                };
                let ItemStack::Present(slot_item) = slot else {
                    return;
                };

                let dropping_count = match c {
                    ThrowClick::Single { .. } => 1,
                    ThrowClick::All { .. } => slot_item.count,
                };

                let _dropping = slot_item.split(dropping_count as u32);
                // player.drop(dropping, true);
            }
            ClickOperation::PickupAll(PickupAllClick {
                slot: source_slot_index,
                reversed,
            }) => {
                let source_slot_index = *source_slot_index as usize;

                let source_slot = self.menu().slot(source_slot_index).unwrap();
                let target_slot = self.carried.clone();

                if target_slot.is_empty()
                    || (source_slot.is_present() && self.menu().may_pickup(source_slot_index))
                {
                    return;
                }

                let ItemStack::Present(target_slot_item) = &target_slot else {
                    unreachable!("target slot is not empty but is not present");
                };

                for round in 0..2 {
                    let iterator: Box<dyn Iterator<Item = usize>> = if *reversed {
                        Box::new((0..self.menu().len()).rev())
                    } else {
                        Box::new(0..self.menu().len())
                    };

                    for i in iterator {
                        if target_slot_item.count < target_slot_item.kind.max_stack_size() {
                            let checking_slot = self.menu().slot(i).unwrap();
                            if let ItemStack::Present(checking_item) = checking_slot
                                && can_item_quick_replace(checking_slot, &target_slot, true)
                                && self.menu().may_pickup(i)
                                && (round != 0
                                    || checking_item.count != checking_item.kind.max_stack_size())
                            {
                                // get the checking_slot and checking_item again but mutable
                                let checking_slot = self.menu_mut().slot_mut(i).unwrap();

                                let taken_item = checking_slot.split(checking_slot.count() as u32);

                                // now extend the carried item
                                let target_slot = &mut self.carried;
                                let ItemStack::Present(target_slot_item) = target_slot else {
                                    unreachable!("target slot is not empty but is not present");
                                };
                                target_slot_item.count += taken_item.count();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn reset_quick_craft(&mut self) {
        self.quick_craft_status = QuickCraftStatusKind::Start;
        self.quick_craft_slots.clear();
    }

    /// Get the item in the player's hotbar that is currently being held in
    /// their main hand.
    pub fn held_item(&self) -> &ItemStack {
        self.get_equipment(EquipmentSlot::Mainhand)
            .expect("The main hand item should always be present")
    }

    /// TODO: implement bundles
    fn try_item_click_behavior_override(
        &self,
        _operation: &ClickOperation,
        _slot_item_index: usize,
    ) -> bool {
        false
    }

    fn safe_insert(&mut self, slot: usize, src_item: ItemStack, take_count: i32) -> ItemStack {
        let Some(slot_item) = self.menu_mut().slot_mut(slot) else {
            return src_item;
        };
        let ItemStack::Present(mut src_item) = src_item else {
            return src_item;
        };

        let take_count = cmp::min(
            cmp::min(take_count, src_item.count),
            src_item.kind.max_stack_size() - slot_item.count(),
        );
        if take_count <= 0 {
            return src_item.into();
        }
        let take_count = take_count as u32;

        if slot_item.is_empty() {
            *slot_item = src_item.split(take_count).into();
        } else if let ItemStack::Present(slot_item) = slot_item
            && slot_item.is_same_item_and_components(&src_item)
        {
            src_item.count -= take_count as i32;
            slot_item.count += take_count as i32;
        }

        src_item.into()
    }

    fn try_remove(&mut self, slot: usize, count: i32, limit: i32) -> Option<ItemStack> {
        if !self.menu().may_pickup(slot) {
            return None;
        }
        let mut slot_item = self.menu().slot(slot)?.clone();
        if !self.menu().allow_modification(slot) && limit < slot_item.count() {
            return None;
        }

        let count = count.min(limit);
        if count <= 0 {
            return None;
        }
        // vanilla calls .remove here but i think it has the same behavior as split?
        let removed = slot_item.split(count as u32);

        if removed.is_present() && slot_item.is_empty() {
            *self.menu_mut().slot_mut(slot).unwrap() = ItemStack::Empty;
        }

        Some(removed)
    }

    /// Get the item at the given equipment slot, or `None` if the inventory
    /// can't contain that slot.
    pub fn get_equipment(&self, equipment_slot: EquipmentSlot) -> Option<&ItemStack> {
        let player = self.inventory_menu.as_player();
        let item = match equipment_slot {
            EquipmentSlot::Mainhand => {
                let menu = self.menu();
                let main_hand_slot_idx =
                    *menu.hotbar_slots_range().start() + self.selected_hotbar_slot as usize;
                menu.slot(main_hand_slot_idx)?
            }
            EquipmentSlot::Offhand => &player.offhand,
            EquipmentSlot::Feet => &player.armor[3],
            EquipmentSlot::Legs => &player.armor[2],
            EquipmentSlot::Chest => &player.armor[1],
            EquipmentSlot::Head => &player.armor[0],
            EquipmentSlot::Body => {
                // TODO: when riding entities is implemented, mount/horse inventories should be
                // implemented too. note that horse inventories aren't a normal menu (they're
                // not in MenuKind), maybe they should be a separate field in `Inventory`?
                return None;
            }
            EquipmentSlot::Saddle => {
                // TODO: implement riding entities, see above
                return None;
            }
        };
        Some(item)
    }
}

fn can_item_quick_replace(
    target_slot: &ItemStack,
    item: &ItemStack,
    ignore_item_count: bool,
) -> bool {
    // vanilla returns the slot-is-empty flag whenever the stacks don't
    // combine, so an empty slot is always draggable-into
    if target_slot.is_empty() {
        return true;
    }
    let (Some(target_slot), Some(item)) = (target_slot.as_present(), item.as_present()) else {
        return false;
    };
    if !item.is_same_item_and_components(target_slot) {
        return false;
    }
    let count = target_slot.count + if ignore_item_count { 0 } else { item.count };
    count <= item.kind.max_stack_size()
}

/// Vanilla's `getQuickCraftPlaceCount`: how many items a drag of this kind
/// deals to each dragged-over slot.
fn quick_craft_place_count(
    slot_count: usize,
    quick_craft_kind: &QuickCraftKind,
    carried: &ItemStackData,
) -> i32 {
    match quick_craft_kind {
        QuickCraftKind::Left => (carried.count as f32 / slot_count as f32).floor() as i32,
        QuickCraftKind::Right => 1,
        QuickCraftKind::Middle => carried.kind.max_stack_size(),
    }
}

impl Default for Inventory {
    fn default() -> Self {
        Inventory {
            inventory_menu: Menu::Player(azalea_inventory::Player::default()),
            id: 0,
            container_menu: None,
            container_menu_title: None,
            carried: ItemStack::Empty,
            state_id: 0,
            quick_craft_status: QuickCraftStatusKind::Start,
            quick_craft_kind: QuickCraftKind::Middle,
            quick_craft_slots: HashSet::new(),
            selected_hotbar_slot: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use azalea_inventory::{SlotList, operations::QuickCraftClick};
    use azalea_registry::builtin::ItemKind;

    use super::*;

    #[test]
    fn test_simulate_shift_click_in_crafting_table() {
        let spruce_planks = ItemStack::new(ItemKind::SprucePlanks, 4);

        let mut inventory = Inventory {
            inventory_menu: Menu::Player(azalea_inventory::Player::default()),
            id: 1,
            container_menu: Some(Menu::Crafting {
                result: spruce_planks.clone(),
                // simulate_click won't delete the items from here
                grid: SlotList::default(),
                player: SlotList::default(),
            }),
            container_menu_title: None,
            carried: ItemStack::Empty,
            state_id: 0,
            quick_craft_status: QuickCraftStatusKind::Start,
            quick_craft_kind: QuickCraftKind::Middle,
            quick_craft_slots: HashSet::new(),
            selected_hotbar_slot: 0,
        };

        inventory.simulate_click(
            &ClickOperation::QuickMove(QuickMoveClick::Left { slot: 0 }),
            &PlayerAbilities::default(),
        );

        let new_slots = inventory.menu().slots();
        assert_eq!(&new_slots[0], &ItemStack::Empty);
        assert_eq!(
            &new_slots[*Menu::CRAFTING_PLAYER_SLOTS.start()],
            &spruce_planks
        );
    }

    /// Runs a full drag gesture: Start, Add for each slot, End.
    fn simulate_drag(inventory: &mut Inventory, kind: QuickCraftKind, slots: &[u16]) {
        let abilities = PlayerAbilities::default();
        inventory.simulate_click(
            &ClickOperation::QuickCraft(QuickCraftClick {
                kind: kind.clone(),
                status: QuickCraftStatus::Start,
            }),
            &abilities,
        );
        for &slot in slots {
            inventory.simulate_click(
                &ClickOperation::QuickCraft(QuickCraftClick {
                    kind: kind.clone(),
                    status: QuickCraftStatus::Add { slot },
                }),
                &abilities,
            );
        }
        inventory.simulate_click(
            &ClickOperation::QuickCraft(QuickCraftClick {
                kind,
                status: QuickCraftStatus::End,
            }),
            &abilities,
        );
    }

    #[test]
    fn test_simulate_left_drag_distributes_into_empty_slots() {
        let mut inventory = Inventory {
            carried: ItemStack::new(ItemKind::SugarCane, 63),
            ..Inventory::default()
        };
        let main_start = *azalea_inventory::Player::INVENTORY_WITHOUT_HOTBAR_SLOTS.start();

        let s = main_start as u16;
        simulate_drag(&mut inventory, QuickCraftKind::Left, &[s, s + 1, s + 2]);

        let new_slots = inventory.menu().slots();
        for i in 0..3 {
            assert_eq!(
                &new_slots[main_start + i],
                &ItemStack::new(ItemKind::SugarCane, 21)
            );
        }
        // the deal consumed the whole cursor: it must end Empty, not a
        // zero-count stack
        assert_eq!(inventory.carried, ItemStack::Empty);
    }

    #[test]
    fn test_simulate_left_drag_keeps_remainder_on_cursor() {
        let mut inventory = Inventory {
            carried: ItemStack::new(ItemKind::Dirt, 64),
            ..Inventory::default()
        };
        let main_start = *azalea_inventory::Player::INVENTORY_WITHOUT_HOTBAR_SLOTS.start();

        let s = main_start as u16;
        simulate_drag(&mut inventory, QuickCraftKind::Left, &[s, s + 1, s + 2]);

        let new_slots = inventory.menu().slots();
        for i in 0..3 {
            assert_eq!(
                &new_slots[main_start + i],
                &ItemStack::new(ItemKind::Dirt, 21)
            );
        }
        assert_eq!(inventory.carried, ItemStack::new(ItemKind::Dirt, 1));
    }

    #[test]
    fn test_simulate_right_drag_places_one_each() {
        let mut inventory = Inventory {
            carried: ItemStack::new(ItemKind::SugarCane, 63),
            ..Inventory::default()
        };
        let main_start = *azalea_inventory::Player::INVENTORY_WITHOUT_HOTBAR_SLOTS.start();

        let s = main_start as u16;
        simulate_drag(&mut inventory, QuickCraftKind::Right, &[s, s + 1, s + 2]);

        let new_slots = inventory.menu().slots();
        for i in 0..3 {
            assert_eq!(
                &new_slots[main_start + i],
                &ItemStack::new(ItemKind::SugarCane, 1)
            );
        }
        assert_eq!(inventory.carried, ItemStack::new(ItemKind::SugarCane, 60));
    }

    #[test]
    fn test_simulate_left_drag_tops_up_existing_stack() {
        let mut inventory = Inventory {
            carried: ItemStack::new(ItemKind::SugarCane, 63),
            ..Inventory::default()
        };
        let main_start = *azalea_inventory::Player::INVENTORY_WITHOUT_HOTBAR_SLOTS.start();
        *inventory.menu_mut().slot_mut(main_start).unwrap() =
            ItemStack::new(ItemKind::SugarCane, 10);

        let s = main_start as u16;
        simulate_drag(&mut inventory, QuickCraftKind::Left, &[s, s + 1, s + 2]);

        // each slot gets the same 21-share on top of what it held
        let new_slots = inventory.menu().slots();
        assert_eq!(
            &new_slots[main_start],
            &ItemStack::new(ItemKind::SugarCane, 31)
        );
        assert_eq!(
            &new_slots[main_start + 1],
            &ItemStack::new(ItemKind::SugarCane, 21)
        );
        assert_eq!(
            &new_slots[main_start + 2],
            &ItemStack::new(ItemKind::SugarCane, 21)
        );
        assert_eq!(inventory.carried, ItemStack::Empty);
    }

    #[test]
    fn test_simulate_click_mid_drag_aborts_and_is_swallowed() {
        let mut inventory = Inventory {
            carried: ItemStack::new(ItemKind::Dirt, 8),
            ..Inventory::default()
        };
        let abilities = PlayerAbilities::default();
        let main_start = *azalea_inventory::Player::INVENTORY_WITHOUT_HOTBAR_SLOTS.start();
        let s = main_start as u16;

        inventory.simulate_click(
            &ClickOperation::QuickCraft(QuickCraftClick {
                kind: QuickCraftKind::Left,
                status: QuickCraftStatus::Start,
            }),
            &abilities,
        );
        inventory.simulate_click(
            &ClickOperation::QuickCraft(QuickCraftClick {
                kind: QuickCraftKind::Left,
                status: QuickCraftStatus::Add { slot: s },
            }),
            &abilities,
        );
        // a non-drag click mid-drag only resets the drag; the click itself
        // is swallowed
        inventory.simulate_click(
            &ClickOperation::Pickup(PickupClick::Left { slot: Some(s) }),
            &abilities,
        );

        assert_eq!(inventory.carried, ItemStack::new(ItemKind::Dirt, 8));
        assert_eq!(inventory.menu().slot(main_start).unwrap(), &ItemStack::Empty);

        // and the drag state is gone: the same click now works
        inventory.simulate_click(
            &ClickOperation::Pickup(PickupClick::Left { slot: Some(s) }),
            &abilities,
        );
        assert_eq!(
            inventory.menu().slot(main_start).unwrap(),
            &ItemStack::new(ItemKind::Dirt, 8)
        );
        assert_eq!(inventory.carried, ItemStack::Empty);
    }
}
