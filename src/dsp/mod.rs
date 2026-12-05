//! Audio graph: `TerranosSynth → FxRack (eight effects, user-ordered) → Master`.

pub mod arp;
pub mod delay;
pub mod fx;
pub mod parts;
pub mod shared;
pub mod synth;

use crate::params::{Params, P};
use crate::wavetables::Bank;
use shared::Shared;
use soniclaw::core::{
    AudioBuffer, AudioProcessor, Error, ProcessContext, ProcessSpec, SmoothedValue,
};
use soniclaw::engine::Engine;
use std::sync::Arc;
use synth::TerranosSynth;

/// Stereo frames copied to the UI for the scope / spectrum.
pub type TapProducer = rtrb::Producer<[f32; 2]>;
pub type TapConsumer = rtrb::Consumer<[f32; 2]>;

/// Volume, safety clip, peak metering and the UI tap.
struct Master {
    volume: P,
    smooth: SmoothedValue,
    shared: Arc<Shared>,
    tap: Option<TapProducer>,
    sample_rate: f32,
}

impl AudioProcessor for Master {
    fn prepare(&mut self, spec: ProcessSpec) -> Result<(), Error> {
        self.smooth = SmoothedValue::new(self.volume.get(), (spec.sample_rate * 0.02) as usize);
        self.sample_rate = spec.sample_rate as f32;
        Ok(())
    }
    fn reset(&mut self) {}
    fn process(&mut self, buffer: &mut AudioBuffer<'_>, _: &ProcessContext<'_>) {
        let ch = buffer.channels();
        let v = self.volume.get();
        self.smooth.set_target(v * v);
        let (mut pl, mut pr) = (0.0f32, 0.0f32);
        for f in buffer.samples_mut().chunks_exact_mut(ch) {
            let g = self.smooth.next_value();
            for s in f.iter_mut() {
                // gentle soft-clip above ~-3 dBFS so stacked voices can't hard-clip harshly
                let x = *s * g;
                *s = if x.abs() < 0.7 {
                    x
                } else {
                    x.signum() * (0.7 + 0.3 * ((x.abs() - 0.7) / 0.3).tanh())
                };
            }
            let (l, r) = (f[0], f[ch.min(2) - 1]);
            pl = pl.max(l.abs());
            pr = pr.max(r.abs());
            if let Some(t) = &mut self.tap {
                let _ = t.push([l, r]);
            }
        }
        self.shared.add_peak(pl, pr);
        // the synth marked the start of this block; it runs first in the graph
        self.shared.block_finished(buffer.frames(), self.sample_rate);
    }
}

/// Build a fresh, unprepared engine. FX reuse the app's parameter handles so
/// state survives device restarts.
pub fn build_engine(
    params: &Arc<Params>,
    bank: &Arc<Bank>,
    shared: &Arc<Shared>,
    tap: Option<TapProducer>,
) -> Result<Engine, Error> {
    let mut engine = Engine::default();
    engine.push(TerranosSynth::new(
        params.clone(),
        bank.clone(),
        shared.clone(),
    ));
    engine.push(fx::FxRack::new(params, shared)?);
    engine.push(Master {
        volume: params.volume.clone(),
        smooth: SmoothedValue::new(0.5, 960),
        shared: shared.clone(),
        tap,
        sample_rate: 48_000.0,
    });
    Ok(engine)
}
