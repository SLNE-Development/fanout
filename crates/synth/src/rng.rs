//! Small deterministic random number generator (SplitMix64).
//!
//! Everything random in the engine (probabilities, humanize, noise, variations) is derived from the
//! song seed through this generator, so the same song renders to the same bytes every time.

#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    /// Derive an independent generator from a seed and a list of salts.
    pub fn derive(seed: u64, salts: &[u64]) -> Self {
        Self::new(hash(seed, salts))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.state)
    }

    /// Uniform in `[0, 1)`.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in `[-1, 1)`.
    pub fn bipolar(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }

    /// Uniform integer in `[0, n)`; `n` must be > 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.next_f32() < p
    }
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Stable hash of a seed and salts.
pub fn hash(seed: u64, salts: &[u64]) -> u64 {
    let mut h = mix(seed.wrapping_add(0x5851_F42D_4C95_7F2D));
    for &s in salts {
        h = mix(h ^ s.wrapping_mul(0x2545_F491_4F6C_DD1D));
    }
    h
}

/// Stable hash of a string (FNV-1a), used to salt per-track randomness by name.
pub fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Fast white noise source for audio (xorshift32), deterministic per seed.
#[derive(Debug, Clone)]
pub struct Noise {
    state: u32,
}

impl Noise {
    pub fn new(seed: u64) -> Self {
        let s = (mix(seed) as u32) | 1;
        Self { state: s }
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        (x as i32) as f32 * (1.0 / 2_147_483_648.0)
    }
}
