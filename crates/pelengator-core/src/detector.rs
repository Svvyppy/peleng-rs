#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectorConfig {
    pub threshold: i16,
    pub min: i16,
    pub max: i16,
}

#[derive(Debug)]
struct ValidSignalRange {
    min: i16,
    max: i16,
}

impl ValidSignalRange {
    fn new(min: i16, max: i16) -> Option<Self> {
        (min < max).then_some(Self { min, max })
    }

    fn contains(&self, sample: i16) -> bool {
        (self.min..=self.max).contains(&sample)
    }

    fn allows_threshold(&self, threshold: i16) -> bool {
        (self.min..self.max).contains(&threshold)
    }
}

#[derive(Debug)]
pub struct Detector {
    threshold: i16,
    range: ValidSignalRange,
}

impl Detector {
    /// Requires min <= threshold < max.
    pub fn new(config: DetectorConfig) -> Option<Self> {
        let DetectorConfig {
            threshold,
            min,
            max,
        } = config;
        let range = ValidSignalRange::new(min, max)?;
        if !range.allows_threshold(threshold) {
            return None;
        }

        Some(Self { threshold, range })
    }

    pub fn is_above_threshold(&self, sample: i16) -> bool {
        self.range.contains(sample) && sample > self.threshold
    }

    pub fn threshold(&self) -> i16 {
        self.threshold
    }

    #[must_use]
    pub fn set_threshold(&mut self, threshold: i16) -> bool {
        if !self.range.allows_threshold(threshold) {
            return false;
        }

        self.threshold = threshold;
        true
    }

    #[must_use]
    pub fn set_range(&mut self, min: i16, max: i16) -> bool {
        let Some(range) = ValidSignalRange::new(min, max) else {
            return false;
        };

        if !range.allows_threshold(self.threshold) {
            return false;
        }

        self.range = range;
        true
    }

    pub fn range(&self) -> (i16, i16) {
        (self.range.min, self.range.max)
    }
}

#[cfg(test)]
mod tests {
    use super::{Detector, DetectorConfig, ValidSignalRange};

    fn config(threshold: i16, min: i16, max: i16) -> DetectorConfig {
        DetectorConfig {
            threshold,
            min,
            max,
        }
    }

    #[test]
    fn rejects_reversed_and_equal_bounds() {
        assert!(ValidSignalRange::new(200, -1).is_none());
        assert!(ValidSignalRange::new(2, 2).is_none());
        assert!(Detector::new(config(-1, -1, -1)).is_none());
        assert!(Detector::new(config(0, 200, -1)).is_none());
    }

    #[test]
    fn range_includes_both_bounds() {
        let range = ValidSignalRange::new(100, 200).unwrap();
        assert!(range.contains(100));
        assert!(range.contains(200));
        assert!(!range.contains(99));
        assert!(!range.contains(201));
    }

    #[test]
    fn checks_threshold_at_construction() {
        assert!(Detector::new(config(99, 100, 200)).is_none());
        assert!(Detector::new(config(100, 100, 200)).is_some());
        assert!(Detector::new(config(200, 100, 200)).is_none());
    }

    #[test]
    fn finds_first_valid_sample_above_threshold() {
        let detector = Detector::new(config(100, 0, 200)).unwrap();
        let envelope = [80, 100, 201, 200, 110];
        let index = envelope
            .iter()
            .position(|&s| detector.is_above_threshold(s));
        assert_eq!(index, Some(3));
    }

    #[test]
    fn returns_none_when_no_sample_matches() {
        let detector = Detector::new(config(120, 0, 200)).unwrap();
        let envelope = [80, 120, 201];
        let index = envelope
            .iter()
            .position(|&s| detector.is_above_threshold(s));
        assert_eq!(index, None);
    }

    #[test]
    fn applies_valid_updates() {
        let mut detector = Detector::new(config(120, 0, 200)).unwrap();
        assert!(!detector.is_above_threshold(100));
        assert!(detector.set_threshold(80));
        assert_eq!(detector.threshold(), 80);
        assert!(detector.is_above_threshold(100));
        assert!(detector.set_range(50, 100));
        assert_eq!(detector.range(), (50, 100));
        assert!(detector.is_above_threshold(100));
        assert!(!detector.is_above_threshold(101));
    }

    #[test]
    fn rejected_updates_preserve_configuration() {
        let mut detector = Detector::new(config(120, 0, 200)).unwrap();
        assert!(!detector.set_threshold(200));
        assert!(!detector.set_threshold(-1));
        assert!(!detector.set_range(0, 100));
        assert!(!detector.set_range(150, 200));
        assert!(!detector.set_range(200, 0));
        assert_eq!(detector.threshold(), 120);
        assert_eq!(detector.range(), (0, 200));
        assert!(detector.is_above_threshold(150));
    }

    #[test]
    fn accepts_smallest_possible_range() {
        let detector = Detector::new(config(-1, -1, 0)).unwrap();
        assert!(!detector.is_above_threshold(-1));
        assert!(detector.is_above_threshold(0));
    }

    #[test]
    fn handles_full_i16_range() {
        let mut detector = Detector::new(config(i16::MIN, i16::MIN, i16::MAX)).unwrap();
        assert!(!detector.is_above_threshold(i16::MIN));
        assert!(detector.set_threshold(i16::MAX - 1));
        assert!(detector.is_above_threshold(i16::MAX));
        assert!(!detector.set_range(i16::MIN, i16::MAX - 1));
        assert!(detector.is_above_threshold(i16::MAX));
    }
}
