use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::KoloError;

/// Fixed-point money. Never `f64`, never a JSON number.
///
/// `units` is the value scaled by `10^scale`. Storage scale defaults to 8:
/// C# 0.3.1 stores `numeric(20,8)` and v3 uses `decimal` F8, so formatted
/// values carry eight fractional digits. `round_to` stays explicit so call
/// sites choose when to rescale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Money {
    units: i128,
    scale: u8,
}

impl Money {
    pub const DEFAULT_SCALE: u8 = 8;

    /// C# 0.3.1 stores `numeric(20,8)` and v3 uses `decimal` F8, so values are
    /// capped at 20 total digits: 12 integral and 8 fractional.
    pub const MAX_TOTAL_DIGITS: u8 = 20;

    pub const fn from_units(units: i128, scale: u8) -> Self {
        Self { units, scale }
    }

    pub fn parse(value: &str) -> Result<Self, KoloError> {
        value.parse()
    }

    pub const fn units(&self) -> i128 {
        self.units
    }

    pub const fn scale(&self) -> u8 {
        self.scale
    }

    pub fn is_zero(&self) -> bool {
        self.units == 0
    }

    pub fn checked_add(self, other: Self) -> Result<Self, KoloError> {
        let (a, b) = align(self, other)?;
        let units = a
            .units
            .checked_add(b.units)
            .ok_or_else(|| KoloError::Validation("money overflow".into()))?;
        Ok(Self {
            units,
            scale: a.scale,
        })
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, KoloError> {
        let (a, b) = align(self, other)?;
        let units = a
            .units
            .checked_sub(b.units)
            .ok_or_else(|| KoloError::Validation("money overflow".into()))?;
        Ok(Self {
            units,
            scale: a.scale,
        })
    }

    pub fn negate(self) -> Result<Self, KoloError> {
        Ok(Self {
            units: self
                .units
                .checked_neg()
                .ok_or_else(|| KoloError::Validation("money overflow".into()))?,
            scale: self.scale,
        })
    }

    /// Quantise with banker's rounding (round half to even), matching
    /// `Math.Round(value, digits, MidpointRounding.ToEven)`.
    pub fn round_to(self, target_scale: u8) -> Result<Self, KoloError> {
        if target_scale >= self.scale {
            let factor = pow10((target_scale - self.scale) as u32)?;
            return Ok(Self {
                units: self
                    .units
                    .checked_mul(factor)
                    .ok_or_else(|| KoloError::Validation("money overflow".into()))?,
                scale: target_scale,
            });
        }
        let factor = pow10((self.scale - target_scale) as u32)?;
        let quotient = self.units / factor;
        let remainder = self.units % factor;
        let half = factor / 2;
        let abs_rem = remainder.abs();
        let rounded = if abs_rem > half || (abs_rem == half && quotient % 2 != 0) {
            if self.units < 0 {
                quotient - 1
            } else {
                quotient + 1
            }
        } else {
            quotient
        };
        Ok(Self {
            units: rounded,
            scale: target_scale,
        })
    }

    pub fn to_plain_string(&self) -> String {
        let negative = self.units < 0;
        let abs = self.units.unsigned_abs();
        let digits = abs.to_string();
        let scale = self.scale as usize;
        let body = if scale == 0 {
            digits
        } else if digits.len() <= scale {
            format!("0.{}{}", "0".repeat(scale - digits.len()), digits)
        } else {
            let split = digits.len() - scale;
            format!("{}.{}", &digits[..split], &digits[split..])
        };
        if negative {
            format!("-{body}")
        } else {
            body
        }
    }

    /// Render with exactly eight fractional digits, quantised to the shared
    /// storage scale.
    ///
    /// C# `decimal.ToString("F8")` rounds **half away from zero**, unlike
    /// `decimal.Round(..., ToEven)` used for arithmetic. The hash preimage
    /// depends on the formatting rule, so this method is deliberately separate
    /// from [`Money::round_to`].
    pub fn format_f8(&self) -> String {
        let target = Self::DEFAULT_SCALE;
        let units = if self.scale > target {
            let factor = pow10((self.scale - target) as u32).unwrap_or(1);
            let quotient = self.units / factor;
            let remainder = self.units % factor;
            if remainder.unsigned_abs() * 2 >= factor.unsigned_abs() {
                if self.units < 0 {
                    quotient - 1
                } else {
                    quotient + 1
                }
            } else {
                quotient
            }
        } else {
            self.units
                .checked_mul(pow10((target - self.scale) as u32).unwrap_or(1))
                .unwrap_or(self.units)
        };

        let negative = units < 0;
        let digits = units.unsigned_abs().to_string();
        let scale = target as usize;
        let body = if digits.len() <= scale {
            format!("0.{}{}", "0".repeat(scale - digits.len()), digits)
        } else {
            let split = digits.len() - scale;
            format!("{}.{}", &digits[..split], &digits[split..])
        };
        if negative {
            format!("-{body}")
        } else {
            body
        }
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_plain_string())
    }
}

impl FromStr for Money {
    type Err = KoloError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.is_empty() {
            return Err(KoloError::Validation("money must not be empty".into()));
        }
        let (negative, body) = match value.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, value),
        };
        let (whole, frac) = match body.split_once('.') {
            Some((w, f)) => (w, f),
            None => (body, ""),
        };
        if whole.is_empty() || !whole.chars().all(|c| c.is_ascii_digit()) {
            return Err(KoloError::Validation(format!("invalid money: {value}")));
        }
        if !frac.chars().all(|c| c.is_ascii_digit()) {
            return Err(KoloError::Validation(format!("invalid money: {value}")));
        }
        if frac.len() > 18 {
            return Err(KoloError::Validation("money scale must be <= 18".into()));
        }
        let scale = frac.len() as u8;
        let joined = format!("{whole}{frac}");
        let magnitude: i128 = joined
            .parse()
            .map_err(|_| KoloError::Validation(format!("money out of range: {value}")))?;
        Ok(Self {
            units: if negative { -magnitude } else { magnitude },
            scale,
        })
    }
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_plain_string())
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}

fn align(left: Money, right: Money) -> Result<(Money, Money), KoloError> {
    let scale = left.scale.max(right.scale);
    Ok((left.round_to(scale)?, right.round_to(scale)?))
}

fn pow10(exponent: u32) -> Result<i128, KoloError> {
    let mut out: i128 = 1;
    for _ in 0..exponent {
        out = out
            .checked_mul(10)
            .ok_or_else(|| KoloError::Validation("money scale overflow".into()))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
