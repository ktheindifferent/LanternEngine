#[derive(Clone, Debug, PartialEq)]
pub struct VisitCounter<const N: usize> {
    sample_timer: f32,
    sample_seconds: f32,
    repeat_weight: u8,
    visit_weight: u8,
    decay_weight: u8,
    max_count: u8,
    counts: [u8; N],
    last_index: Option<usize>,
}

impl<const N: usize> Default for VisitCounter<N> {
    fn default() -> Self {
        Self {
            sample_timer: 0.0,
            sample_seconds: 1.0,
            repeat_weight: 2,
            visit_weight: 1,
            decay_weight: 1,
            max_count: 20,
            counts: [0; N],
            last_index: None,
        }
    }
}

impl<const N: usize> VisitCounter<N> {
    pub fn update(&mut self, index: usize, dt: f32) {
        if index >= N {
            return;
        }
        self.sample_timer -= dt;
        if self.sample_timer > 0.0 {
            return;
        }
        self.sample_timer = self.sample_seconds;
        let weight = if self.last_index == Some(index) {
            self.repeat_weight
        } else {
            self.visit_weight
        };
        self.counts[index] = self.counts[index]
            .saturating_add(weight)
            .min(self.max_count);
        for (i, count) in self.counts.iter_mut().enumerate() {
            if i != index {
                *count = count.saturating_sub(self.decay_weight);
            }
        }
        self.last_index = Some(index);
    }

    pub fn dominant_index(&self, min_count: u8) -> Option<usize> {
        let (index, count) = self
            .counts
            .iter()
            .enumerate()
            .max_by_key(|(_, count)| **count)?;
        (*count >= min_count).then_some(index)
    }

    pub fn pressure(&self) -> f32 {
        if self.max_count == 0 {
            return 0.0;
        }
        self.counts.iter().copied().max().unwrap_or(0) as f32 / self.max_count as f32
    }

    pub fn count(&self, index: usize) -> u8 {
        self.counts.get(index).copied().unwrap_or(0)
    }

    pub fn counts(&self) -> &[u8; N] {
        &self.counts
    }
}

#[cfg(test)]
mod tests {
    use super::VisitCounter;

    #[test]
    fn repeated_visits_raise_dominant_pressure() {
        let mut visits = VisitCounter::<3>::default();
        visits.update(1, 1.0);
        visits.update(1, 1.0);
        visits.update(1, 1.0);

        assert_eq!(visits.dominant_index(5), Some(1));
        assert!(visits.pressure() > 0.2);
    }

    #[test]
    fn other_locations_decay() {
        let mut visits = VisitCounter::<2>::default();
        visits.update(0, 1.0);
        visits.update(0, 1.0);
        visits.update(1, 1.0);
        visits.update(1, 1.0);

        assert!(visits.count(0) < visits.count(1));
    }
}
