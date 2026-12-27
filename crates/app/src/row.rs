//! One line of what was found, and sums over many.

use novilune_core::model::{Item, Tally, Text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowState {
    Waiting,
    Cleaning,
    Cleaned(Tally),
    /// Cancelled on the way; `Row::tally` holds what is still there.
    Stopped,
    Failed(Text),
    /// The user asked never to clean it.
    Kept,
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

    /// Bytes that are still there to be cleaned.
    pub fn left(&self) -> u64 {
        match self.state {
            RowState::Cleaned(_) | RowState::Kept => 0,
            RowState::Cleaning => self.bytes().saturating_sub(self.freed),
            RowState::Waiting | RowState::Stopped | RowState::Failed(_) => self.bytes(),
        }
    }

    pub fn selectable(&self) -> bool {
        let open =
            matches!(self.state, RowState::Waiting | RowState::Stopped | RowState::Failed(_));
        self.item.blocker.is_none() && open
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
    /// Still on the disk.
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
            count if count == self.items => Mark::All,
            _ => Mark::Some,
        }
    }

    /// Everything that can be ticked is; blocked items do not count.
    pub fn all_reachable_picked(&self) -> bool {
        self.selected_items > 0 && self.selected_items == self.selectable_items
    }
}
