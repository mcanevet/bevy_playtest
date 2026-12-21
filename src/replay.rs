//! Per-frame world fingerprint and state-digest comparison helpers.
//!
//! The two-pass replay certifier that used this machinery was withdrawn
//! (`verify_replay` is rejected). These types remain for the opt-in
//! `record_digest` observation and its tests.
//!
//! A state digest is a `(frame, hash)` sample compared in order.

/// One frame's hash: the replay fingerprint, and the broad state
/// digest ([`crate::digest::StateDigest`] is this type).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct FrameFingerprint {
    pub frame: u64,
    pub hash: u64,
}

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
pub fn compare(a: &[FrameFingerprint], b: &[FrameFingerprint]) -> Result<(), Divergence> {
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

    fn series(pairs: &[(u64, u64)]) -> Vec<FrameFingerprint> {
        pairs
            .iter()
            .map(|&(frame, hash)| FrameFingerprint { frame, hash })
            .collect()
    }

    #[test]
    fn frames_out_of_step_diverge_at_the_earlier_frame() {
        let div = compare(&series(&[(0, 1), (2, 5)]), &series(&[(0, 1), (1, 5)])).unwrap_err();
        assert_eq!(div.frame, 1);
    }
}
