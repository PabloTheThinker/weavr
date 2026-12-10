//! Snapshot-based undo/redo. The project is small and `Clone + PartialEq`,
//! so each undo step is simply the whole state before an edit. Edits are
//! coalesced: a drag or a burst of typing becomes one step, committed once
//! the gesture ends (and, while a text field has focus, after a quiet gap).

use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct History<T> {
    undo: VecDeque<T>,
    redo: Vec<T>,
    /// The last committed state.
    baseline: T,
    cap: usize,
    /// When the newest uncommitted change happened (seconds).
    changed_at: Option<f64>,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new(initial: T, cap: usize) -> Self {
        Self { undo: VecDeque::new(), redo: Vec::new(), baseline: initial, cap: cap.max(1), changed_at: None }
    }

    /// Something changed at `now` (not yet committed).
    pub fn note_change(&mut self, now: f64) {
        self.changed_at = Some(now);
    }

    /// Commit pending changes once no gesture is active and `quiet` seconds
    /// have passed since the last change. Returns true if a step was added.
    pub fn observe(&mut self, current: &T, now: f64, gesture: bool, quiet: f64) -> bool {
        let Some(at) = self.changed_at else { return false };
        if gesture || now - at < quiet {
            return false;
        }
        self.changed_at = None;
        self.commit(current)
    }

    /// Commit `current` as a new step right away (if it differs).
    pub fn commit(&mut self, current: &T) -> bool {
        if *current == self.baseline {
            return false;
        }
        let prev = std::mem::replace(&mut self.baseline, current.clone());
        self.undo.push_back(prev);
        while self.undo.len() > self.cap {
            self.undo.pop_front();
        }
        self.redo.clear();
        true
    }

    /// The state to restore for Undo, if any.
    pub fn undo(&mut self, current: &T) -> Option<T> {
        self.changed_at = None;
        self.commit(current);
        let prev = self.undo.pop_back()?;
        let cur = std::mem::replace(&mut self.baseline, prev.clone());
        self.redo.push(cur);
        Some(prev)
    }

    /// The state to restore for Redo, if any. New edits since the last undo
    /// discard the redo stack.
    pub fn redo(&mut self, current: &T) -> Option<T> {
        self.changed_at = None;
        if self.commit(current) {
            return None;
        }
        let next = self.redo.pop()?;
        let cur = std::mem::replace(&mut self.baseline, next.clone());
        self.undo.push_back(cur);
        Some(next)
    }

    /// Forget everything and start from `current`.
    pub fn reset(&mut self, current: T) {
        self.undo.clear();
        self.redo.clear();
        self.baseline = current;
        self.changed_at = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.changed_at.is_some()
    }
    /// A change is waiting to be committed.
    pub fn pending(&self) -> bool {
        self.changed_at.is_some()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_basic() {
        let mut h = History::new(0, 10);
        h.note_change(0.0);
        assert!(h.observe(&1, 0.0, false, 0.0));
        h.note_change(1.0);
        assert!(h.observe(&2, 1.0, false, 0.0));
        assert_eq!(h.undo(&2), Some(1));
        assert_eq!(h.undo(&1), Some(0));
        assert_eq!(h.undo(&0), None);
        assert_eq!(h.redo(&0), Some(1));
        assert_eq!(h.redo(&1), Some(2));
        assert_eq!(h.redo(&2), None);
    }

    #[test]
    fn drags_coalesce_into_one_step() {
        let mut h = History::new(0, 10);
        // A drag: many changes while the pointer is down.
        for (i, v) in [1, 2, 3, 4].iter().enumerate() {
            h.note_change(i as f64 * 0.016);
            assert!(!h.observe(v, i as f64 * 0.016, true, 0.0));
        }
        // Released.
        assert!(h.observe(&4, 0.1, false, 0.0));
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.undo(&4), Some(0));
    }

    #[test]
    fn typing_waits_for_a_quiet_gap() {
        let mut h = History::new(String::new(), 10);
        h.note_change(0.0);
        assert!(!h.observe(&"a".to_string(), 0.1, false, 0.6));
        h.note_change(0.2);
        assert!(!h.observe(&"ab".to_string(), 0.5, false, 0.6));
        assert!(h.observe(&"ab".to_string(), 0.9, false, 0.6));
        assert_eq!(h.undo(&"ab".to_string()), Some(String::new()));
    }

    #[test]
    fn undo_commits_pending_and_new_edit_clears_redo() {
        let mut h = History::new(0, 10);
        h.note_change(0.0);
        // Pending (uncommitted) change is committed by undo, then undone.
        assert_eq!(h.undo(&5), Some(0));
        assert!(h.can_redo());
        // A fresh edit after undo invalidates redo.
        assert_eq!(h.redo(&7), None);
        assert!(!h.can_redo());
        assert_eq!(h.undo(&7), Some(0));
    }

    #[test]
    fn capacity_and_noop_changes() {
        let mut h = History::new(0, 3);
        for v in 1..=10 {
            h.commit(&v);
        }
        assert_eq!(h.undo_len(), 3);
        h.note_change(0.0);
        assert!(!h.observe(&10, 1.0, false, 0.0), "unchanged state adds nothing");
    }
}
