//! Audio graph: `TerranosSynth → Drive → Chorus → Phaser → Delay → Reverb → Master`.
//! The five FX are Soniclaw `AutomatedEffect`s sharing the app's parameters.

pub mod arp;
pub mod delay;
pub mod parts;
pub mod shared;
pub mod synth;

use crate::params::{Params, FX_DELAY, FX_KINDS, FX_PREFIX, P};
use crate::wavetables::Bank;
use shared::Shared;
use soniclaw::core::{
    AudioBuffer, AudioProcessor, Error, ProcessContext, ProcessSpec, SmoothedValue,
};
use soniclaw::dsp::AutomatedEffect;
use soniclaw::engine::Engine;
use std::sync::Arc;
use synth::TerranosSynth;

/// Stereo frames copied to the UI for the scope / spectrum.
pub type TapProducer = rtrb::Producer<[f32; 2]>;
pub type TapConsumer = rtrb::Consumer<[f32; 2]>;

/// An FX slot that can be switched in and out without rebuilding the graph.
enum Fx {
    Auto(Box<AutomatedEffect>),
    Delay(Box<delay::PingPong>),
}

impl Fx {
    fn p(&mut self) -> &mut dyn AudioProcessor {
        match self {
            Fx::Auto(f) => f.as_mut(),
            Fx::Delay(d) => d.as_mut(),
        }
    }
}

struct FxSlot {
    fx: Fx,
    on: P,
    was_on: bool,
    /// False when the effect can't run at this sample rate (some effects stop at
    /// 192 kHz); the slot is then bypassed instead of failing the whole engine.
    available: bool,
}

impl AudioProcessor for FxSlot {
    fn prepare(&mut self, spec: ProcessSpec) -> Result<(), Error> {
        let spec = spec.validate()?;
        self.available = self.fx.p().prepare(spec).is_ok();
        Ok(())
    }
    fn reset(&mut self) {
        if self.available {
            self.fx.p().reset();
        }
    }
    fn process(&mut self, buffer: &mut AudioBuffer<'_>, context: &ProcessContext<'_>) {
        let on = self.on.get() > 0.5 && self.available;
        if on {
            if !self.was_on {
                // clear tails from the last time it ran
                self.fx.p().reset();
            }
            self.fx.p().process(buffer, context);
        }
        self.was_on = on;
    }
    fn latency_frames(&self) -> usize {
        if !self.available {
            return 0;
        }
        match &self.fx {
            Fx::Auto(f) => f.latency_frames(),
            Fx::Delay(_) => 0,
        }
    }
}

/// Volume, safety clip, peak metering and the UI tap.
struct Master {
    volume: P,
    smooth: SmoothedValue,
    shared: Arc<Shared>,
    tap: Option<TapProducer>,
}

impl AudioProcessor for Master {
    fn prepare(&mut self, spec: ProcessSpec) -> Result<(), Error> {
        self.smooth = SmoothedValue::new(self.volume.get(), (spec.sample_rate * 0.02) as usize);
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
    for i in 0..5 {
        let fx = if i == FX_DELAY {
            let p = &params.fx[i];
            Fx::Delay(Box::new(delay::PingPong::new(
                p[0].clone(),
                p[1].clone(),
                p[2].clone(),
                p[3].clone(),
                p[4].clone(),
                params.delay_sync.clone(),
                params.delay_div.clone(),
                shared.clone(),
            )))
        } else {
            let mut fx = AutomatedEffect::new(FX_KINDS[i], FX_PREFIX[i])?;
            fx.reuse_parameters(&params.fx[i])?;
            Fx::Auto(Box::new(fx))
        };
        engine.push(FxSlot {
            fx,
            on: params.fx_on[i].clone(),
            was_on: false,
            available: true,
        });
    }
    engine.push(Master {
        volume: params.volume.clone(),
        smooth: SmoothedValue::new(0.5, 960),
        shared: shared.clone(),
        tap,
    });
    Ok(engine)
}
