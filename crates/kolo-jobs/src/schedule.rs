//! A job schedule: boot-only or a typed cron expression.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Cron;

/// Text form of the one-shot boot schedule.
const BOOT_SCHEDULE: &str = "@boot";

/// When a recurring definition runs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Schedule {
    /// Run once when the process starts.
    Boot,
    /// Run on a five-field cron expression.
    Cron(Cron),
}

impl Schedule {
    pub fn at_boot() -> Self {
        Self::Boot
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Boot => BOOT_SCHEDULE,
            Self::Cron(cron) => cron.as_str(),
        }
    }
}

impl fmt::Display for Schedule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for Schedule {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Schedule {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        if raw == BOOT_SCHEDULE {
            return Ok(Self::Boot);
        }
        Cron::parse(&raw)
            .map(Self::Cron)
            .map_err(serde::de::Error::custom)
    }
}
