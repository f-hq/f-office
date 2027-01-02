//! Signed 256-bit whole-number arithmetic for intermediate shape-guide formulas.
//!
//! Preset definitions such as `circularArrow` form degree-4 intermediates (`r² · d²`) that
//! exceed [`f_office_units::fixed::LIMIT`] even at ordinary page sizes, while the final path
//! coordinates stay inside the shape's box. Storing guide values in [`Wide`] keeps every
//! intermediate exact without floating-point arithmetic, heap allocation, or panics, while
//! [`Wide::to_limited`] still enforces [`fixed::LIMIT`] on outputs that leave the guide stage.

use std::cmp::Ordering;

use f_office_units::fixed;

/// Unsigned 256-bit integer stored in little-endian 64-bit limbs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct U256(pub(super) [u64; 4]);

/// Unsigned 512-bit integer stored in little-endian 64-bit limbs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct U512(pub(super) [u64; 8]);

fn low_u64(value: u128) -> u64 {
    u64::try_from(value & u128::from(u64::MAX)).unwrap_or(0)
}

fn cmp_limbs(lhs: &[u64], rhs: &[u64]) -> Ordering {
    for (&a, &b) in lhs.iter().zip(rhs.iter()).rev() {
        match a.cmp(&b) {
            Ordering::Equal => {}
            ord => return ord,
        }
    }
    Ordering::Equal
}

fn add_limbs(lhs: &[u64], rhs: &[u64], out: &mut [u64]) -> bool {
    let mut carry = 0u64;
    for ((slot, &a), &b) in out.iter_mut().zip(lhs.iter()).zip(rhs.iter()) {
        let (sum1, c1) = a.overflowing_add(b);
        let (sum2, c2) = sum1.overflowing_add(carry);
        *slot = sum2;
        carry = u64::from(c1) + u64::from(c2);
    }
    carry != 0
}

fn sub_limbs_wrap(lhs: &[u64], rhs: &[u64], out: &mut [u64]) {
    let mut borrow = 0u64;
    for ((slot, &a), &b) in out.iter_mut().zip(lhs.iter()).zip(rhs.iter()) {
        let (diff1, b1) = a.overflowing_sub(b);
        let (diff2, b2) = diff1.overflowing_sub(borrow);
        *slot = diff2;
        borrow = u64::from(b1) + u64::from(b2);
    }
}

fn bit_len_limbs(limbs: &[u64]) -> usize {
    for (idx, &limb) in limbs.iter().enumerate().rev() {
        if limb != 0 {
            return (idx + 1) * 64 - usize::try_from(limb.leading_zeros()).unwrap_or(0);
        }
    }
    0
}

fn bit_at(limbs: &[u64], idx: usize) -> u64 {
    limbs
        .get(idx / 64)
        .map_or(0, |&limb| (limb >> (idx % 64)) & 1)
}

fn set_bit_at(limbs: &mut [u64], idx: usize) {
    if let Some(limb) = limbs.get_mut(idx / 64) {
        *limb |= 1u64 << (idx % 64);
    }
}

fn shr_one_limbs(limbs: &mut [u64]) {
    let mut carry = 0u64;
    for limb in limbs.iter_mut().rev() {
        let next = *limb << 63;
        *limb = (*limb >> 1) | carry;
        carry = next;
    }
}

fn shl_one_bit_limbs(limbs: &mut [u64], bit: u64) -> bool {
    let mut carry = bit & 1;
    for limb in limbs.iter_mut() {
        let next = *limb >> 63;
        *limb = (*limb << 1) | carry;
        carry = next;
    }
    carry != 0
}

impl U256 {
    const ZERO: Self = Self([0; 4]);

    fn is_zero(self) -> bool {
        self.0 == [0; 4]
    }

    fn from_u128(value: u128) -> Self {
        Self([low_u64(value), low_u64(value >> 64), 0, 0])
    }

    fn to_u128(self) -> Option<u128> {
        let [low, high, p2, p3] = self.0;
        (p2 == 0 && p3 == 0).then(|| u128::from(low) | (u128::from(high) << 64))
    }

    fn add_checked(self, other: Self) -> Option<Self> {
        let mut out = [0u64; 4];
        (!add_limbs(&self.0, &other.0, &mut out)).then_some(Self(out))
    }

    /// `(self - other) mod 2^256`.
    fn sub_wrap(self, other: Self) -> Self {
        let mut out = [0u64; 4];
        sub_limbs_wrap(&self.0, &other.0, &mut out);
        Self(out)
    }

    fn add_one_checked(self) -> Option<Self> {
        self.add_checked(Self([1, 0, 0, 0]))
    }

    pub(super) fn mul_wide(self, other: Self) -> U512 {
        let mut out = [0u64; 8];
        for (i, &a) in self.0.iter().enumerate() {
            let mut carry = 0u128;
            for (j, &b) in other.0.iter().enumerate() {
                if let Some(slot) = out.get_mut(i + j) {
                    let prod = u128::from(a) * u128::from(b) + u128::from(*slot) + carry;
                    *slot = low_u64(prod);
                    carry = prod >> 64;
                }
            }
            if let Some(slot) = out.get_mut(i + 4) {
                *slot = low_u64(carry);
            }
        }
        U512(out)
    }

