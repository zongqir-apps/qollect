use std::collections::{HashSet, VecDeque};
use qollect_presenter::PresenterAction;
use super::HudToastState;

/// Monotonic generation token for cancelling stale async timers / callbacks.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SeqToken(u64);

impl SeqToken {
    #[inline] pub(crate) fn bump(&mut self) -> u64 { self.0 = self.0.wrapping_add(1); self.0 }
    #[inline] pub(crate) fn matches(self, seq: u64) -> bool { self.0 == seq }
    #[inline] pub(crate) fn get(self) -> u64 { self.0 }
}

/// Consolidated transient animation/timer/generation state owned by `QollectHudView`.
#[derive(Default)]
pub(crate) struct HudEphemeralState {
    pub(crate) preview_sync: SeqToken,
    pub(crate) image_cache_clear: SeqToken,
    pub(crate) share: SeqToken,
    pub(crate) ai: SeqToken,
    pub(crate) pending_delete: SeqToken,
    pub(crate) pending_delete_id: Option<String>,
    pub(crate) preview_open: SeqToken,
    pub(crate) copy_flash_seq: SeqToken,
    pub(crate) copy_flash: Option<(String, u64)>,
    pub(crate) new_card_flash_seq: SeqToken,
    pub(crate) new_card_flash: Option<(String, u64)>,
    pub(crate) toast_seq: SeqToken,
    pub(crate) toast: Option<HudToastState>,
    pub(crate) hover_peek_seq: SeqToken,
    pub(crate) native_resize_seq: SeqToken,
    pub(crate) last_capture_seq: u64,
    pub(crate) last_data_cleared_seq: u64,
    pub(crate) last_scroll_to_top_seq: u64,
    pub(crate) intent_queue: VecDeque<PresenterAction>,
    pub(crate) intent_in_flight: bool,
    pub(crate) in_flight_ocr_ids: HashSet<String>,
    pub(crate) in_flight_ai_tag_ids: HashSet<String>,
}

impl HudEphemeralState {
    pub(crate) fn with_initial_seqs(capture_seq: u64, data_cleared_seq: u64) -> Self {
        Self { last_capture_seq: capture_seq, last_data_cleared_seq: data_cleared_seq, ..Self::default() }
    }
}

/// Enqueue a fast presenter intent FIFO while coalescing consecutive tail search intents
/// so rapid typing never builds an unbounded query backlog.
pub(crate) fn enqueue_coalesced_intent(queue: &mut VecDeque<PresenterAction>, action: PresenterAction) {
    let replace_tail = matches!(
        (queue.back(), &action),
        (Some(PresenterAction::UpdateSearchInput(_)), PresenterAction::UpdateSearchInput(_))
            | (Some(PresenterAction::SearchImmediate(_)), PresenterAction::SearchImmediate(_))
            | (Some(PresenterAction::CommitDebouncedSearch { .. }), PresenterAction::CommitDebouncedSearch { .. })
    );
    if replace_tail {
        let _ = queue.pop_back();
    }
    queue.push_back(action);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seq_token_bumps_and_invalidates_prior_generations() {
        let mut tok = SeqToken::default();
        assert_eq!(tok.get(), 0);
        let s1 = tok.bump();
        assert_eq!(s1, 1);
        assert!(tok.matches(s1));
        let s2 = tok.bump();
        assert!(!tok.matches(s1));
        assert!(tok.matches(s2));
    }

    #[test]
    fn enqueue_coalesced_intent_collapses_consecutive_searches_without_reordering_barriers() {
        let mut q = VecDeque::new();
        enqueue_coalesced_intent(&mut q, PresenterAction::UpdateSearchInput("a".into()));
        enqueue_coalesced_intent(&mut q, PresenterAction::UpdateSearchInput("ab".into()));
        enqueue_coalesced_intent(&mut q, PresenterAction::UpdateSearchInput("abc".into()));
        assert_eq!(q.len(), 1);
        assert!(matches!(q.front(), Some(PresenterAction::UpdateSearchInput(s)) if s == "abc"));

        // Non-search barrier prevents coalescing across causal boundaries.
        enqueue_coalesced_intent(&mut q, PresenterAction::ToggleSurfaceMode);
        enqueue_coalesced_intent(&mut q, PresenterAction::UpdateSearchInput("d".into()));
        enqueue_coalesced_intent(&mut q, PresenterAction::UpdateSearchInput("de".into()));
        assert_eq!(q.len(), 3);
        assert!(matches!(q.back(), Some(PresenterAction::UpdateSearchInput(s)) if s == "de"));

        // Consecutive debounced commits also collapse to the newest sequence.
        enqueue_coalesced_intent(&mut q, PresenterAction::CommitDebouncedSearch { seq: 1 });
        enqueue_coalesced_intent(&mut q, PresenterAction::CommitDebouncedSearch { seq: 2 });
        assert_eq!(q.len(), 4);
        assert!(matches!(q.back(), Some(PresenterAction::CommitDebouncedSearch { seq: 2 })));
    }
}
