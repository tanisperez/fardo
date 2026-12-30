//! How hard a new archive is compressed.

/// The five steps of the compression, from the fastest to the smallest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// As fast as the format can.
    Fastest,
    /// Fast.
    Fast,
    /// What each format uses when nobody says anything.
    #[default]
    Normal,
    /// Smaller, and slower.
    High,
    /// As small as the format can.
    Maximum,
}

impl Level {
    /// Every level, from the fastest to the smallest.
    pub const ALL: [Level; 5] = [
        Level::Fastest,
        Level::Fast,
        Level::Normal,
        Level::High,
        Level::Maximum,
    ];

    /// Its place in [`Level::ALL`], for a slider.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The level of a place of a slider; past the end, the last one.
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Level::Maximum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_level_has_its_place() {
        for (index, level) in Level::ALL.into_iter().enumerate() {
            assert_eq!(level.index(), index);
            assert_eq!(Level::from_index(index), level);
        }
        assert_eq!(Level::from_index(99), Level::Maximum);
        assert_eq!(Level::default(), Level::Normal);
    }
}
