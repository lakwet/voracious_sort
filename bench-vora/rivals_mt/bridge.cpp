// The sorts of the rivals' repositories behind a C interface: `<sort>_<type>(keys, n, threads)`.
// Their pools of threads are kept from one call to the next (their best use, and rayon's).
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <array>
#include <functional>
#include <limits>
#include <map>
#include <memory>
#include <string>
#if defined(IPS)
#include "ips4o.hpp"
#include "ips2ra.hpp"
#else
#ifdef _WIN32
// Their headers only call `sleep_for` once, in the workers' search for a job.
#include "short_sleep.h"
#include "parlay/internal/atomic_wait.h"
#define sleep_for short_sleep_for
namespace std { namespace this_thread {
template <class R, class P>
void short_sleep_for(std::chrono::duration<R, P> time) { bridge::short_sleep(time); }
} }
#endif
#include "parlay/integer_sort.h"
#undef sleep_for
#endif
#ifdef _WIN32
#define API extern "C" __declspec(dllexport)
#else
#define API extern "C"
#endif

using pair_t = std::array<uint64_t, 2>;

#if defined(IPS)
template <class Pool>
Pool& pool_of(int threads) {
    // Never destroyed: Windows ends their threads before a library's destructors run.
    static auto& pools = *new std::map<int, Pool*>();
    auto& pool = pools[threads];
    if (!pool) pool = new Pool(threads);
    return *pool;
}
// A signed key's bits in its order.
template <class S, class U>
struct Flip {
    U operator()(S k) const { return static_cast<U>(k) ^ (U(1) << (8 * sizeof(U) - 1)); }
};
// The floats' total order (NaN and both zeros have their places), on their bits: with `<`
// the result depends on where the NaN are.
template <class F, class I>
struct Total {
    static I key(F f) {
        I bits;
        std::memcpy(&bits, &f, sizeof bits);
        return bits < 0 ? static_cast<I>(bits ^ std::numeric_limits<I>::max()) : bits;
    }
    bool operator()(F a, F b) const { return key(a) < key(b); }
};
#define IPS4O(name, T, LESS)                                                                  \
    API void ips4o_##name(T* a, size_t n, size_t t) {                                         \
        if (t < 2) return ips4o::sort(a, a + n, LESS);                                        \
        ips4o::parallel::sort(a, a + n, LESS,                                                 \
                              pool_of<ips4o::StdThreadPool>(static_cast<int>(t)));            \
    }
#define IPS2RA(name, T, KEY)                                                                  \
    API void ips2ra_##name(T* a, size_t n, size_t t) {                                        \
        if (t < 2) return ips2ra::sort(a, a + n, KEY);                                        \
        ips2ra::parallel::sort(a, a + n, KEY,                                                 \
                               pool_of<ips2ra::StdThreadPool>(static_cast<int>(t)));          \
    }
IPS4O(u32, uint32_t, std::less<uint32_t>())
IPS4O(i32, int32_t, std::less<int32_t>())
IPS4O(u64, uint64_t, std::less<uint64_t>())
IPS4O(i64, int64_t, std::less<int64_t>())
IPS4O(f32, float, (Total<float, int32_t>{}))
IPS4O(f64, double, (Total<double, int64_t>{}))
IPS4O(pair, pair_t, std::less<pair_t>())
IPS2RA(u32, uint32_t, ips2ra::Config<>::identity{})
IPS2RA(u64, uint64_t, ips2ra::Config<>::identity{})
IPS2RA(i32, int32_t, (Flip<int32_t, uint32_t>{}))
IPS2RA(i64, int64_t, (Flip<int64_t, uint64_t>{}))
#else
// ParlayLib makes its threads at the first call and reads their number then.
static void threads_once(size_t t) {
    static size_t made = 0;
    if (made == t) return;
    if (made != 0) std::abort();
    made = t;
#ifdef _WIN32
    _putenv_s("PARLAY_NUM_THREADS", std::to_string(t).c_str());
#else
    setenv("PARLAY_NUM_THREADS", std::to_string(t).c_str(), 1);
#endif
}
// Their sort takes a key function to an unsigned integer. The signed integers and the
// floats below are our montage (not a usage their authors provide): the key is the
// value's bits put in the value's order, computed at each read of an element.
// A signed integer: its sign bit flipped.
template <class S, class U>
static inline U flipped(S k) { return static_cast<U>(k) ^ (U(1) << (8 * sizeof(U) - 1)); }
// A float, in the total order (as `total_cmp`): the sign bit flipped for the positives, every
// bit inverted for the negatives. So: negative NaN, -inf ... -0.0, +0.0 ... +inf, positive
// NaN; NaNs of a sign by their payload, every bit pattern at its own place.
template <class F, class U>
static inline U total(F f) {
    U bits;
    std::memcpy(&bits, &f, sizeof bits);
    const U sign = U(1) << (8 * sizeof(U) - 1);
    return (bits & sign) ? static_cast<U>(~bits) : static_cast<U>(bits | sign);
}
#define DTSORT(name, T, KEY)                                                                  \
    API void dtsort_##name(T* a, size_t n, size_t t) {                                        \
        threads_once(t);                                                                      \
        parlay::integer_sort_inplace2(parlay::make_slice(a, a + n), [](T k) { return KEY; }); \
    }
DTSORT(u32, uint32_t, k)
DTSORT(u64, uint64_t, k)
DTSORT(i32, int32_t, (flipped<int32_t, uint32_t>(k)))
DTSORT(i64, int64_t, (flipped<int64_t, uint64_t>(k)))
DTSORT(f32, float, (total<float, uint32_t>(k)))
DTSORT(f64, double, (total<double, uint64_t>(k)))
#endif
