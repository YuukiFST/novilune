//! What the user ticks, and what is remembered of it.

use gpui::Context;
use novilune_core::model::{Cost, Group};

use crate::row::{Row, RowState};
use crate::session::{Session, Stage};

impl Session {
    pub fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        let selected = !self.rows[index].selected;
        self.select(&[index], selected, cx);
    }

    /// Puts an item out of reach of every cleaning, or back within it.
    pub fn toggle_kept(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.stage == Stage::Cleaning {
            return;
        }
        let row = &mut self.rows[index];
        if self.settings.kept.remove(&row.item.key) {
            row.state = RowState::Waiting;
        } else {
            self.settings.kept.insert(row.item.key.clone());
            row.state = RowState::Kept;
        }
        row.selected = self.settings.selects(&row.item);
        self.save_settings();
        cx.notify();
    }

    /// Ticks everything reachable in the group, or clears it when all of it is
    /// ticked. An open app is ticked only one by one, or when nothing else is left.
    pub fn toggle_group(&mut self, group: Group, cx: &mut Context<Self>) {
        let is_reachable = |row: &Row| row.item.group == group && row.selectable();
        let of_closed_apps = |row: &Row| is_reachable(row) && !row.item.in_use;
        let has_closed = self.rows.iter().any(of_closed_apps);
        let is_ticked_at_once =
            |row: &Row| if has_closed { of_closed_apps(row) } else { is_reachable(row) };

        let selected = self.rows.iter().any(|row| is_ticked_at_once(row) && !row.selected);
        let is_affected =
            |row: &Row| if selected { is_ticked_at_once(row) } else { is_reachable(row) };
        let indices: Vec<usize> =
            (0..self.rows.len()).filter(|&index| is_affected(&self.rows[index])).collect();
        self.select(&indices, selected, cx);
    }

    pub fn select(&mut self, indices: &[usize], selected: bool, cx: &mut Context<Self>) {
        if self.stage == Stage::Cleaning {
            return;
        }
        for &index in indices {
            let row = &mut self.rows[index];
            if !row.selectable() {
                continue;
            }
            row.selected = selected;
            // A choice made while the app is open is about today.
            if row.item.in_use {
                continue;
            }
            let key = &row.item.key;
            self.settings.opted_in.remove(key);
            self.settings.opted_out.remove(key);
            // Permanent items are chosen every time, never remembered.
            if selected && !row.item.recommended && row.item.cost != Cost::Permanent {
                self.settings.opted_in.insert(key.clone());
            }
            if !selected && row.item.recommended {
                self.settings.opted_out.insert(key.clone());
            }
        }
        self.save_settings();
        cx.notify();
    }

    pub fn select_recommended(&mut self, cx: &mut Context<Self>) {
        if self.stage == Stage::Cleaning {
            return;
        }
        self.settings.opted_in.clear();
        self.settings.opted_out.clear();
        for row in &mut self.rows {
            row.selected = self.settings.selects(&row.item);
        }
        self.save_settings();
        cx.notify();
    }
}
