//! A vote of several reads of one track.
//!
//! Where most reads agree on a whole sector, that sector is kept. Where they
//! do not, each 16-bit sample is voted on its own. Where a sample has no
//! majority, the read whose sector was best is kept: clean, then recovered,
//! then one the reader gave up on. Two reads equally good keep the later one.
//! AccurateRip is what later calls the result verified.

use super::DriveError;
use super::read::{SECTOR_BYTES, SectorState};

/// The audio the reads support, and how the sectors were decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vote {
    pub audio: Vec<u8>,
    pub sectors: i32,
    pub unanimous: i32,
    pub voted: i32,
    pub no_majority: i32,
}

/// `state(read, byte)` is how good that read's sector holding `byte` was.
/// None means every read is as good, so the later one wins a tie.
pub fn vote(reads: &[&[u8]], state: Option<&dyn Fn(usize, usize) -> SectorState>) -> Result<Vote, DriveError> {
    if reads.is_empty() {
        return Err(DriveError::new("No reads to vote on."));
    }
    let length = reads[0].len();
    if reads.iter().any(|read| read.len() != length) {
        return Err(DriveError::new("The reads are not the same length."));
    }
    let mut audio = vec![0u8; length];
    let mut sectors = 0usize;
    let mut unanimous = 0usize;
    let mut voted = 0usize;
    let mut no_majority = 0usize;
    let mut at = 0;
    while at < length {
        sectors += 1;
        let size = SECTOR_BYTES.min(length - at);
        let (best, count) = largest_group(reads, at, size);
        if count == reads.len() {
            audio[at..at + size].copy_from_slice(&reads[best][at..at + size]);
            unanimous += 1;
        } else if count > reads.len() / 2 {
            audio[at..at + size].copy_from_slice(&reads[best][at..at + size]);
            voted += 1;
        } else {
            let fallback = best_read(reads.len(), at, state);
            let mut any_without = false;
            let mut i = 0;
            while i + 1 < size {
                let (mut value, mut votes) = (0i16, 0usize);
                for read in reads {
                    let sample = sample_at(read, at + i);
                    let votes_for = reads.iter().filter(|other| sample_at(other, at + i) == sample).count();
                    if votes_for > votes {
                        value = sample;
                        votes = votes_for;
                    }
                }
                if votes <= reads.len() / 2 {
                    value = sample_at(reads[fallback], at + i);
                    any_without = true;
                }
                audio[at + i..at + i + 2].copy_from_slice(&value.to_le_bytes());
                i += 2;
            }
            if any_without {
                no_majority += 1;
            } else {
                voted += 1;
            }
        }
        at += SECTOR_BYTES;
    }
    Ok(Vote {
        audio,
        sectors: fit(sectors)?,
        unanimous: fit(unanimous)?,
        voted: fit(voted)?,
        no_majority: fit(no_majority)?,
    })
}

fn fit(n: usize) -> Result<i32, DriveError> {
    i32::try_from(n).map_err(|_| DriveError::new("The reads do not fit."))
}

/// The first read of the largest set that agrees on this sector, and how
/// many reads are in that set. An earlier read wins a tie of sizes.
fn largest_group(reads: &[&[u8]], at: usize, size: usize) -> (usize, usize) {
    let mut best = 0;
    let mut count = 0;
    for (r, read) in reads.iter().enumerate() {
        let sector = &read[at..at + size];
        let same = reads.iter().filter(|other| &other[at..at + size] == sector).count();
        if same > count {
            best = r;
            count = same;
        }
    }
    (best, count)
}

/// The later read, unless an earlier one has a better sector. Walking from
/// the end keeps the later read when two ranks are equal.
fn best_read(count: usize, at: usize, state: Option<&dyn Fn(usize, usize) -> SectorState>) -> usize {
    let Some(state) = state else {
        return count - 1;
    };
    let mut best = count - 1;
    for r in (0..count).rev() {
        if rank(state(r, at)) > rank(state(best, at)) {
            best = r;
        }
    }
    best
}

fn rank(state: SectorState) -> i32 {
    match state {
        SectorState::Clean => 3,
        SectorState::Recovered => 2,
        SectorState::Skipped => 1,
        SectorState::NotRead => 0,
    }
}

fn sample_at(read: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([read[at], read[at + 1]])
}

#[cfg(test)]
mod tests {
    use super::{SECTOR_BYTES, vote};
    use crate::drive::SectorState;

    fn track(sectors: usize) -> Vec<u8> {
        (0..sectors * SECTOR_BYTES).map(|i| (i * 13 + i / SECTOR_BYTES) as u8).collect()
    }

    fn with_bytes(track: &[u8], changes: &[(usize, u8)]) -> Vec<u8> {
        let mut copy = track.to_vec();
        for &(at, value) in changes {
            copy[at] = value;
        }
        copy
    }

    #[test]
    fn reads_that_agree_give_themselves() {
        let t = track(10);
        let result = vote(&[&t, &t, &t], None).unwrap();
        assert_eq!(result.audio, t);
        assert_eq!((result.sectors, result.unanimous, result.voted, result.no_majority), (10, 10, 0, 0));
    }

    #[test]
    fn a_sector_wrong_in_one_read_of_three_is_outvoted() {
        let t = track(10);
        let wrong = with_bytes(&t, &[(3 * SECTOR_BYTES + 100, 0)]);
        let result = vote(&[&wrong, &t, &t], None).unwrap();
        assert_eq!(result.audio, t);
        assert_eq!(result.voted, 1);
    }

    #[test]
    fn different_samples_wrong_in_each_read_are_voted_sample_by_sample() {
        let t = track(10);
        let a = with_bytes(&t, &[(5 * SECTOR_BYTES + 10, 1)]);
        let b = with_bytes(&t, &[(5 * SECTOR_BYTES + 500, 2)]);
        let c = with_bytes(&t, &[(5 * SECTOR_BYTES + 2000, 3)]);
        let result = vote(&[&a, &b, &c], None).unwrap();
        assert_eq!(result.audio, t);
        assert_eq!((result.voted, result.no_majority), (1, 0));
    }

    #[test]
    fn with_no_majority_the_best_read_of_the_sector_is_taken() {
        let t = track(4);
        let a = with_bytes(&t, &[(2 * SECTOR_BYTES + 40, 1)]);
        let b = with_bytes(&t, &[(2 * SECTOR_BYTES + 40, 2)]);
        let state = |read: usize, at: usize| {
            if at / SECTOR_BYTES == 2 && read == 1 { SectorState::Skipped } else { SectorState::Recovered }
        };
        let result = vote(&[&a, &b], Some(&state)).unwrap();
        assert_eq!(result.audio[2 * SECTOR_BYTES + 40], 1);
        assert_eq!(result.no_majority, 1);
        // Equally good reads keep the later one.
        assert_eq!(vote(&[&a, &b], None).unwrap().audio[2 * SECTOR_BYTES + 40], 2);
        let both = |_: usize, _: usize| SectorState::Recovered;
        assert_eq!(vote(&[&a, &b], Some(&both)).unwrap().audio[2 * SECTOR_BYTES + 40], 2);
    }

    #[test]
    fn reads_of_different_lengths_are_refused() {
        let a = track(2);
        let b = track(3);
        let err = vote(&[&a, &b], None).unwrap_err();
        assert_eq!(err.to_string(), "The reads are not the same length.");
        assert_eq!(vote(&[], None).unwrap_err().to_string(), "No reads to vote on.");
    }
}
