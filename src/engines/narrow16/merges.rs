//! The merges of two runs and of pipe organs of the u16 / i16 chain (`narrow16!` in
//! `devour/narrow16`), moved here from the chain's parts: the macro `narrow16_merges!`, invoked
//! through `narrow16_engines!` in the chain's module, so that its items see the module's header
//! (`K`, `F`, `ord`, `enc16`) and the other parts, as when they were included there.

macro_rules! narrow16_merges {
    () => {
        /// Two sorted runs `[..mid]` and `[mid..]` merged without the keys already
        /// in place: the head of the first run not above the second's first key,
        /// the tail of the second not below the first's last key (Desc Saw at 70k:
        /// a run of 4464 keys and one of 65 536, of which 61 072 stay put; blazing
        /// 2 times faster).
        fn merge_two_trimmed(arr: &mut [u16], mid: usize) {
            let (first, last) = (ord(arr[mid]), ord(arr[mid - 1]));
            if last <= first {
                return;
            }
            let lo = arr[..mid].partition_point(|&x| ord(x) <= first);
            let hi = mid + arr[mid..].partition_point(|&x| ord(x) < last);
            merge_runs(keys_of(&mut arr[lo..hi]), &mut vec![0, mid - lo, hi - lo]);
        }

        /// An ascending run of `p` keys followed by a
        /// descending one to the end (Pipe organ): merged straight into a buffer,
        /// the descending run read from its end (no reversal), from both ends at
        /// once (smallest keys from the front, largest from the back: two
        /// independent chains), then copied back. `false`, nothing changed, when
        /// the tail is not descending.
        fn pipe_merge(arr: &mut [u16], p: usize) -> bool {
            let n = arr.len();
            if p == 0 || p >= n || scan16::<true>(&arr[p..]) != n - p {
                return false;
            }
            let mut buf: Vec<MaybeUninit<u16>> = Vec::with_capacity(n);
            // SAFETY: MaybeUninit needs no initialization; every slot is written
            // below before the copy back.
            unsafe { buf.set_len(n) };
            let (a, b) = arr.split_at(p);
            // Front: a[i] ascending, b[j] descending read from its end.
            let (mut i, mut j) = (0usize, b.len());
            // Back: a[ie - 1] its largest left, b[jb] the largest left of b.
            let (mut ie, mut jb) = (a.len(), 0usize);
            let half = n / 2;
            let (ap, bp, out) = (a.as_ptr(), b.as_ptr(), buf.as_mut_ptr() as *mut u16);
            let (al, bl) = (a.len(), b.len());
            // Compared as order keys (`ord`), written back as bits (`^ F`).
            // SAFETY: each read is guarded by its index test (i < al, j > 0,
            // ie > 0, jb < bl); k < half and n - 1 - k >= half, both below n.
            unsafe {
                for k in 0..half {
                    let x = if i < al { ord(*ap.add(i)) } else { u16::MAX };
                    let y = if j > 0 { ord(*bp.add(j - 1)) } else { u16::MAX };
                    let take_a = x <= y;
                    *out.add(k) = (if take_a { x } else { y }) ^ F;
                    i += take_a as usize;
                    j -= (!take_a) as usize;
                    let xa = if ie > 0 { ord(*ap.add(ie - 1)) } else { 0 };
                    let yb = if jb < bl { ord(*bp.add(jb)) } else { 0 };
                    let take_ab = xa > yb;
                    *out.add(n - 1 - k) = (if take_ab { xa } else { yb }) ^ F;
                    ie -= take_ab as usize;
                    jb += (!take_ab) as usize;
                }
            }
            if n % 2 == 1 {
                let x = if i < al { ord(a[i]) } else { u16::MAX };
                let y = if j > 0 { ord(b[j - 1]) } else { u16::MAX };
                // SAFETY: half < n.
                unsafe { *out.add(half) = x.min(y) ^ F };
            }
            // SAFETY: the n slots of `buf` are written; `buf` and `arr` are distinct.
            unsafe { std::ptr::copy_nonoverlapping(out, arr.as_mut_ptr(), n) };
            true
        }
    };
}
