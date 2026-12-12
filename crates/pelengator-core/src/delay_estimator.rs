//! Сопоставление фронтов четырёх синхронных огибающих. Не требует alloc.
//! Индексы отсчитываются от начала непрерывного потока, включая паузы между импульсами.
use crate::detector::{Detector, DetectorConfig};

const CHANNELS: usize = 4;
pub type Indices = [u64; CHANNELS];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockError {
    UnequalLengths,
    OffsetOverflow,
}

#[derive(Debug)]
struct Channel {
    detector: Detector,
    above: bool,
    index: Option<u64>,
}

impl Channel {
    fn new(config: DetectorConfig) -> Option<Self> {
        Some(Self {
            detector: Detector::new(config)?,
            above: false,
            index: None,
        })
    }

    fn rising_edge(&mut self, sample: i16) -> bool {
        let above = self.detector.is_above_threshold(sample);
        let rising = above && !self.above;
        self.above = above;
        rising
    }
}

#[derive(Debug)]
pub struct DelayEstimator {
    channels: [Channel; CHANNELS],
    offset: u64,
    max_spread: u64,
    holdoff: u64,
    resume_at: u64,
}

impl DelayEstimator {
    /// Начальные настройки для 250 кГц: разброс до 0,5 мс, блокировка на 20 мс.
    pub fn new(configs: [DetectorConfig; CHANNELS]) -> Option<Self> {
        Self::with_timing(configs, 125, 5000)
    }

    /// Обе длительности заданы в отсчётах. Блокировка начинается после последнего фронта.
    pub fn with_timing(
        configs: [DetectorConfig; CHANNELS],
        max_spread: u64,
        holdoff: u64,
    ) -> Option<Self> {
        let [a, b, c, d] = configs.map(Channel::new);
        Some(Self {
            channels: [a?, b?, c?, d?],
            offset: 0,
            max_spread,
            holdoff,
            resume_at: 0,
        })
    }

    /// Возвращает первое событие блока. Для нескольких импульсов используйте process_block_with.
    /// При ошибке состояние не меняется.
    pub fn process_block(
        &mut self,
        samples: [&[i16]; CHANNELS],
    ) -> Result<Option<Indices>, BlockError> {
        let mut first = None;
        self.process_block_with(samples, |indices| {
            first.get_or_insert(indices);
        })?;
        Ok(first)
    }

    /// Вызывает on_detection один раз для каждого полного набора фронтов.
    /// Все срезы должны начинаться в один момент времени.
    pub fn process_block_with(
        &mut self,
        samples: [&[i16]; CHANNELS],
        mut on_detection: impl FnMut(Indices),
    ) -> Result<(), BlockError> {
        let len = samples[0].len();
        if samples.iter().any(|s| s.len() != len) {
            return Err(BlockError::UnequalLengths);
        }
        let end = self
            .offset
            .checked_add(len as u64)
            .ok_or(BlockError::OffsetOverflow)?;

        for i in 0..len {
            let now = self.offset + i as u64;
            let mut changed = false;
            for (channel, block) in self.channels.iter_mut().zip(samples) {
                // Отслеживаем уровень и во время блокировки, чтобы не принять хвост за фронт.
                let rising = channel.rising_edge(block[i]);
                if now < self.resume_at {
                    continue;
                }
                // Удаляем только устаревшие отметки. Более свежие могут относиться к следующему импульсу.
                if channel.index.is_some_and(|t| now - t > self.max_spread) {
                    channel.index = None;
                }
                if rising && channel.index.is_none() {
                    channel.index = Some(now);
                    changed = true;
                }
            }

            if changed {
                if let Some(indices) = self.indices() {
                    self.clear_indices();
                    self.resume_at = now.saturating_add(self.holdoff).saturating_add(1);
                    on_detection(indices);
                }
            }
        }
        self.offset = end;
        Ok(())
    }

    fn indices(&self) -> Option<Indices> {
        let [a, b, c, d] = &self.channels;
        Some([a.index?, b.index?, c.index?, d.index?])
    }

    fn clear_indices(&mut self) {
        for channel in &mut self.channels {
            channel.index = None;
        }
    }

    /// Начать новый поток, например после пропуска DMA-блока.
    pub fn reset_at(&mut self, offset: u64) {
        self.offset = offset;
        self.resume_at = offset;
        for channel in &mut self.channels {
            channel.index = None;
            channel.above = false;
        }
    }