    fn bit_len(self) -> usize {
        bit_len_limbs(&self.0)
    }

    fn shr_bits(mut self, shift: usize) -> Self {
        for _ in 0..shift {
            shr_one_limbs(&mut self.0);
        }
        self
    }

    fn rem_u128(self, modulus: u128) -> u128 {
        let mut rem = Self::ZERO;
        let mod_w = Self::from_u128(modulus);
        for idx in (0..self.bit_len()).rev() {
            let overflow = shl_one_bit_limbs(&mut rem.0, bit_at(&self.0, idx));
            if overflow || cmp_limbs(&rem.0, &mod_w.0) != Ordering::Less {
                rem = rem.sub_wrap(mod_w);
            }
        }
        rem.to_u128().unwrap_or(0)
    }
}

impl U512 {
    fn to_u256(self) -> Option<U256> {
        let [a, b, c, d, p4, p5, p6, p7] = self.0;
        (p4 == 0 && p5 == 0 && p6 == 0 && p7 == 0).then_some(U256([a, b, c, d]))
    }

    pub(super) fn add_checked(self, other: Self) -> Option<Self> {
        let mut out = [0u64; 8];
        (!add_limbs(&self.0, &other.0, &mut out)).then_some(Self(out))
    }

    fn sub_ge(self, other: Self) -> Self {
        let mut out = [0u64; 8];
        sub_limbs_wrap(&self.0, &other.0, &mut out);
        Self(out)
    }

    fn bit_len(self) -> usize {
        bit_len_limbs(&self.0)
    }

    fn shr_one(mut self) -> Self {
        shr_one_limbs(&mut self.0);
        self
    }

    fn set_bit(bit_idx: usize) -> Self {
        let mut out = [0u64; 8];
        set_bit_at(&mut out, bit_idx);
        Self(out)
    }

    /// Divides `self` by nonzero `divisor`, rounding a half upward.
    pub(super) fn div_round_u256(self, divisor: U256) -> Option<U256> {
        let mut q = Self([0; 8]);
        let mut rem = U256::ZERO;
        for idx in (0..self.bit_len()).rev() {
            let overflow = shl_one_bit_limbs(&mut rem.0, bit_at(&self.0, idx));
            if overflow || cmp_limbs(&rem.0, &divisor.0) != Ordering::Less {
                // When `overflow` is set, `(2^256 + rem) - divisor` equals `rem - divisor`
                // modulo `2^256` because `rem < divisor` prior to shifting.
                rem = rem.sub_wrap(divisor);
                set_bit_at(&mut q.0, idx);
            }
        }
        let mut quotient = q.to_u256()?;
        if cmp_limbs(&rem.0, &divisor.sub_wrap(rem).0) != Ordering::Less {
            quotient = quotient.add_one_checked()?;
        }
        Some(quotient)
    }

    /// Floor square root `⌊√self⌋`, which always fits in [`U256`].
    pub(super) fn isqrt(self) -> U256 {
        let len = self.bit_len();
        if len == 0 {
            return U256::ZERO;
        }
        let mut n = self;
        let mut res = Self([0; 8]);
        let mut bit = Self::set_bit((len - 1) & !1);
        while bit.0 != [0; 8] {
            let trial = res.add_checked(bit).unwrap_or(res);
            if cmp_limbs(&n.0, &trial.0) == Ordering::Less {
                res = res.shr_one();
            } else {
                n = n.sub_ge(trial);
                res = res.shr_one().add_checked(bit).unwrap_or(res);
            }
            bit = bit.shr_one().shr_one();
        }
        res.to_u256().unwrap_or(U256::ZERO)
    }
}

/// A signed 256-bit integer (sign-magnitude, with zero always carrying `neg = false`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wide {
    neg: bool,
    mag: U256,
}

impl Wide {
    pub(crate) const ZERO: Self = Self {
        neg: false,
        mag: U256::ZERO,
    };

    fn from_parts(neg: bool, mag: U256) -> Self {
        Self {
            neg: neg && !mag.is_zero(),
            mag,
        }
    }

    pub(crate) fn from_i128(value: i128) -> Self {
        Self::from_parts(value < 0, U256::from_u128(value.unsigned_abs()))
    }

    pub(crate) fn is_zero(self) -> bool {
        self.mag.is_zero()
    }

    pub(crate) fn is_positive(self) -> bool {
        !self.neg && !self.mag.is_zero()
    }

    pub(crate) fn abs(self) -> Self {
        Self {
            neg: false,
            mag: self.mag,
        }
    }

    pub(crate) fn neg(self) -> Self {
        Self::from_parts(!self.neg, self.mag)
    }

