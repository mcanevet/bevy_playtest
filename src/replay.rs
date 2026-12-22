//! Internal per-frame state-digest comparison helper (tests only).
//!
//! The two-pass replay certifier that used this machinery was withdrawn
//! (`verify_replay` is rejected). The opt-in `record_digest` observation
//! carries plain [`crate::digest::StateDigest`] samples.

use crate::digest::StateDigest;

/// A replay divergence: the first frame where two series disagree.
#[derive(Clone, Debug)]
pub struct Divergence {
    pub frame: u64,
    pub pass_a_hash: u64,
    pub pass_b_hash: u64,
}

/// Compare two per-frame series (fingerprints or state digests);
/// returns the first divergence. Frames out of step, or one series
/// longer than the other, also diverge.
pub fn compare(a: &[StateDigest], b: &[StateDigest]) -> Result<(), Divergence> {
    for (fa, fb) in a.iter().zip(b.iter()) {
        if fa.frame != fb.frame || fa.hash != fb.hash {
            return Err(Divergence {
                frame: fa.frame.min(fb.frame),
                pass_a_hash: fa.hash,
                pass_b_hash: fb.hash,
            });
        }
    }
    if a.len() != b.len() {
        let frame = a.len().min(b.len()) as u64;
        return Err(Divergence {
            frame,
            pass_a_hash: a.get(frame as usize).map(|f| f.hash).unwrap_or(0),
            pass_b_hash: b.get(frame as usize).map(|f| f.hash).unwrap_or(0),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(pairs: &[(u64, u64)]) -> Vec<StateDigest> {
        pairs
            .iter()
            .map(|&(frame, hash)| StateDigest { frame, hash })
            .collect()
    }

    #[test]
    fn frames_out_of_step_diverge_at_the_earlier_frame() {
        let div = compare(&series(&[(0, 1), (2, 5)]), &series(&[(0, 1), (1, 5)])).unwrap_err();
        assert_eq!(div.frame, 1);
    }
}
