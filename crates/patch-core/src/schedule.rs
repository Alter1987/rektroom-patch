//! Spawner previews that arrive while a room is still loading wait until it finishes. Keys are
//! object identities only; a preview is always replayed with the live object the client passes.

use std::collections::BTreeSet;
use std::sync::Mutex;

/// The most previews kept waiting at once.
pub const MAX_PENDING: usize = 4096;

#[derive(Default)]
struct Inner {
    pending: BTreeSet<usize>,
    active_owner: usize,
    loading: bool,
}

pub struct State(Mutex<Inner>);

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub const fn new() -> Self {
        Self(Mutex::new(Inner { pending: BTreeSet::new(), active_owner: 0, loading: false }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A room load by `owner` started: forget anything still waiting.
    pub fn begin(&self, owner: usize) {
        let mut s = self.lock();
        s.active_owner = owner;
        s.loading = true;
        s.pending.clear();
    }

    /// `owner`'s load finished. A failed load drops the waiting previews.
    pub fn finish(&self, owner: usize, success: bool) {
        let mut s = self.lock();
        if s.active_owner == owner {
            s.loading = false;
            if !success {
                s.pending.clear();
            }
        }
    }

    /// Hold `object`'s preview if a load is running (and there's room).
    pub fn defer(&self, object: usize) -> bool {
        let mut s = self.lock();
        if !s.loading || (!s.pending.contains(&object) && s.pending.len() >= MAX_PENDING) {
            return false;
        }
        s.pending.insert(object);
        true
    }

    /// Whether `object` has a held preview to replay now that loading is over (and forget it).
    pub fn take(&self, object: usize) -> bool {
        let mut s = self.lock();
        !s.loading && s.pending.remove(&object)
    }

    /// `object` is going away: forget its held preview.
    pub fn cancel(&self, object: usize) {
        self.lock().pending.remove(&object);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_previews_during_a_load() {
        let s = State::new();
        assert!(!s.defer(1), "nothing loading");
        s.begin(10);
        assert!(s.defer(1) && s.defer(2) && s.defer(1));
        assert!(!s.take(1), "still loading");
        s.cancel(2);
        s.finish(99, true);
        assert!(!s.take(1), "another owner's finish doesn't count");
        s.finish(10, true);
        assert!(s.take(1) && !s.take(1) && !s.take(2));
        s.begin(11);
        s.defer(3);
        s.finish(11, false);
        assert!(!s.take(3), "a failed load drops them");
        s.begin(12);
        for i in 0..MAX_PENDING {
            assert!(s.defer(1000 + i));
        }
        assert!(!s.defer(1) && s.defer(1000), "full, but a held one can be held again");
    }
}
