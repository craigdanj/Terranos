//! Undo/redo for parameter changes.
//!
//! Every frame the interface compares all parameter values with the last
//! committed snapshot. A change becomes one undo step once it has settled: the
//! mouse button is up and nothing has moved for a moment. So a whole knob drag,
//! a sweep on a MIDI controller or a preset load each undo in one go.

use crate::params::Params;

/// Changes must be still this long (seconds) before they become a step.
const SETTLE: f64 = 0.4;
/// Oldest steps are dropped beyond this.
const MAX_STEPS: usize = 200;

/// Parameters that are performance gestures, not edits (the mod wheel).
fn excluded(id: &str) -> bool {
    id == "perf.wheel"
}

pub struct History {
    undo: Vec<Vec<f32>>,
    redo: Vec<Vec<f32>>,
    /// Values as of the last step.
    committed: Vec<f32>,
    /// Values last frame, to tell when changes stop.
    seen: Vec<f32>,
    changed_at: f64,
    skip: Vec<bool>,
}

fn snapshot(params: &Params) -> Vec<f32> {
    params.all.iter().map(|p| p.get()).collect()
}

impl History {
    pub fn new(params: &Params) -> Self {
        let now = snapshot(params);
        Self {
            undo: vec![],
            redo: vec![],
            committed: now.clone(),
            seen: now,
            changed_at: 0.0,
            skip: params.all.iter().map(|p| excluded(p.info().id)).collect(),
        }
    }

    /// Any real difference? Float round-trips (a log knob re-deriving its value)
    /// can move a value by a few parts in 10⁷; those aren't edits.
    fn differs(&self, a: &[f32], b: &[f32]) -> bool {
        a.iter().zip(b).zip(&self.skip).any(|((x, y), skip)| !skip && (x - y).abs() > 1e-5 * x.abs().max(y.abs()).max(1.0))
    }

    /// Call once per frame. `busy` = a mouse button is down (a drag in progress).
    pub fn track(&mut self, params: &Params, time: f64, busy: bool) {
        let now = snapshot(params);
        if self.differs(&now, &self.seen) {
            self.changed_at = time;
            self.seen = now.clone();
        }
        if !busy && time - self.changed_at >= SETTLE {
            self.commit(now);
        }
    }

    fn commit(&mut self, now: Vec<f32>) {
        if self.differs(&now, &self.committed) {
            let before = std::mem::replace(&mut self.committed, now);
            self.undo.push(before);
            if self.undo.len() > MAX_STEPS {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    fn apply(&mut self, params: &Params, values: Vec<f32>) {
        let current = snapshot(params);
        for ((p, v), skip) in params.all.iter().zip(&values).zip(&self.skip) {
            if !skip {
                let _ = p.set(*v);
            }
        }
        // the restored values become the committed state (with the wheel as it is now)
        let merged: Vec<f32> = values.iter().zip(&current).zip(&self.skip).map(|((v, c), skip)| if *skip { *c } else { *v }).collect();
        self.committed = merged.clone();
        self.seen = merged;
    }

    pub fn undo(&mut self, params: &Params) -> bool {
        // a change still settling counts as the newest step
        self.commit(snapshot(params));
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(self.committed.clone());
        self.apply(params, prev);
        true
    }

    pub fn redo(&mut self, params: &Params) -> bool {
        self.commit(snapshot(params));
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(self.committed.clone());
        self.apply(params, next);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.differs(&self.seen, &self.committed)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_coalesce_and_undo_redo_round_trip() {
        let p = Params::new(12).unwrap();
        let mut h = History::new(&p);
        let cut = &p.filt[0].cutoff;
        let start = cut.get();
        // a drag: many changes while the mouse is down, then release
        for (i, v) in [1000.0, 1200.0, 1500.0].iter().enumerate() {
            cut.set(*v).unwrap();
            h.track(&p, i as f64 * 0.016, true);
        }
        h.track(&p, 0.1, false);
        assert!(!h.can_redo());
        h.track(&p, 1.0, false); // settled: one step
        p.eng[0].pos.set(0.7).unwrap();
        h.track(&p, 1.1, false);
        h.track(&p, 2.0, false);
        assert!(h.undo(&p));
        assert_eq!(p.eng[0].pos.get(), 0.0);
        assert_eq!(cut.get(), 1500.0);
        assert!(h.undo(&p));
        assert_eq!(cut.get(), start);
        assert!(!h.undo(&p));
        assert!(h.redo(&p) && h.redo(&p));
        assert_eq!((cut.get(), p.eng[0].pos.get()), (1500.0, 0.7));
        // a new edit clears redo
        assert!(h.undo(&p));
        p.amp.a.set(0.5).unwrap();
        h.track(&p, 3.0, false);
        h.track(&p, 4.0, false);
        assert!(!h.can_redo());
    }

    #[test]
    fn undo_catches_an_unsettled_change_and_ignores_the_wheel() {
        let p = Params::new(12).unwrap();
        let mut h = History::new(&p);
        p.wheel.set(0.8).unwrap();
        h.track(&p, 0.0, false);
        h.track(&p, 1.0, false);
        assert!(!h.can_undo(), "mod wheel moves aren't edits");
        p.volume.set(0.3).unwrap();
        h.track(&p, 1.05, false);
        assert!(h.undo(&p)); // before it settled
        assert_eq!(p.volume.get(), 0.8);
        assert_eq!(p.wheel.get(), 0.8, "undo leaves the wheel alone");
        // rounding noise isn't a step
        p.filt[0].cutoff.set(2399.9998).unwrap();
        h.track(&p, 5.0, false);
        h.track(&p, 6.0, false);
        assert!(h.undo.is_empty() && h.can_redo(), "noise must not create a step (or clear redo)");
    }
}
