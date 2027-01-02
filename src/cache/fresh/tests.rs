use super::*;

/// The buffer has the room asked for and stays empty; too few pages: never dear; written pages:
/// not, most of the time.
#[test]
fn pages_asked() {
    let mut buffer: Vec<MaybeUninit<u64>> = Vec::new();
    assert!(!dear_pages(&mut buffer, 100));
    let n = 64 * crate::cache::page_bytes() / size_of::<u64>();
    dear_pages(&mut buffer, n);
    assert!(buffer.is_empty() && buffer.capacity() >= n);
    buffer.resize(n, MaybeUninit::new(0));
    let dear = (0..100).filter(|_| dear_pages(&mut buffer, n)).count();
    assert!(cfg!(miri) || dear < 50, "{} times of 100 taken for dear", dear);
}

/// The answer forced.
#[test]
fn pages_forced() {
    let mut buffer: Vec<MaybeUninit<u64>> = Vec::new();
    for answer in [true, false] {
        FORCED.with(|forced| forced.set(Some(answer)));
        assert_eq!(dear_pages(&mut buffer, 1), answer);
    }
    FORCED.with(|forced| forced.set(None));
}
