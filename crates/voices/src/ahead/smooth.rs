//! **A line through a row of guesses**: for each moment a voice of this kind
//! has an average and how sure it is of it, and the same for how fast it moves.
//! What is most likely of all of it together does not jump from one average to
//! the next. K. Tokuda and others, "Speech parameter generation algorithms for
//! HMM-based speech synthesis" (2000).

/// One of the things that are known at each moment: what the moments around it,
/// so weighted, come to.
pub(crate) struct Known<'a> {
    /// An odd number of weights, the middle one for the moment itself.
    pub weights: &'a [f32],
    /// For each moment, the average and one over the variance.
    pub at: &'a dyn Fn(usize) -> (f32, f32),
}

/// The most likely line, `n` moments long.
pub(crate) fn line(n: usize, known: &[Known<'_>]) -> Vec<f32> {
    let wide = known.iter().map(|k| k.weights.len() / 2 * 2).max();
    let wide = wide.unwrap_or(0);
    // The sums that have to be solved: a band `wide` to each side of the middle
    // of a square, of which one half is enough.
    let mut band = vec![0.0f64; n * (wide + 1)];
    let mut sums = vec![0.0f64; n];
    for k in known {
        let half = k.weights.len() / 2;
        for t in 0..n {
            let (mean, sure) = (k.at)(t);
            let (mean, sure) = (f64::from(mean), f64::from(sure));
            let here = |i: usize| (t + i).checked_sub(half).filter(|&at| at < n);
            // At the ends nothing is known of what would need more than there
            // is.
            let mut used = (0..k.weights.len()).filter(|&i| k.weights[i] != 0.0);
            let whole = used.all(|i| here(i).is_some());
            if !(whole && mean.is_finite() && sure.is_finite()) {
                continue;
            }
            for (i, &w) in k.weights.iter().enumerate() {
                let (Some(a), w) = (here(i), f64::from(w)) else {
                    continue;
                };
                sums[a] += w * sure * mean;
                for (j, &v) in k.weights.iter().enumerate().skip(i) {
                    if let Some(b) = here(j) {
                        band[a * (wide + 1) + b - a] += w * sure * f64::from(v);
                    }
                }
            }
        }
    }
    // A. L. Cholesky's way, for a band.
    for t in 0..n {
        for k in 1..=wide.min(t) {
            let row = (t - k) * (wide + 1);
            let by = band[row + k] * band[row];
            for j in 0..=wide - k {
                band[t * (wide + 1) + j] -= by * band[row + k + j];
            }
            sums[t] -= by * sums[t - k] / band[row];
        }
        let middle = band[t * (wide + 1)].max(1e-12);
        band[t * (wide + 1)] = middle;
        for j in 1..=wide {
            band[t * (wide + 1) + j] /= middle;
        }
    }
    for t in (0..n).rev() {
        let row = t * (wide + 1);
        let mut v = sums[t] / band[row];
        for k in (1..=wide).filter(|k| t + k < n) {
            v -= band[row + k] * sums[t + k];
        }
        sums[t] = v;
    }
    sums.into_iter().map(|v| v as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_where_it_is_surest_and_does_not_jump() {
        // Only the averages: those.
        let flat = |t: usize| (t as f32, 2.0);
        let just = [Known {
            weights: &[1.0],
            at: &flat,
        }];
        let found = line(5, &just);
        assert!(found
            .iter()
            .enumerate()
            .all(|(t, v)| (v - t as f32).abs() < 1e-5));
        // Two levels, and it is quite sure that it moves slowly.
        let step = |t: usize| (if t < 20 { 0.0 } else { 1.0 }, 1.0);
        let still = |_: usize| (0.0, 50.0);
        let both = [
            Known {
                weights: &[1.0],
                at: &step,
            },
            Known {
                weights: &[-0.5, 0.0, 0.5],
                at: &still,
            },
        ];
        let found = line(40, &both);
        assert!(
            found[0] < 0.1 && found[39] > 0.9,
            "{} {}",
            found[0],
            found[39]
        );
        assert!((found[19] + found[20] - 1.0).abs() < 1e-4);
        assert!(found.windows(2).all(|w| w[1] - w[0] < 0.2));
        // It is the answer: no moment of it can be moved and be likelier.
        let cost = |x: &[f32]| {
            let level = (0..40).map(|t| (x[t] - step(t).0).powi(2));
            let moves = (1..39).map(|t| 50.0 * (0.5 * (x[t + 1] - x[t - 1])).powi(2));
            level.chain(moves).sum::<f32>()
        };
        for t in 0..40 {
            for by in [-0.02, 0.02] {
                let mut moved = found.clone();
                moved[t] += by;
                assert!(cost(&moved) > cost(&found), "{t}");
            }
        }
        assert!(line(0, &both).is_empty());
        assert_eq!(line(1, &both).len(), 1);
    }
}
