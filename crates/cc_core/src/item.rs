//! Items (`data/items.ron`), amounts of items, and the one inventory type.
//!
//! Amounts are whole **milli-units** (1 metal = 1000), never floats: no drift, exact "can I pay
//! this" checks, cheap to compare. Containers hold few kinds, so they are a short sorted `Vec`
//! instead of a map.

use serde::{Deserialize, Serialize};

use crate::content::Weapon;

/// Index into `ContentDb::items`.
pub type ItemKind = u16;

/// Milli-units per unit.
pub const MILLI: f32 = 1000.0;

/// A number of units (as written in the data files) in milli-units.
pub fn milli(units: f32) -> u64 {
    (units.max(0.0) * MILLI).round() as u64
}

/// Marks an item as a bulk good: kept in the player's stock, shown in the top bar, usable in
/// `cost` and `income`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resource {
    /// sRGB colour in the interface.
    pub color: (u8, u8, u8),
}

/// Marks an item as a thing the avatar can pick up, carry in its bag and hold in its hand.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Portable {
    /// sRGB colour of the box drawn for it on the ground and in the hand.
    pub color: (u8, u8, u8),
    /// Size of that box in metres: width, height, length.
    pub size: (f32, f32, f32),
}

/// One row of `data/items.ron`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub icon: String,
    /// No longer offered; the row stays so that old ids keep resolving.
    #[serde(default)]
    pub obsolete: bool,
    /// Grams per unit (counts against an inventory's `max_mass`).
    #[serde(default)]
    pub mass: u64,
    #[serde(default)]
    pub resource: Option<Resource>,
    /// Can be picked up, carried and held (first person).
    #[serde(default)]
    pub portable: Option<Portable>,
    /// How many lie around every home base when the match starts (portable items only).
    #[serde(default)]
    pub scatter: u32,
    /// A firearm: hold it in the hand and fire with `GameCommand::Fire`. Needs `portable`.
    #[serde(default)]
    pub weapon: Option<Weapon>,
}

/// How much of each item: sorted by kind, no zero entries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amounts(Vec<(ItemKind, u64)>);

impl Amounts {
    fn find(&self, kind: ItemKind) -> Result<usize, usize> {
        self.0.binary_search_by_key(&kind, |e| e.0)
    }

    /// Milli-units of `kind`.
    pub fn get(&self, kind: ItemKind) -> u64 {
        self.find(kind).map_or(0, |i| self.0[i].1)
    }

    /// Whole and fractional units of `kind`, for display and estimates.
    pub fn units(&self, kind: ItemKind) -> f32 {
        self.get(kind) as f32 / MILLI
    }

    pub fn add(&mut self, kind: ItemKind, amount: u64) {
        if amount == 0 {
            return;
        }
        match self.find(kind) {
            Ok(i) => self.0[i].1 = self.0[i].1.saturating_add(amount),
            Err(i) => self.0.insert(i, (kind, amount)),
        }
    }

    /// Takes `amount` of `kind` if there is that much; otherwise nothing changes.
    pub fn remove(&mut self, kind: ItemKind, amount: u64) -> bool {
        if amount == 0 {
            return true;
        }
        match self.find(kind) {
            Ok(i) if self.0[i].1 >= amount => {
                self.0[i].1 -= amount;
                if self.0[i].1 == 0 {
                    self.0.remove(i);
                }
                true
            }
            _ => false,
        }
    }

    /// The first kind of which this has less than `cost` asks for.
    pub fn missing(&self, cost: &Amounts) -> Option<ItemKind> {
        cost.iter().find(|&(k, v)| self.get(k) < v).map(|(k, _)| k)
    }

    pub fn iter(&self) -> impl Iterator<Item = (ItemKind, u64)> + '_ {
        self.0.iter().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds everything in `other`.
    pub fn add_all(&mut self, other: &Amounts) {
        for (k, v) in other.iter() {
            self.add(k, v);
        }
    }

    /// All units added up, whatever they are (a rough "how expensive").
    pub fn total_units(&self) -> f32 {
        self.0.iter().map(|e| e.1).sum::<u64>() as f32 / MILLI
    }

    /// Units per kind as a plain array of length `len` (index = [`ItemKind`]).
    pub fn dense(&self, len: usize) -> Vec<f32> {
        let mut out = vec![0.0; len];
        for (k, v) in self.iter() {
            out[k as usize] = v as f32 / MILLI;
        }
        out
    }
}

/// A container: a player's stock, and later storages, bags, vehicles and piles.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    /// Grams it can hold; `None` = unlimited.
    pub max_mass: Option<u64>,
    /// Only items with one of these tags fit; empty = everything.
    pub filter: Vec<String>,
    pub items: Amounts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferError {
    /// The source does not hold that much.
    NotEnough,
    /// The target's filter does not take this item.
    Rejected,
    /// The target has no room for that much.
    Full,
}

impl Inventory {
    /// An empty container holding at most `grams` (0 = unlimited).
    pub fn with_capacity(grams: u64) -> Self {
        Inventory { max_mass: (grams > 0).then_some(grams), ..Default::default() }
    }

    /// How many milli-units of `kind` still fit (limited by `max_mass` only).
    pub fn room_for(&self, items: &[ItemDef], kind: ItemKind) -> u64 {
        let (Some(max), mass) = (self.max_mass, items[kind as usize].mass) else { return u64::MAX };
        if mass == 0 {
            return u64::MAX;
        }
        max.saturating_sub(self.mass(items)) * MILLI as u64 / mass
    }

    pub fn accepts(&self, item: &ItemDef) -> bool {
        self.filter.is_empty() || self.filter.iter().any(|t| item.tags.contains(t))
    }

