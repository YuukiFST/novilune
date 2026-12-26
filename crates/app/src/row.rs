//! One line of what was found, and sums over many.

use novilune_core::model::{Item, Tally};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowState {
    Waiting,
    Cleaning,
    Cleaned(Tally),
    Failed(String),
}

pub struct Row {
    pub item: Item,
    pub tally: Option<Tally>,
    pub selected: bool,
    pub state: RowState,
    /// Freed so far while this row is being cleaned.
    pub freed: u64,
}

impl Row {
    pub fn bytes(&self) -> u64 {
        self.tally.map_or(0, |tally| tally.bytes)
    }

    pub fn selectable(&self) -> bool {
        self.item.blocker.is_none() && self.state == RowState::Waiting
    }

    pub fn picked(&self) -> bool {
        self.selected && self.selectable()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Empty,
    Some,
    All,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Totals {
    pub found: u64,
    pub selected: u64,
    pub items: usize,
    pub selected_items: usize,
    pub selectable_items: usize,
}

impl Totals {
    pub fn mark(&self) -> Mark {
        match self.selected_items {
            0 => Mark::Empty,
            count if count == self.selectable_items => Mark::All,
            _ => Mark::Some,
        }
    }
}
