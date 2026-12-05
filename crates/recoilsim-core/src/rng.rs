//! numpy's random numbers, exactly: `np.random.default_rng(seed)` is a PCG64 generator seeded
//! through a SeedSequence. Reproducing both lets the Rust engine draw the very numbers the
//! Python engine draws, in the same order, so the two can be compared number for number.
//!
//! Sources (numpy 2.x): `numpy/random/bit_generator.pyx` (SeedSequence),
//! `numpy/random/src/pcg64/pcg64.h` (PCG64 XSL-RR 128/64), `numpy/random/src/distributions/`
//! (`next_double`, the Lemire bounded integers).

// ------------------------------------------------------------------ SeedSequence
const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const XSHIFT: u32 = 16;
const POOL_SIZE: usize = 4;

fn hashmix(value: u32, hash_const: &mut u32) -> u32 {
    let mut v = value ^ *hash_const;
    *hash_const = hash_const.wrapping_mul(MULT_A);
    v = v.wrapping_mul(*hash_const);
    v ^ (v >> XSHIFT)
}

fn mix(x: u32, y: u32) -> u32 {
    let r = MIX_MULT_L.wrapping_mul(x).wrapping_sub(MIX_MULT_R.wrapping_mul(y));
    r ^ (r >> XSHIFT)
}

/// numpy's `SeedSequence(entropy)` (no spawn key): mixes the seed's 32-bit words into a pool
/// that then gives any number of well-spread state words.
#[derive(Clone, Debug)]
pub struct SeedSequence {
    pool: [u32; POOL_SIZE],
}

impl SeedSequence {
    /// From the seed's 32-bit words, least significant first (as numpy splits a Python int).
    pub fn from_words(entropy: &[u32]) -> Self {
        let entropy: &[u32] = if entropy.is_empty() { &[0] } else { entropy };
        let mut hc = INIT_A;
        let mut pool = [0u32; POOL_SIZE];
        for (i, slot) in pool.iter_mut().enumerate() {
            *slot = hashmix(entropy.get(i).copied().unwrap_or(0), &mut hc);
        }
        for src in 0..POOL_SIZE {
            for dst in 0..POOL_SIZE {
                if src != dst {
                    let h = hashmix(pool[src], &mut hc);
                    pool[dst] = mix(pool[dst], h);
                }
            }
        }
        for &e in entropy.iter().skip(POOL_SIZE) {
            for slot in pool.iter_mut() {
                let h = hashmix(e, &mut hc);
                *slot = mix(*slot, h);
            }
        }
        SeedSequence { pool }
    }

    pub fn from_u64(seed: u64) -> Self {
        Self::from_words(&words_of(&[seed as u32, (seed >> 32) as u32]))
    }

    /// `generate_state(n, np.uint32)`.
    pub fn generate_u32(&self, n: usize) -> Vec<u32> {
        let mut hc = INIT_B;
        (0..n)
            .map(|i| {
                let mut v = self.pool[i % POOL_SIZE] ^ hc;
                hc = hc.wrapping_mul(MULT_B);
                v = v.wrapping_mul(hc);
                v ^ (v >> XSHIFT)
            })
            .collect()
    }

    /// `generate_state(n, np.uint64)`: twice the 32-bit words, paired little-endian.
    pub fn generate_u64(&self, n: usize) -> Vec<u64> {
        self.generate_u32(2 * n)
            .chunks(2)
            .map(|w| u64::from(w[0]) | (u64::from(w[1]) << 32))
            .collect()
    }
}

/// A seed's 32-bit words without the leading (most significant) zeros, but at least one word:
/// how numpy turns a Python int into SeedSequence entropy.
fn words_of(w: &[u32]) -> Vec<u32> {
    let mut v = w.to_vec();
    while v.len() > 1 && *v.last().unwrap() == 0 {
        v.pop();
    }
    v
}

/// The 32-bit words of a non-negative decimal integer of any size (seeds above 2^64 included).
pub fn words_from_decimal(s: &str) -> Option<Vec<u32>> {
    let mut digits: Vec<u32> = s
        .trim()
        .bytes()
        .map(|b| b.checked_sub(b'0').filter(|d| *d < 10).map(u32::from))
        .collect::<Option<_>>()?;
    if digits.is_empty() {
        return None;
    }
    let mut words = Vec::new();
    // repeated division by 2^32
    while !(digits.len() == 1 && digits[0] == 0) {
        let mut rem: u64 = 0;
        let mut q = Vec::with_capacity(digits.len());
        for &d in &digits {
            let cur = rem * 10 + u64::from(d);
            let qd = cur >> 32;
            rem = cur & 0xffff_ffff;
            if !(q.is_empty() && qd == 0) {
                q.push(qd as u32);
            }
        }
        words.push(rem as u32);
        digits = if q.is_empty() { vec![0] } else { q };
    }
    Some(words_of(if words.is_empty() { &[0] } else { &words }))
}

// ------------------------------------------------------------------ PCG64
const PCG_MULT: u128 = (2_549_297_995_355_413_924u128 << 64) | 4_865_540_595_714_422_341u128;

/// numpy's PCG64 bit generator (XSL-RR 128/64), with numpy's 32-bit half buffering.
#[derive(Clone, Debug)]
pub struct Pcg64 {
    state: u128,
    inc: u128,
    has_uint32: bool,
    uinteger: u32,
}

