use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A 128-bit identifier with .NET Guid comparison semantics.
///
/// .NET compares Guid as four little-endian fields followed by eight bytes.
/// Sorting by raw bytes silently changes hash-chain ordering, so every
/// comparison path must go through `compare_dotnet`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LedgerId(pub [u8; 16]);

impl LedgerId {
    pub const ZERO: Self = Self([0; 16]);

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// .NET `Guid.CompareTo` semantics: `_a` (i32), `_b` (i16), `_c` (i16),
    /// then `_d`..`_k` as unsigned bytes. All stored little-endian.
    pub fn compare_dotnet(&self, other: &Self) -> Ordering {
        let a = i32::from_le_bytes([self.0[0], self.0[1], self.0[2], self.0[3]]);
        let b = i32::from_le_bytes([other.0[0], other.0[1], other.0[2], other.0[3]]);
        if a != b {
            return a.cmp(&b);
        }
        let c = i16::from_le_bytes([self.0[4], self.0[5]]);
        let d = i16::from_le_bytes([other.0[4], other.0[5]]);
        if c != d {
            return c.cmp(&d);
        }
        let e = i16::from_le_bytes([self.0[6], self.0[7]]);
        let f = i16::from_le_bytes([other.0[6], other.0[7]]);
        if e != f {
            return e.cmp(&f);
        }
        self.0[8..].cmp(&other.0[8..])
    }

    pub fn is_zero(&self) -> bool {
        self.0 == [0; 16]
    }
}

impl PartialOrd for LedgerId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LedgerId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.compare_dotnet(other)
    }
}

impl fmt::Display for LedgerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        // .NET Guid.ToString renders the three little-endian fields as
        // integers, then the remaining eight bytes in order.
        let a = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let c = u16::from_le_bytes([b[4], b[5]]);
        let d = u16::from_le_bytes([b[6], b[7]]);
        write!(
            f,
            "{a:08x}-{c:04x}-{d:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

impl LedgerId {
    /// Parse the canonical .NET Guid string into the field layout used by
    /// `compare_dotnet` and the v3 preimage.
    pub fn parse_dotnet_str(raw: &str) -> Result<Self, String> {
        let compact: String = raw
            .chars()
            .filter(|c| !matches!(c, '-' | '{' | '}') && !c.is_whitespace())
            .collect();
        if compact.len() != 32 || !compact.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("not a 32-hex-digit GUID: {raw:?}"));
        }
        let mut bytes = [0u8; 16];
        let a = u32::from_str_radix(&compact[0..8], 16).map_err(|e| e.to_string())?;
        let b = u16::from_str_radix(&compact[8..12], 16).map_err(|e| e.to_string())?;
        let c = u16::from_str_radix(&compact[12..16], 16).map_err(|e| e.to_string())?;
        bytes[0..4].copy_from_slice(&a.to_le_bytes());
        bytes[4..6].copy_from_slice(&b.to_le_bytes());
        bytes[6..8].copy_from_slice(&c.to_le_bytes());
        for (index, byte) in bytes[8..].iter_mut().enumerate() {
            let start = 16 + index * 2;
            *byte =
                u8::from_str_radix(&compact[start..start + 2], 16).map_err(|e| e.to_string())?;
        }
        Ok(Self(bytes))
    }
}

impl Serialize for LedgerId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for LedgerId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse_dotnet_str(&value).map_err(serde::de::Error::custom)
    }
}

impl std::str::FromStr for LedgerId {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse_dotnet_str(value)
    }
}

pub fn dotnet_guid_cmp(left: &LedgerId, right: &LedgerId) -> Ordering {
    left.compare_dotnet(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotnet_guid_compare_is_field_wise_not_lexical() {
        // First field differs: 0x01000000 (little endian 00 00 00 01) vs
        // 0x00000001 (little endian 01 00 00 00). Raw bytes would invert this.
        let a = LedgerId::from_bytes([0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let b = LedgerId::from_bytes([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(a.compare_dotnet(&b), Ordering::Greater);
        assert_eq!(b.compare_dotnet(&a), Ordering::Less);
    }

    #[test]
    fn dotnet_string_round_trips_through_field_layout() {
        let text = "00112233-4455-6677-8899-aabbccddeeff";
        let id: LedgerId = text.parse().expect("canonical GUID");
        assert_eq!(id.0[0..4], [0x33, 0x22, 0x11, 0x00]);
        assert_eq!(id.0[4..6], [0x55, 0x44]);
        assert_eq!(id.0[6..8], [0x77, 0x66]);
        assert_eq!(id.to_string(), text);
    }
}
