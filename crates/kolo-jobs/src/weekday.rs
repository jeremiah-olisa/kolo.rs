//! Day-of-week values used by weekly schedules.

/// Day of week in the standard cron numbering, where Sunday is `0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Weekday {
    Sunday = 0,
    Monday = 1,
    Tuesday = 2,
    Wednesday = 3,
    Thursday = 4,
    Friday = 5,
    Saturday = 6,
}

impl Weekday {
    /// The cron field value for this day.
    pub fn number(self) -> u8 {
        self as u8
    }
}
