//! Envelopes.

use super::SR;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Release,
}

/// ADSR envelope: linear attack, exponential decay and release. Attack starts from the current
/// level (retrigger without clicks); attack ≥ 1 ms and release ≥ 3 ms to avoid clicks.
#[derive(Debug, Clone)]
pub struct Adsr {
    attack_inc: f32,
    decay_coef: f32,
    sustain: f32,
    release_coef: f32,
    stage: Stage,
    pub level: f32,
}

/// Coefficient for an exponential segment that falls to ~1 % (-40 dB) within `secs`.
fn exp_coef(secs: f32) -> f32 {
    (-4.6 / (secs.max(0.0005) * SR)).exp()
}

impl Adsr {
    pub fn new(attack: f32, decay: f32, sustain: f32, release: f32) -> Self {
        Self {
            attack_inc: 1.0 / (attack.max(0.001) * SR),
            decay_coef: exp_coef(decay),
            sustain: sustain.clamp(0.0, 1.0),
            release_coef: exp_coef(release.max(0.003)),
            stage: Stage::Idle,
            level: 0.0,
        }
    }

    pub fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    pub fn is_released(&self) -> bool {
        matches!(self.stage, Stage::Release | Stage::Idle)
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += self.attack_inc;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level = self.sustain + (self.level - self.sustain) * self.decay_coef;
                if self.sustain == 0.0 && self.level < 3e-4 {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
            Stage::Release => {
                self.level *= self.release_coef;
                if self.level < 1e-3 {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

/// Exponential decay from 1 to ~0 over `secs` (-60 dB), with a short linear attack.
#[derive(Debug, Clone)]
pub struct Decay {
    pub level: f32,
    coef: f32,
    attack_left: u32,
    attack_len: u32,
}

impl Decay {
    pub fn new(secs: f32, attack_secs: f32) -> Self {
        let attack_len = (attack_secs.max(0.0) * SR) as u32;
        Self {
            level: if attack_len == 0 { 1.0 } else { 0.0 },
            coef: (-6.9 / (secs.max(0.001) * SR)).exp(),
            attack_left: attack_len,
            attack_len,
        }
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        if self.attack_left > 0 {
            self.attack_left -= 1;
            let v = 1.0 - self.attack_left as f32 / self.attack_len as f32;
            self.level = v;
            return v;
        }
        let v = self.level;
        self.level *= self.coef;
        v
    }

    pub fn done(&self) -> bool {
        self.attack_left == 0 && self.level < 3e-4
    }
}