    /// Индексы каналов 0..4. Ошибка сохраняет прежнюю конфигурацию и историю.
    #[must_use]
    pub fn set_config(&mut self, channel_index: usize, config: DetectorConfig) -> bool {
        let Some(channel) = self.channels.get_mut(channel_index) else {
            return false;
        };
        let Some(updated) = Channel::new(config) else {
            return false;
        };
        *channel = updated;
        self.clear_indices();
        true
    }

    pub fn config(&self, channel_index: usize) -> Option<DetectorConfig> {
        let detector = &self.channels.get(channel_index)?.detector;
        let (min, max) = detector.range();
        Some(DetectorConfig {
            threshold: detector.threshold(),
            min,
            max,
        })
    }

    /// Задержки H2-H1, H3-H1, H4-H1 в отсчётах. Положительное значение означает более поздний фронт.
    pub fn delays(indices: Indices) -> Option<[i16; 3]> {
        let [a, b, c, d] = indices;

        let [ab, ac, ad] = [b, c, d].map(|t| i128::from(t) - i128::from(a));

        Some([
            i16::try_from(ab).ok()?,
            i16::try_from(ac).ok()?,
            i16::try_from(ad).ok()?,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CFG: DetectorConfig = DetectorConfig {
        threshold: 1,
        min: 0,
        max: 10,
    };

    #[test]
    fn across_dma_boundary() {
        let mut e = DelayEstimator::new([CFG; 4]).unwrap();
        let mut first = [[0; 1024]; 4];
        first[0][1010..].fill(2);
        first[2][1020..].fill(2);
        assert_eq!(e.process_block(first.each_ref().map(|b| &b[..])), Ok(None));
        let mut second = [[2; 1024]; 4];
        second[1][..15].fill(0);
        second[3][..25].fill(0);
        assert_eq!(
            e.process_block(second.each_ref().map(|b| &b[..])),
            Ok(Some([1010, 1039, 1020, 1049]))
        );
        assert_eq!(e.process_block([&[2; 1024]; 4]), Ok(None));
        assert_eq!(
            DelayEstimator::delays([10, 8, 10, 13]).unwrap(),
            [-2i16, 0i16, 3i16]
        );
    }

    #[test]
    fn expires_noise_and_accepts_exact_limit() {
        let mut e = DelayEstimator::with_timing([CFG; 4], 2, 0).unwrap();
        let result = e.process_block([
            &[2, 0, 0, 0, 2],
            &[0, 0, 2, 2, 2],
            &[0, 0, 0, 2, 2],
            &[0, 0, 0, 0, 2],
        ]);
        assert_eq!(result, Ok(Some([4, 2, 3, 4])));
    }

    #[test]
    fn holdoff_and_long_pulse() {
        let mut e = DelayEstimator::with_timing([CFG; 4], 0, 2).unwrap();
        let mut count = 0;
        e.process_block_with([&[2, 0, 2, 2, 2, 0, 2]; 4], |indices| {
            assert_eq!(indices, [count * 6; 4]);
            count += 1;
        })
        .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn errors_preserve_state() {
        let mut e = DelayEstimator::new([CFG; 4]).unwrap();
        assert_eq!(e.process_block([&[2], &[0], &[0], &[0]]), Ok(None));
        assert!(!e.set_config(
            0,
            DetectorConfig {
                threshold: 5,
                max: 4,
                ..CFG
            }
        ));
        assert!(!e.set_config(4, CFG));
        assert_eq!(e.config(0), Some(CFG));
        assert_eq!(e.config(4), None);
        assert_eq!(
            e.process_block([&[], &[2], &[], &[]]),
            Err(BlockError::UnequalLengths)
        );
        assert_eq!(e.process_block([&[2]; 4]), Ok(Some([0, 1, 1, 1])));
    }

    #[test]
    fn config_and_stream_reset() {
        let mut e = DelayEstimator::new([CFG; 4]).unwrap();
        let cfg = DetectorConfig {
            min: 20,
            threshold: 21,
            max: 22,
        };
        assert!(e.set_config(0, cfg));
        assert_eq!(e.config(0), Some(cfg));
        e.reset_at(500);
        assert_eq!(
            e.process_block([&[22], &[2], &[2], &[2]]),
            Ok(Some([500; 4]))
        );
        e.reset_at(u64::MAX);
        assert_eq!(e.process_block([&[0]; 4]), Err(BlockError::OffsetOverflow));
    }
}
