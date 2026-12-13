use serde::Serialize;

use super::skin::{MAX_INFLUENCES, WEIGHT_SUM_TOLERANCE};
use super::validate::WEIGHT_TOLERANCE;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PartWeights {
    pub vertices: usize,
    pub joints_used: Vec<usize>,
    pub palette: usize,
    pub influences: [usize; MAX_INFLUENCES + 1],
    pub max_sum_error: f64,
    pub sum_not_1: usize,
    pub sum_refused: usize,
    pub out_of_range: usize,
    pub past_palette: usize,
}

impl PartWeights {
    pub fn of(joints: &[[u16; 4]], weights: &[[f32; 4]], palette: usize) -> Self {
        let mut s = PartWeights { vertices: joints.len().min(weights.len()), palette, ..Self::default() };
        let mut used = vec![false; palette];
        for (j, w) in joints.iter().zip(weights) {
            let mut sum = 0.0f64;
            let mut count = 0;
            for (&index, &weight) in j.iter().zip(w) {
                if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
                    s.out_of_range += 1;
                    continue;
                }
                if weight == 0.0 {
                    continue;
                }
                count += 1;
                sum += f64::from(weight);
                match used.get_mut(usize::from(index)) {
                    Some(u) => *u = true,
                    None => s.past_palette += 1,
                }
            }
            s.influences[count] += 1;
            let error = (sum - 1.0).abs();
            s.max_sum_error = s.max_sum_error.max(error);
            s.sum_not_1 += usize::from(error > WEIGHT_TOLERANCE);
            s.sum_refused += usize::from(error > f64::from(WEIGHT_SUM_TOLERANCE));
        }
        s.joints_used = used.iter().enumerate().filter(|(_, u)| **u).map(|(i, _)| i).collect();
        s
    }

    pub fn clean(&self) -> bool {
        self.sum_not_1 == 0 && self.out_of_range == 0 && self.past_palette == 0 && self.influences[0] == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crafted_skin_is_summed() {
        let joints = [[0, 1, 0, 0], [2, 0, 0, 0], [1, 2, 3, 0], [0, 0, 0, 0], [5, 1, 0, 0]];
        let weights =
            [[0.5, 0.5, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.25, 0.25, 0.4999, 0.0], [0.0; 4], [0.5, 0.5, 0.0, 0.0]];
        let s = PartWeights::of(&joints, &weights, 4);
        assert_eq!(s.vertices, 5);
        assert_eq!(s.joints_used, vec![0, 1, 2, 3]);
        assert_eq!(s.influences, [1, 1, 2, 1, 0]);
        assert_eq!((s.sum_not_1, s.sum_refused), (2, 1));
        assert!((s.max_sum_error - 1.0).abs() < 1e-12);
        assert_eq!((s.out_of_range, s.past_palette), (0, 1));
        assert!(!s.clean());
    }

    #[test]
    fn bad_weights_are_counted_not_trusted() {
        let joints = [[0, 1, 2, 3]];
        let weights = [[f32::NAN, -0.5, 1.5, 1.0]];
        let s = PartWeights::of(&joints, &weights, 4);
        assert_eq!((s.out_of_range, s.influences), (3, [0, 1, 0, 0, 0]));
        assert_eq!(s.joints_used, vec![3]);
        assert!(s.sum_not_1 == 0 && !s.clean());
        let s = PartWeights::of(&joints, &[[0.25; 4]], 4);
        assert!(s.clean() && s.influences[4] == 1 && s.max_sum_error == 0.0);
    }
}
