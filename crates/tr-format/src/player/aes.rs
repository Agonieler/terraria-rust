//! FIPS 197 AES-128 block operations. State and round keys are column-major.

type Block = [u8; 16];

const fn xtime(a: u8) -> u8 {
    (a << 1) ^ if a & 128 != 0 { 0x1b } else { 0 }
}
const fn multiply(mut a: u8, mut b: u8) -> u8 {
    let mut result = 0;
    while b != 0 {
        if b & 1 != 0 {
            result ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    result
}

// Construct the substitution tables once at compile time from the field
// inverse (x^254, with zero mapping to zero) and AES affine transformation.
const fn substitutions() -> ([u8; 256], [u8; 256]) {
    let mut forward = [0; 256];
    let mut inverse = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut power = i as u8;
        let mut x = 1;
        let mut j = 0;
        while j < 7 {
            power = multiply(power, power);
            x = multiply(x, power);
            j += 1;
        }
        let y =
            x ^ x.rotate_left(1) ^ x.rotate_left(2) ^ x.rotate_left(3) ^ x.rotate_left(4) ^ 0x63;
        forward[i] = y;
        inverse[y as usize] = i as u8;
        i += 1;
    }
    (forward, inverse)
}
const SBOX: ([u8; 256], [u8; 256]) = substitutions();

pub(super) struct Aes128([Block; 11]);

fn add_key(state: &mut Block, key: Block) {
    for (s, k) in state.iter_mut().zip(key) {
        *s ^= k;
    }
}

fn substitute_shift(state: &mut Block, inverse: bool) {
    let old = *state;
    let table = if inverse { &SBOX.1 } else { &SBOX.0 };
    for (i, byte) in state.iter_mut().enumerate() {
        let row = i % 4;
        let shift = if inverse { 4 - row } else { row };
        *byte = table[old[(i + 4 * shift) % 16] as usize];
    }
}

fn mix(state: &mut Block, inverse: bool) {
    for column in state.chunks_exact_mut(4) {
        if inverse {
            // Pre-multiply by MixColumns squared, then use the same forward step.
            let even = xtime(xtime(column[0] ^ column[2]));
            let odd = xtime(xtime(column[1] ^ column[3]));
            column[0] ^= even;
            column[2] ^= even;
            column[1] ^= odd;
            column[3] ^= odd;
        }
        let first = column[0];
        let sum = first ^ column[1] ^ column[2] ^ column[3];
        for i in 0..3 {
            column[i] ^= sum ^ xtime(column[i] ^ column[i + 1]);
        }
        column[3] ^= sum ^ xtime(column[3] ^ first);
    }
}

impl Aes128 {
    pub(super) fn new(key: Block) -> Self {
        let mut keys = [[0; 16]; 11];
        keys[0] = key;
        let mut rc = 1;
        for round in 1..=10 {
            let prev = keys[round - 1];
            let next = &mut keys[round];
            for i in 0..4 {
                next[i] = prev[i] ^ SBOX.0[prev[12 + (i + 1) % 4] as usize];
            }
            next[0] ^= rc;
            rc = xtime(rc);
            for i in 4..16 {
                next[i] = prev[i] ^ next[i - 4];
            }
        }
        Self(keys)
    }
    pub(super) fn encrypt(&self, mut state: Block) -> Block {
        add_key(&mut state, self.0[0]);
        for &key in &self.0[1..10] {
            substitute_shift(&mut state, false);
            mix(&mut state, false);
            add_key(&mut state, key);
        }
        substitute_shift(&mut state, false);
        add_key(&mut state, self.0[10]);
        state
    }
    pub(super) fn decrypt(&self, mut state: Block) -> Block {
        add_key(&mut state, self.0[10]);
        for &key in self.0[1..10].iter().rev() {
            substitute_shift(&mut state, true);
            add_key(&mut state, key);
            mix(&mut state, true);
        }
        substitute_shift(&mut state, true);
        add_key(&mut state, self.0[0]);
        state
    }
}