    /// How many milli-units of `kind` could be put in right now: 0 when the filter refuses it.
    pub fn free_for(&self, items: &[ItemDef], kind: ItemKind) -> u64 {
        if self.accepts(&items[kind as usize]) { self.room_for(items, kind) } else { 0 }
    }

    /// Puts in as much of `amount` as filter and mass limit allow; returns how much went in.
    /// (A container limited by mass takes fractions, so income is not lost to rounding.)
    pub fn deposit(&mut self, items: &[ItemDef], kind: ItemKind, amount: u64) -> u64 {
        let put = amount.min(self.free_for(items, kind));
        self.items.add(kind, put);
        put
    }

    /// Grams currently inside.
    pub fn mass(&self, items: &[ItemDef]) -> u64 {
        self.items.iter().map(|(k, v)| v * items[k as usize].mass / MILLI as u64).sum()
    }
}

/// The **only** way items move between two containers. Moves exactly `amount` milli-units or
/// nothing. Who may move what from where (owner, range) is the caller's job in `cc_sim`.
pub fn transfer(items: &[ItemDef], from: &mut Inventory, to: &mut Inventory, kind: ItemKind, amount: u64) -> Result<(), TransferError> {
    if from.items.get(kind) < amount {
        return Err(TransferError::NotEnough);
    }
    let def = &items[kind as usize];
    if !to.accepts(def) {
        return Err(TransferError::Rejected);
    }
    if let Some(max) = to.max_mass
        && to.mass(items).saturating_add(amount * def.mass / MILLI as u64) > max
    {
        return Err(TransferError::Full);
    }
    from.items.remove(kind, amount);
    to.items.add(kind, amount);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, mass: u64, tags: &[&str]) -> ItemDef {
        ItemDef {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            model: String::new(),
            icon: String::new(),
            obsolete: false,
            mass,
            resource: None,
            portable: None,
            scatter: 0,
            weapon: None,
        }
    }

    fn items() -> Vec<ItemDef> {
        vec![item("ore", 1000, &["solid"]), item("water", 1000, &["liquid"])]
    }

    fn holding(kind: ItemKind, amount: u64) -> Inventory {
        let mut inv = Inventory::default();
        inv.items.add(kind, amount);
        inv
    }

    #[test]
    fn amounts_stay_sorted_and_drop_zeros() {
        let mut a = Amounts::default();
        a.add(2, 5);
        a.add(0, 7);
        a.add(2, 1);
        assert_eq!(a.iter().collect::<Vec<_>>(), [(0, 7), (2, 6)]);
        assert!(!a.remove(2, 7));
        assert!(a.remove(2, 6));
        assert_eq!(a.iter().collect::<Vec<_>>(), [(0, 7)]);
    }

    #[test]
    fn transfer_moves_part_or_all() {
        let items = items();
        let (mut a, mut b) = (holding(0, 5000), Inventory::default());
        transfer(&items, &mut a, &mut b, 0, 2000).unwrap();
        assert_eq!((a.items.get(0), b.items.get(0)), (3000, 2000));
        transfer(&items, &mut a, &mut b, 0, 3000).unwrap();
        assert!(a.items.is_empty());
        assert_eq!(b.items.get(0), 5000);
    }

    #[test]
    fn a_refused_transfer_changes_nothing() {
        let items = items();
        let mut a = holding(0, 5000);
        let mut small = Inventory { max_mass: Some(3000), ..Default::default() };
        let mut tank = Inventory { filter: vec!["liquid".into()], ..Default::default() };
        assert_eq!(transfer(&items, &mut a, &mut small, 0, 4000), Err(TransferError::Full));
        assert_eq!(transfer(&items, &mut a, &mut tank, 0, 1000), Err(TransferError::Rejected));
        assert_eq!(transfer(&items, &mut a, &mut small, 0, 9000), Err(TransferError::NotEnough));
        assert_eq!(a.items.get(0), 5000);
        assert!(small.items.is_empty() && tank.items.is_empty());
        // Exactly full is allowed.
        assert_eq!(transfer(&items, &mut a, &mut small, 0, 3000), Ok(()));
        assert_eq!(small.mass(&items), 3000);
    }

    #[test]
    fn deposit_puts_in_what_fits_and_respects_the_filter() {
        let items = items();
        let mut small = Inventory { max_mass: Some(3000), ..Default::default() };
        assert_eq!(small.deposit(&items, 0, 5000), 3000, "only what fits");
        assert_eq!(small.deposit(&items, 0, 1), 0, "full");
        let mut tank = Inventory { filter: vec!["liquid".into()], ..Default::default() };
        assert_eq!(tank.free_for(&items, 0), 0);
        assert_eq!(tank.deposit(&items, 0, 1000), 0, "ore is refused");
        assert_eq!(tank.deposit(&items, 1, 1000), 1000);
        // Fractions are fine in a container limited by mass.
        let mut c = Inventory { max_mass: Some(1000), ..Default::default() };
        assert_eq!(c.deposit(&items, 0, 400), 400);
        assert_eq!(c.deposit(&items, 0, 900), 600);
    }

    /// `cargo test --release -p cc_core transfer_speed -- --ignored --nocapture`
    #[test]
    #[ignore = "timing, run by hand"]
    fn transfer_speed() {
        let items = items();
        let (mut a, mut b) = (holding(0, 1000), holding(1, 1000));
        const N: u32 = 1_000_000;
        let t = std::time::Instant::now();
        for _ in 0..N {
            transfer(&items, &mut a, &mut b, 0, 1000).unwrap();
            transfer(&items, &mut b, &mut a, 0, 1000).unwrap();
        }
        println!("transfer: {:.1} ns", t.elapsed().as_nanos() as f64 / (2 * N) as f64);
        assert_eq!(a.items.get(0), 1000);
    }
}
