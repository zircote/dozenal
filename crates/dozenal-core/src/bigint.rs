//! Arbitrary-precision unsigned integers and exact rational numbers.
//!
//! All base conversions and arithmetic in `dozenal-core` operate on exact [`Rational`] values
//! rather than IEEE 754 floating-point approximations, ensuring lossless handling of terminating
//! and repeating fractions across base 10 and base 12.

use std::cmp::Ordering;

use crate::error::DozenalError;

/// Maximum exponent accepted by [`BigUint::pow_u32`] and [`Rational::pow_i32`] to prevent
/// excessive memory allocation on untrusted input.
pub const MAX_EXPONENT: u32 = 2_048;

/// Maximum bit length permitted for intermediate and output [`BigUint`] values in
/// checked arithmetic operations, preventing exponential memory and CPU amplification.
pub const MAX_BIT_LEN: usize = 8_192;

#[allow(clippy::cast_possible_truncation)]
const fn lo32(value: u64) -> u32 {
    value as u32
}

#[allow(clippy::cast_possible_truncation)]
const fn lo32_128(value: u128) -> u32 {
    value as u32
}

/// Arbitrary-precision non-negative integer stored as little-endian base-`2^32` limbs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct BigUint {
    limbs: Vec<u32>,
}

impl BigUint {
    /// Zero (`0`).
    pub const fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    /// One (`1`).
    pub fn one() -> Self {
        Self { limbs: vec![1] }
    }

    /// Constructs from a `u64`.
    pub fn from_u64(value: u64) -> Self {
        let low = lo32(value);
        let high = lo32(value >> 32);
        if high != 0 {
            Self {
                limbs: vec![low, high],
            }
        } else if low != 0 {
            Self { limbs: vec![low] }
        } else {
            Self::zero()
        }
    }

    /// Constructs from a `u128`.
    pub fn from_u128(mut value: u128) -> Self {
        let mut limbs = Vec::new();
        while value > 0 {
            limbs.push(lo32_128(value));
            value >>= 32;
        }
        Self { limbs }
    }

    /// Returns `true` if the value is zero.
    pub const fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    /// Returns `true` if the value is one.
    pub fn is_one(&self) -> bool {
        self.limbs.as_slice() == [1]
    }

    /// Returns `true` if the value is even.
    pub fn is_even(&self) -> bool {
        self.limbs.first().is_none_or(|limb| limb & 1 == 0)
    }

    /// Converts to `u64` if it fits.
    pub fn to_u64(&self) -> Option<u64> {
        match self.limbs.as_slice() {
            [] => Some(0),
            [low] => Some(u64::from(*low)),
            [low, high] => Some(u64::from(*low) | (u64::from(*high) << 32)),
            _ => None,
        }
    }