impl Pcg64 {
    pub fn from_seed_sequence(ss: &SeedSequence) -> Self {
        let v = ss.generate_u64(4);
        let initstate = (u128::from(v[0]) << 64) | u128::from(v[1]);
        let initseq = (u128::from(v[2]) << 64) | u128::from(v[3]);
        let mut g = Pcg64 {
            state: 0,
            inc: (initseq << 1) | 1,
            has_uint32: false,
            uinteger: 0,
        };
        g.step();
        g.state = g.state.wrapping_add(initstate);
        g.step();
        g
    }

    #[inline]
    fn step(&mut self) {
        self.state = self.state.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
    }

    /// `next_uint64` (`bit_generator.random_raw()`).
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.step();
        let s = self.state;
        let x = ((s >> 64) as u64) ^ (s as u64);
        x.rotate_right((s >> 122) as u32)
    }

    /// `next_uint32`: each 64-bit output gives two, low half first.
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        if self.has_uint32 {
            self.has_uint32 = false;
            return self.uinteger;
        }
        let n = self.next_u64();
        self.has_uint32 = true;
        self.uinteger = (n >> 32) as u32;
        n as u32
    }
}

// ------------------------------------------------------------------ Generator
/// `np.random.Generator(PCG64(seed))`: the draws the engine uses.
#[derive(Clone, Debug)]
pub struct Generator {
    pub bits: Pcg64,
}

impl Generator {
    /// `np.random.default_rng(seed)` for a seed of any size, as its 32-bit words.
    pub fn from_words(words: &[u32]) -> Self {
        Generator {
            bits: Pcg64::from_seed_sequence(&SeedSequence::from_words(words)),
        }
    }

    /// `np.random.default_rng(seed)`.
    pub fn new(seed: u64) -> Self {
        Generator {
            bits: Pcg64::from_seed_sequence(&SeedSequence::from_u64(seed)),
        }
    }

    /// `random()`: a double in [0, 1) from the top 53 bits.
    #[inline]
    pub fn random(&mut self) -> f64 {
        (self.bits.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    /// `random(n)` / `random(shape)`, filled in row-major order.
    pub fn fill_random(&mut self, out: &mut [f64]) {
        for x in out {
            *x = self.random();
        }
    }

    /// `integers(low, high)` (high excluded), for ranges up to 2^32 values: Lemire's
    /// method on 32-bit draws, as numpy does for them.
    pub fn integers(&mut self, low: i64, high: i64) -> i64 {
        assert!(high > low, "integers: empty range");
        let rng = (high - low - 1) as u64;
        if rng == 0 {
            return low; // numpy draws nothing for a single value
        }
        assert!(
            rng <= u64::from(u32::MAX),
            "integers: ranges over 2^32 values aren't used by the engine"
        );
        low + i64::from(self.bounded_lemire_u32(rng as u32))
    }

    /// `choice(n, size, replace=False)` (shuffled, as numpy's default): a tail shuffle of
    /// 0..n, or Floyd's algorithm when few are taken from many, as numpy picks them.
    pub fn choice_no_replace(&mut self, n: usize, size: usize) -> Vec<usize> {
        assert!(size <= n && n <= u32::MAX as usize, "choice: bad sizes");
        let bounded = |g: &mut Self, rng: usize| if rng == 0 { 0 } else { g.bounded_lemire_u32(rng as u32) as usize };
        if n > 10000 && size > n / 50 {
            let mut idx: Vec<usize> = (0..n).collect();
            let first = (n - size).max(1);
            for i in (first..n).rev() {
                let j = bounded(self, i);
                idx.swap(i, j);
            }
            return idx.split_off(n - size);
        }
        let mut mask = (1.2 * size as f64) as u64;
        for sh in [1, 2, 4, 8, 16, 32] {
            mask |= mask >> sh;
        }
        let mut table = vec![u64::MAX; mask as usize + 1];
        let mut out = vec![0usize; size];
        for j in n - size..n {
            let val = bounded(self, j) as u64;
            let mut loc = val & mask;
            while table[loc as usize] != u64::MAX && table[loc as usize] != val {
                loc = (loc + 1) & mask;
            }
            if table[loc as usize] == u64::MAX {
                table[loc as usize] = val;
                out[j + size - n] = val as usize;
            } else {
                loc = j as u64 & mask;
                while table[loc as usize] != u64::MAX {
                    loc = (loc + 1) & mask;
                }
                table[loc as usize] = j as u64;
                out[j + size - n] = j;
            }
        }
        for i in (1..size).rev() {
            let j = bounded(self, i);
            out.swap(i, j);
        }
        out
    }

    fn bounded_lemire_u32(&mut self, rng: u32) -> u32 {
        if rng == u32::MAX {
            return self.bits.next_u32();
        }
        let excl = u64::from(rng) + 1;
        let mut m = u64::from(self.bits.next_u32()) * excl;
        let mut leftover = m & 0xffff_ffff;
        if leftover < excl {
            let threshold = (u64::from(u32::MAX) - u64::from(rng)) % excl;
            while leftover < threshold {
                m = u64::from(self.bits.next_u32()) * excl;
                leftover = m & 0xffff_ffff;
            }
        }
        (m >> 32) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_words() {
        assert_eq!(words_from_decimal("0").unwrap(), vec![0]);
        assert_eq!(words_from_decimal("4294967295").unwrap(), vec![u32::MAX]);
        assert_eq!(words_from_decimal("4294967299").unwrap(), vec![3, 1]);
        assert_eq!(words_from_decimal("18446744073709563961").unwrap(), vec![12345, 0, 1]);
        assert!(words_from_decimal("12a").is_none());
    }
}
