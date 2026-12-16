//! Non-destructive edit history (Undo/Redo) operating on lightweight `PipelineParams` snapshots.

use crate::params::PipelineParams;
use crate::pipeline::PipelineStep;
use crate::presets::PresetId;

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub label: String,
    pub params: PipelineParams,
    pub active_step: PipelineStep,
    pub active_preset: Option<PresetId>,
    pub auto_synced_steps: [bool; 18],
}

impl HistoryEntry {
    pub fn new(
        label: impl Into<String>,
        params: PipelineParams,
        active_step: PipelineStep,
        active_preset: Option<PresetId>,
        auto_synced_steps: [bool; 18],
    ) -> Self {
        Self {
            label: label.into(),
            params,
            active_step,
            active_preset,
            auto_synced_steps,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EditHistory {
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    max_entries: usize,
    pending_before: Option<HistoryEntry>,
}

impl Default for EditHistory {
    fn default() -> Self {
        Self::with_capacity(50)
    }
}

impl EditHistory {
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_entries: max_entries.max(4),
            pending_before: None,
        }
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.pending_before = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn undo_entries(&self) -> &[HistoryEntry] {
        &self.undo_stack
    }

    pub fn has_pending_continuous(&self) -> bool {
        self.pending_before.is_some()
    }

    /// Records a completed discrete action when `before.params` actually differs from `current_params`.
    pub fn record_discrete(&mut self, before: HistoryEntry, current_params: &PipelineParams) -> bool {
        if before.params == *current_params {
            return false;
        }
        self.pending_before = None;
        self.push_undo(before);
        true
    }

    /// Captures the state before an interactive pointer drag starts; ignored if a drag is already open.
    pub fn begin_continuous(&mut self, before: HistoryEntry) {
        if self.pending_before.is_none() {
            self.pending_before = Some(before);
        }
    }

    /// Commits a coalesced continuous drag if parameters changed between drag start and release.
    pub fn commit_continuous(
        &mut self,
        current_params: &PipelineParams,
        label: impl Into<String>,
    ) -> bool {
        let Some(mut before) = self.pending_before.take() else {
            return false;
        };
        if before.params == *current_params {
            return false;
        }
        before.label = label.into();
        self.push_undo(before);
        true
    }

    fn push_undo(&mut self, entry: HistoryEntry) {
        self.undo_stack.push(entry);
        self.redo_stack.clear();
        while self.undo_stack.len() > self.max_entries {
            self.undo_stack.remove(0);
        }
    }

    pub fn undo(&mut self, mut current: HistoryEntry) -> Option<HistoryEntry> {
        self.pending_before = None;
        let prev = self.undo_stack.pop()?;
        current.label = prev.label.clone();
        self.redo_stack.push(current);
        Some(prev)
    }

    pub fn redo(&mut self, mut current: HistoryEntry) -> Option<HistoryEntry> {
        self.pending_before = None;
        let next = self.redo_stack.pop()?;
        current.label = next.label.clone();
        self.undo_stack.push(current);
        Some(next)
    }

    /// Restores the state recorded at `idx` in `undo_stack`, moving intermediate steps to `redo_stack`.
    pub fn jump_to_undo_index(
        &mut self,
        idx: usize,
        mut current: HistoryEntry,
    ) -> Option<HistoryEntry> {
        if idx >= self.undo_stack.len() {
            return None;
        }
        let steps_back = self.undo_stack.len() - idx;
        for _ in 0..steps_back {
            current = self.undo(current)?;
        }
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::build_preset_params;

    fn sample_entry(label: &str, p: PipelineParams) -> HistoryEntry {
        HistoryEntry::new(
            label,
            p,
            PipelineStep::AutoStretch,
            Some(PresetId::CleanStart),
            [false; 18],
        )
    }

    #[test]
    fn discrete_undo_redo_and_new_edit_clears_redo() {
        let mut h = EditHistory::default();
        let clean = PipelineParams::clean_start(true);
        let mut s1 = clean.clone();
        s1.background.enabled = true;
        let mut s2 = s1.clone();
        s2.vibrance.enabled = true;
        s2.vibrance.vibrance = 0.25;

        assert!(!h.record_discrete(sample_entry("No-op", clean.clone()), &clean));
        assert!(h.record_discrete(sample_entry("Enable Background", clean.clone()), &s1));
        assert!(h.record_discrete(sample_entry("Enable Vibrance", s1.clone()), &s2));
        assert_eq!(h.undo_len(), 2);

        let restored1 = h.undo(sample_entry("cur", s2.clone())).unwrap();
        assert_eq!(restored1.params, s1);
        assert_eq!(restored1.label, "Enable Vibrance");
        assert!(h.can_redo());

        let restored0 = h.undo(sample_entry("cur", s1.clone())).unwrap();
        assert_eq!(restored0.params, clean);
        assert_eq!(h.redo_len(), 2);

        let redone = h.redo(sample_entry("cur", clean.clone())).unwrap();
        assert_eq!(redone.params, s1);

        let branched = build_preset_params(PresetId::BalancedDeepSky, None, true);
        assert!(h.record_discrete(sample_entry("Apply Preset", s1), &branched));
        assert!(!h.can_redo(), "new edit must clear redo stack");
    }

    #[test]
    fn continuous_drag_coalesces_into_single_undo_entry() {
        let mut h = EditHistory::with_capacity(4);
        let base = PipelineParams::clean_start(true);
        h.begin_continuous(sample_entry("Drag", base.clone()));

        let mut mid = base.clone();
        mid.vibrance.vibrance = 0.2;
        // Repeated begin_continuous calls during a multi-frame drag keep the original state.
        h.begin_continuous(sample_entry("Mid", mid.clone()));

        let mut end = base.clone();
        end.vibrance.enabled = true;
        end.vibrance.vibrance = 0.45;
        assert!(h.commit_continuous(&end, "Adjust Vibrance"));
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.undo_entries()[0].params, base);

        let undone = h.undo(sample_entry("cur", end)).unwrap();
        assert_eq!(undone.params, base);
    }

    #[test]
    fn jump_to_undo_index_moves_all_later_steps_to_redo() {
        let mut h = EditHistory::with_capacity(5);
        let p0 = PipelineParams::clean_start(true);
        let mut p1 = p0.clone();
        p1.background.enabled = true;
        let mut p2 = p1.clone();
        p2.color_cal.enabled = true;
        let mut p3 = p2.clone();
        p3.vibrance.enabled = true;

        h.record_discrete(sample_entry("Step A", p0.clone()), &p1);
        h.record_discrete(sample_entry("Step B", p1.clone()), &p2);
        h.record_discrete(sample_entry("Step C", p2.clone()), &p3);

        let jumped = h.jump_to_undo_index(0, sample_entry("cur", p3.clone())).unwrap();
        assert_eq!(jumped.params, p0);
        assert_eq!(h.undo_len(), 0);
        assert_eq!(h.redo_len(), 3);
        let r1 = h.redo(sample_entry("cur", p0)).unwrap();
        assert_eq!(r1.params, p1);
    }
}
