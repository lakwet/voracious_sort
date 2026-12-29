// x86-simd-sort's OpenMP mode behind the bridge's C interface: `xssmt_<type>(keys, n, threads)`.
// Sources of x86-simd-sort untouched (static header API, XSS_USE_OPENMP). The library itself caps the threads at 16 and stays on one thread under its
// own size threshold. Floats with hasnan = true, as our single-thread column.
#include <cstddef>
#include <cstdint>
#include <omp.h>

#include "x86simdsort-static-incl.h"

#ifdef _WIN32
#define API extern "C" __declspec(dllexport)
#else
#define API extern "C"
#endif
#define XSSMT(name, T, ...)                                   \
    API void xssmt_##name(T* a, size_t n, size_t t) {         \
        omp_set_num_threads(static_cast<int>(t));             \
        x86simdsortStatic::qsort(a, n, ##__VA_ARGS__);        \
    }
XSSMT(u32, uint32_t)
XSSMT(i32, int32_t)
XSSMT(u64, uint64_t)
XSSMT(i64, int64_t)
XSSMT(f32, float, true)
XSSMT(f64, double, true)