    pub(crate) fn to_i128(self) -> Option<i128> {
        let mag = self.mag.to_u128()?;
        if self.neg {
            i128::try_from(mag)
                .ok()
                .map(i128::wrapping_neg)
                .or_else(|| (mag == i128::MIN.unsigned_abs()).then_some(i128::MIN))
        } else {
            i128::try_from(mag).ok()
        }
    }

    /// Converts to `i128` when within [`fixed::LIMIT`].
    pub(crate) fn to_limited(self) -> Option<i128> {
        self.to_i128()
            .filter(|value| value.unsigned_abs() <= fixed::LIMIT.unsigned_abs())
    }

    pub(crate) fn add(self, other: Self) -> Option<Self> {
        if self.neg == other.neg {
            let mag = self.mag.add_checked(other.mag)?;
            Some(Self::from_parts(self.neg, mag))
        } else {
            match cmp_limbs(&self.mag.0, &other.mag.0) {
                Ordering::Greater => Some(Self::from_parts(self.neg, self.mag.sub_wrap(other.mag))),
                Ordering::Less => Some(Self::from_parts(other.neg, other.mag.sub_wrap(self.mag))),
                Ordering::Equal => Some(Self::ZERO),
            }
        }
    }

    pub(crate) fn sub(self, other: Self) -> Option<Self> {
        self.add(other.neg())
    }

    /// `self * other / divisor`, rounded half away from 0, or `0` when `divisor` is 0.
    pub(crate) fn mul_div_round(self, other: Self, divisor: Self) -> Option<Self> {
        if divisor.is_zero() || self.is_zero() || other.is_zero() {
            return Some(Self::ZERO);
        }
        if let (Some(a), Some(b), Some(c)) = (self.to_i128(), other.to_i128(), divisor.to_i128())
            && let Some(prod) = a.checked_mul(b)
            && !(prod == i128::MIN && c == -1)
        {
            return Some(Self::from_i128(fixed::rounded(prod, c)));
        }
        let neg = self.neg ^ other.neg ^ divisor.neg;
        let mag = self.mag.mul_wide(other.mag).div_round_u256(divisor.mag)?;
        Some(Self::from_parts(neg, mag))
    }

    /// `⌊√(self * ONE)⌋`, or `None` when `self` is negative.
    pub(crate) fn sqrt_fixed(self) -> Option<Self> {
        if self.neg {
            return None;
        }
        if let Some(x) = self.mag.to_u128()
            && let Some(scaled) = x.checked_mul(fixed::ONE.cast_unsigned())
        {
            return Some(Self::from_i128(fixed::root(scaled)));
        }
        let scaled = self
            .mag
            .mul_wide(U256::from_u128(fixed::ONE.cast_unsigned()));
        Some(Self::from_parts(false, scaled.isqrt()))
    }

    /// `⌊√(x² + y² + z²)⌋`.
    pub(crate) fn modulus(x: Self, y: Self, z: Self) -> Option<Self> {
        if let (Some(a), Some(b), Some(c)) = (x.mag.to_u128(), y.mag.to_u128(), z.mag.to_u128())
            && let (Some(a2), Some(b2), Some(c2)) =
                (a.checked_mul(a), b.checked_mul(b), c.checked_mul(c))
            && let Some(sum) = a2.checked_add(b2).and_then(|s| s.checked_add(c2))
        {
            return Some(Self::from_i128(fixed::root(sum)));
        }
        let sum = x
            .mag
            .mul_wide(x.mag)
            .add_checked(y.mag.mul_wide(y.mag))?
            .add_checked(z.mag.mul_wide(z.mag))?;
        Some(Self::from_parts(false, sum.isqrt()))
    }

    /// Nonnegative remainder modulo positive `modulus`.
    pub(crate) fn rem_euclid_positive(self, modulus: i128) -> i128 {
        if let Some(v) = self.to_i128() {
            return v.rem_euclid(modulus);
        }
        let rem = self.mag.rem_u128(modulus.unsigned_abs()).cast_signed();
        if self.neg && rem != 0 {
            modulus - rem
        } else {
            rem
        }
    }

    /// Scales `(a, b)` down by a shared power of two until both fit in `i128`.
    pub(crate) fn shift_pair_to_i128(a: Self, b: Self) -> [i128; 2] {
        let shift = a.mag.bit_len().max(b.mag.bit_len()).saturating_sub(126);
        let scale = |v: Self| {
            let mag = v.mag.shr_bits(shift).to_u128().unwrap_or(0).cast_signed();
            if v.neg { -mag } else { mag }
        };
        [scale(a), scale(b)]
    }

    pub(crate) fn cmp_signed(self, other: Self) -> Ordering {
        match (self.neg, other.neg) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => cmp_limbs(&self.mag.0, &other.mag.0),
            (true, true) => cmp_limbs(&other.mag.0, &self.mag.0),
        }
    }

    pub(crate) fn max(self, other: Self) -> Self {
        if self.cmp_signed(other) == Ordering::Less {
            other
        } else {
            self
        }
    }

    pub(crate) fn min(self, other: Self) -> Self {
        if self.cmp_signed(other) == Ordering::Greater {
            other
        } else {
            self
        }
    }
}
