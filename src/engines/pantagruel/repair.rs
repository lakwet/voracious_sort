//! Keys in order by their highest bits, a few of each value: put in order by the others.

use super::Word;

/// The places that a key moves by in `near`, on average, past which it gives up: the keys were
/// not neighbours.
const REACH: usize = 8;

/// The longest run of one value sorted by insertion, when `near` was not enough.
pub(super) const SHORT: usize = 32;

/// Places looked at by `crowded`.
const LOOKS: usize = 64;

/// Whether many of `keys`, in order by their bits from `shift` up, share these bits with more
/// than `REACH` others: `near` would give up, all its work lost. One place in eight of those
/// looked at is enough.
pub(super) fn crowded<T: Word>(keys: &[T], shift: u32) -> bool {
    let step = (keys.len() / LOOKS).max(1);
    let far = keys.iter().step_by(step).zip(keys.iter().skip(REACH).step_by(step));
    let (mut looks, mut same) = (0, 0);
    for (a, b) in far {
        looks += 1;
        same += usize::from((a.wide() ^ b.wide()) >> shift == 0 && a.wide() != b.wide());
    }
    8 * same > looks
}

/// Sorts a few keys.
pub(super) fn insertion<T: Word>(keys: &mut [T]) {
    // As many moves as a full insertion can take: it never gives up.
    let done = near_within(keys, keys.len() * keys.len());
    debug_assert!(done);
}

/// Sorts `keys` by insertion, or gives up (false, the keys all there).
pub(super) fn near<T: Word>(keys: &mut [T]) -> bool {
    #[cfg(target_arch = "x86_64")]
    if super::recent_cpu() {
        // SAFETY: the instructions it is compiled for are there.
        return unsafe { near_recent(keys) };
    }
    near_any(keys)
}

/// `near`, compiled for the recent x86-64 processors.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "bmi1,bmi2")]
#[inline(never)]
unsafe fn near_recent<T: Word>(keys: &mut [T]) -> bool { near_body(keys) }

/// `near`, for any processor.
#[inline(never)]
fn near_any<T: Word>(keys: &mut [T]) -> bool { near_body(keys) }

/// What `near` does.
#[inline(always)]
fn near_body<T: Word>(keys: &mut [T]) -> bool { near_within(keys, REACH * keys.len()) }

/// As `near`, after `most` moves.
#[inline(never)]
fn near_within<T: Word>(keys: &mut [T], most: usize) -> bool {
    let (p, mut moves) = (keys.as_mut_ptr(), 0);
    for i in 1..keys.len() {
        // SAFETY: `to` goes down from `i`, a place of `keys`, and stops at 0.
        unsafe {
            let key = *p.add(i);
            if !(*p.add(i - 1)).after(key) {
                continue;
            }
            let mut to = i;
            while to > 0 && (*p.add(to - 1)).after(key) {
                *p.add(to) = *p.add(to - 1);
                to -= 1;
            }
            *p.add(to) = key;
            moves += i - to;
        }
        if moves > most {
            return false;
        }
    }
    true
}