    /// Converts to `u128` if it fits.
    pub fn to_u128(&self) -> Option<u128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let mut acc = 0_u128;
        for (idx, limb) in self.limbs.iter().enumerate() {
            acc |= u128::from(*limb) << (idx * 32);
        }
        Some(acc)
    }

    /// Number of significant bits (`0` for zero).
    pub fn bit_len(&self) -> usize {
        let Some(&top) = self.limbs.last() else {
            return 0;
        };
        (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize)
    }

    fn normalize(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn get_bit(&self, bit_index: usize) -> bool {
        let limb_idx = bit_index / 32;
        let offset = bit_index % 32;
        self.limbs
            .get(limb_idx)
            .is_some_and(|limb| ((limb >> offset) & 1) == 1)
    }

    fn set_bit(&mut self, bit_index: usize) {
        let limb_idx = bit_index / 32;
        let offset = bit_index % 32;
        if limb_idx >= self.limbs.len() {
            self.limbs.resize(limb_idx + 1, 0);
        }
        if let Some(limb) = self.limbs.get_mut(limb_idx) {
            *limb |= 1_u32 << offset;
        }
    }

    fn shl_one_with_lsb(&mut self, lsb: bool) {
        let mut carry = u32::from(lsb);
        for limb in &mut self.limbs {
            let next_carry = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 {
            self.limbs.push(carry);
        }
    }

    /// Adds a small `u32` in place.
    pub fn add_u32_assign(&mut self, value: u32) {
        let mut carry = u64::from(value);
        for limb in &mut self.limbs {
            let sum = u64::from(*limb) + carry;
            *limb = lo32(sum);
            carry = sum >> 32;
            if carry == 0 {
                return;
            }
        }
        if carry != 0 {
            self.limbs.push(lo32(carry));
        }
    }

    /// Multiplies by a `u32` in place.
    pub fn mul_u32_assign(&mut self, factor: u32) {
        if factor == 0 || self.is_zero() {
            self.limbs.clear();
            return;
        }
        if factor == 1 {
            return;
        }
        let mut carry = 0_u64;
        let factor64 = u64::from(factor);
        for limb in &mut self.limbs {
            let prod = u64::from(*limb) * factor64 + carry;
            *limb = lo32(prod);
            carry = prod >> 32;
        }
        if carry != 0 {
            self.limbs.push(lo32(carry));
        }
    }

    /// Divides by a non-zero `u32`, returning `(quotient, remainder)`.
    pub fn div_rem_u32(&self, divisor: u32) -> Result<(Self, u32), DozenalError> {
        if divisor == 0 {
            return Err(DozenalError::DivisionByZero);
        }
        let div64 = u64::from(divisor);
        let mut quotient = vec![0_u32; self.limbs.len()];
        let mut rem = 0_u64;
        for (limb, slot) in self.limbs.iter().rev().zip(quotient.iter_mut().rev()) {
            let cur = (rem << 32) | u64::from(*limb);
            *slot = lo32(cur / div64);
            rem = cur % div64;
        }
        let mut out = Self { limbs: quotient };
        out.normalize();
        Ok((out, lo32(rem)))
    }

    /// Adds two `BigUint` values.
    #[must_use]
    pub fn add(&self, rhs: &Self) -> Self {
        let len = self.limbs.len().max(rhs.limbs.len());
        let mut out = Vec::with_capacity(len + 1);
        let mut carry = 0_u64;
        for idx in 0..len {
            let left = u64::from(self.limbs.get(idx).copied().unwrap_or(0));
            let right = u64::from(rhs.limbs.get(idx).copied().unwrap_or(0));
            let sum = left + right + carry;
            out.push(lo32(sum));
            carry = sum >> 32;
        }
        if carry != 0 {
            out.push(lo32(carry));
        }
        Self { limbs: out }
    }

    /// Subtracts `rhs` from `self`, returning `None` if `self < rhs`.
    pub fn checked_sub(&self, rhs: &Self) -> Option<Self> {
        if self < rhs {
            return None;
        }
        let mut out = Vec::with_capacity(self.limbs.len());
        let mut borrow = 0_u32;
        for idx in 0..self.limbs.len() {
            let left = self.limbs.get(idx).copied().unwrap_or(0);
            let right = rhs.limbs.get(idx).copied().unwrap_or(0);
            let (diff1, b1) = left.overflowing_sub(right);
            let (diff2, b2) = diff1.overflowing_sub(borrow);
            out.push(diff2);
            borrow = u32::from(b1 || b2);
        }
        let mut res = Self { limbs: out };
        res.normalize();
        Some(res)
    }

    /// Multiplies two `BigUint` values.
    #[must_use]
    pub fn mul(&self, rhs: &Self) -> Self {
        if self.is_zero() || rhs.is_zero() {
            return Self::zero();
        }
        let mut out = vec![0_u32; self.limbs.len() + rhs.limbs.len()];
        for (left_idx, &left_limb) in self.limbs.iter().enumerate() {
            mul_add_row(&mut out[left_idx..], left_limb, &rhs.limbs);
        }
        let mut res = Self { limbs: out };
        res.normalize();
        res
    }

    /// Exact Euclidean division returning `(quotient, remainder)`.
    pub fn div_rem(&self, divisor: &Self) -> Result<(Self, Self), DozenalError> {
        if divisor.is_zero() {
            return Err(DozenalError::DivisionByZero);
        }
        if self < divisor {
            return Ok((Self::zero(), self.clone()));
        }
        if divisor.limbs.len() == 1
            && let Some(&small) = divisor.limbs.first()
        {
            let (quot, rem) = self.div_rem_u32(small)?;
            return Ok((quot, Self::from_u64(u64::from(rem))));
        }
        let mut quot = Self::zero();
        let mut rem = Self::zero();
        for bit_index in (0..self.bit_len()).rev() {
            rem.shl_one_with_lsb(self.get_bit(bit_index));
            if let Some(reduced) = rem.checked_sub(divisor) {
                rem = reduced;
                quot.set_bit(bit_index);
            }
        }
        quot.normalize();
        rem.normalize();
        Ok((quot, rem))
    }

    /// Greatest common divisor of `self` and `other`.
    #[must_use]
    pub fn gcd(&self, other: &Self) -> Self {
        let mut left = self.clone();
        let mut right = other.clone();
        while !right.is_zero() {
            let Ok((_, rem)) = left.div_rem(&right) else {
                break;
            };
            left = right;
            right = rem;
        }
        left
    }

    /// Multiplies two `BigUint` values, failing if the result would exceed [`MAX_BIT_LEN`].
    pub fn checked_mul(&self, rhs: &Self) -> Result<Self, DozenalError> {
        if self.is_zero() || rhs.is_zero() {
            return Ok(Self::zero());
        }
        if self.bit_len().saturating_add(rhs.bit_len()) > MAX_BIT_LEN + 1 {
            return Err(DozenalError::LimitExceeded(
                "result exceeds maximum bit length",
            ));
        }
        let product = self.mul(rhs);
        if product.bit_len() > MAX_BIT_LEN {
            return Err(DozenalError::LimitExceeded(
                "result exceeds maximum bit length",
            ));
        }
        Ok(product)
    }

    /// Raises `self` to a bounded `u32` power.
    pub fn pow_u32(&self, mut exponent: u32) -> Result<Self, DozenalError> {
        if exponent > MAX_EXPONENT {
            return Err(DozenalError::LimitExceeded("exponent exceeds maximum"));
        }
        if exponent == 0 {
            return Ok(Self::one());
        }
        if self.is_zero() || self.is_one() {
            return Ok(self.clone());
        }
        let min_bits = self
            .bit_len()
            .saturating_sub(1)
            .saturating_mul(exponent as usize);
        if min_bits >= MAX_BIT_LEN {
            return Err(DozenalError::LimitExceeded(
                "result exceeds maximum bit length",
            ));
        }
        let mut base = self.clone();
        let mut acc = Self::one();
        while exponent > 0 {
            if exponent & 1 == 1 {
                acc = acc.checked_mul(&base)?;
            }
            exponent >>= 1;
            if exponent > 0 {
                base = base.checked_mul(&base)?;
            }
        }
        Ok(acc)
    }

    /// Parses an integer from radix `radix` (`2..=36`) using a caller-supplied digit decoder.
    pub fn from_digits<F>(text: &str, radix: u8, mut decode: F) -> Result<Self, DozenalError>
    where
        F: FnMut(char) -> Option<u8>,
    {
        if text.is_empty() {
            return Err(DozenalError::InvalidNumber {
                radix,
                detail: "missing digits".to_owned(),
            });
        }
        let mut acc = Self::zero();
        for ch in text.chars() {
            let Some(digit) = decode(ch) else {
                return Err(DozenalError::InvalidNumber {
                    radix,
                    detail: format!("unexpected digit '{ch}'"),
                });
            };
            if digit >= radix {
                return Err(DozenalError::InvalidNumber {
                    radix,
                    detail: format!("digit '{ch}' is out of range for base {radix}"),
                });
            }
            acc.mul_u32_assign(u32::from(radix));
            acc.add_u32_assign(u32::from(digit));
        }
        Ok(acc)
    }

    /// Formats the integer in `radix` (`>= 2`) using a caller-supplied digit encoder.
    ///
    /// Returns an empty string if `radix < 2`.
    pub fn to_radix_string<F>(&self, radix: u8, mut encode: F) -> String
    where
        F: FnMut(u8) -> char,
    {
        if radix < 2 {
            return String::new();
        }
        if self.is_zero() {
            return encode(0).to_string();
        }
        let mut cur = self.clone();
        let mut chars = Vec::new();
        while !cur.is_zero() {
            let Ok((next, rem)) = cur.div_rem_u32(u32::from(radix)) else {
                break;
            };
            chars.push(encode(u8::try_from(rem).unwrap_or(0)));
            cur = next;
        }
        chars.into_iter().rev().collect()
    }

    /// Formats in standard decimal (`0`–`9`).
    pub fn to_decimal_string(&self) -> String {
        self.to_radix_string(10, |digit| (b'0' + digit) as char)
    }
}

impl Ord for BigUint {
    fn cmp(&self, other: &Self) -> Ordering {
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }
}

impl PartialOrd for BigUint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Exact signed rational number in lowest terms (`num / den`, `den > 0`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rational {
    neg: bool,
    num: BigUint,
    den: BigUint,
}

impl Default for Rational {
    fn default() -> Self {
        Self::zero()
    }
}

impl Rational {
    /// Zero (`0/1`).
    pub fn zero() -> Self {
        Self {
            neg: false,
            num: BigUint::zero(),
            den: BigUint::one(),
        }
    }

    /// One (`1/1`).
    pub fn one() -> Self {
        Self {
            neg: false,
            num: BigUint::one(),
            den: BigUint::one(),
        }
    }

    /// Constructs a reduced rational `(-1)^neg * num / den`.
    pub fn new(neg: bool, num: &BigUint, den: &BigUint) -> Result<Self, DozenalError> {
        if den.is_zero() {
            return Err(DozenalError::DivisionByZero);
        }
        if num.is_zero() {
            return Ok(Self::zero());
        }
        let factor = num.gcd(den);
        let (reduced_num, _) = num.div_rem(&factor)?;
        let (reduced_den, _) = den.div_rem(&factor)?;
        Ok(Self {
            neg,
            num: reduced_num,
            den: reduced_den,
        })
    }

    /// Constructs from a signed `i128`.
    pub fn from_i128(value: i128) -> Self {
        let neg = value < 0;
        let mag = value.unsigned_abs();
        if mag == 0 {
            Self::zero()
        } else {
            Self {
                neg,
                num: BigUint::from_u128(mag),
                den: BigUint::one(),
            }
        }
    }

    /// Constructs from an exact signed ratio `num / den`.
    pub fn from_ratio(num: i128, den: i128) -> Result<Self, DozenalError> {
        if den == 0 {
            return Err(DozenalError::DivisionByZero);
        }
        let neg = (num < 0) ^ (den < 0);
        Self::new(
            neg,
            &BigUint::from_u128(num.unsigned_abs()),
            &BigUint::from_u128(den.unsigned_abs()),
        )
    }

    /// Returns `true` if negative.
    pub const fn is_negative(&self) -> bool {
        self.neg
    }

    /// Returns `true` if zero.
    pub const fn is_zero(&self) -> bool {
        self.num.is_zero()
    }

    /// Returns `true` if denominator is one.
    pub fn is_integer(&self) -> bool {
        self.den.is_one()
    }

    /// Unsigned numerator in lowest terms.
    pub const fn numer(&self) -> &BigUint {
        &self.num
    }

    /// Positive denominator in lowest terms.
    pub const fn denom(&self) -> &BigUint {
        &self.den
    }

    /// Returns the negation `-self`.
    #[must_use]
    pub fn negate(&self) -> Self {
        if self.is_zero() {
            Self::zero()
        } else {
            Self {
                neg: !self.neg,
                num: self.num.clone(),
                den: self.den.clone(),
            }
        }
    }

    /// Adds two exact rationals.
    pub fn add(&self, rhs: &Self) -> Result<Self, DozenalError> {
        let left_scaled = self.num.checked_mul(&rhs.den)?;
        let right_scaled = rhs.num.checked_mul(&self.den)?;
        let common_den = self.den.checked_mul(&rhs.den)?;
        if self.neg == rhs.neg {
            return Self::new(self.neg, &left_scaled.add(&right_scaled), &common_den);
        }
        match left_scaled.cmp(&right_scaled) {
            Ordering::Equal => Ok(Self::zero()),
            Ordering::Greater => {
                let diff = left_scaled
                    .checked_sub(&right_scaled)
                    .unwrap_or_else(BigUint::zero);
                Self::new(self.neg, &diff, &common_den)
            },
            Ordering::Less => {
                let diff = right_scaled
                    .checked_sub(&left_scaled)
                    .unwrap_or_else(BigUint::zero);
                Self::new(rhs.neg, &diff, &common_den)
            },
        }
    }

    /// Subtracts `rhs` from `self`.
    pub fn sub(&self, rhs: &Self) -> Result<Self, DozenalError> {
        self.add(&rhs.negate())
    }

    /// Multiplies two exact rationals.
    pub fn mul(&self, rhs: &Self) -> Result<Self, DozenalError> {
        let num = self.num.checked_mul(&rhs.num)?;
        let den = self.den.checked_mul(&rhs.den)?;
        Self::new(self.neg ^ rhs.neg, &num, &den)
    }

    /// Divides `self` by `rhs`.
    pub fn div(&self, rhs: &Self) -> Result<Self, DozenalError> {
        if rhs.is_zero() {
            return Err(DozenalError::DivisionByZero);
        }
        let num = self.num.checked_mul(&rhs.den)?;
        let den = self.den.checked_mul(&rhs.num)?;
        Self::new(self.neg ^ rhs.neg, &num, &den)
    }

    /// Raises `self` to a bounded signed integer exponent.
    pub fn pow_i32(&self, exponent: i32) -> Result<Self, DozenalError> {
        if exponent == 0 {
            return Ok(Self::one());
        }
        if self.is_zero() {
            return if exponent < 0 {
                Err(DozenalError::DivisionByZero)
            } else {
                Ok(Self::zero())
            };
        }
        let mag = exponent.unsigned_abs();
        if mag > MAX_EXPONENT {
            return Err(DozenalError::LimitExceeded("exponent exceeds maximum"));
        }
        let num_pow = self.num.pow_u32(mag)?;
        let den_pow = self.den.pow_u32(mag)?;
        let neg = self.neg && (mag & 1 == 1);
        // `self.num` and `self.den` are already coprime, so their powers remain coprime.
        if exponent > 0 {
            Ok(Self {
                neg,
                num: num_pow,
                den: den_pow,
            })
        } else {
            Ok(Self {
                neg,
                num: den_pow,
                den: num_pow,
            })
        }
    }

    /// Converts to an approximate `f64` for interoperability when needed.
    #[allow(clippy::cast_precision_loss)]
    pub fn to_f64_approx(&self) -> f64 {
        if self.is_zero() {
            return 0.0;
        }
        let num_shift = self.num.bit_len().saturating_sub(64);
        let den_shift = self.den.bit_len().saturating_sub(64);
        let num_scaled = shift_right_to_f64(&self.num, num_shift);
        let den_scaled = shift_right_to_f64(&self.den, den_shift);
        let ratio = num_scaled / den_scaled;
        let exp_diff = i64::try_from(num_shift)
            .unwrap_or(i64::MAX)
            .saturating_sub(i64::try_from(den_shift).unwrap_or(i64::MAX));
        let mag = if exp_diff > 1_100 {
            f64::INFINITY
        } else if exp_diff < -1_150 {
            0.0
        } else {
            let exp_i32 = i32::try_from(exp_diff).unwrap_or(0);
            let half = exp_i32 / 2;
            (ratio * 2.0_f64.powi(half)) * 2.0_f64.powi(exp_i32 - half)
        };
        if self.neg { -mag } else { mag }
    }
}

fn mul_add_row(dest: &mut [u32], left_limb: u32, rhs_limbs: &[u32]) {
    let mut carry = 0_u64;
    let left64 = u64::from(left_limb);
    for (slot, &right_limb) in dest.iter_mut().zip(rhs_limbs.iter()) {
        let prod = left64 * u64::from(right_limb) + u64::from(*slot) + carry;
        *slot = lo32(prod);
        carry = prod >> 32;
    }
    if let Some(cell) = dest.get_mut(rhs_limbs.len()) {
        *cell = lo32(carry);
    }
}

#[allow(clippy::cast_precision_loss)]
fn shift_right_to_f64(value: &BigUint, shift: usize) -> f64 {
    let total_bits = value.bit_len();
    if total_bits <= shift {
        return 0.0;
    }
    let mut acc = 0.0_f64;
    let start = shift;
    for bit in (start..total_bits).rev() {
        acc = acc.mul_add(2.0, if value.get_bit(bit) { 1.0 } else { 0.0 });
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biguint_arithmetic_and_gcd() {
        let left = BigUint::from_u64(1_000_000_000_000);
        let right = BigUint::from_u64(250_000_000_000);
        assert_eq!(left.gcd(&right).to_u64(), Some(250_000_000_000));
        let (quot, rem) = left.div_rem(&right).unwrap();
        assert_eq!(quot.to_u64(), Some(4));
        assert!(rem.is_zero());
        assert_eq!(
            left.mul(&BigUint::from_u64(12)).to_decimal_string(),
            "12000000000000"
        );
    }

    #[test]
    fn rational_exact_ops() {
        let third = Rational::from_ratio(1, 3).unwrap();
        let sixth = Rational::from_ratio(1, 6).unwrap();
        let half = third.add(&sixth).unwrap();
        assert_eq!(half, Rational::from_ratio(1, 2).unwrap());
        assert_eq!(half.pow_i32(-2).unwrap(), Rational::from_i128(4));
        assert!(Rational::from_ratio(1, 0).is_err());
    }
}
