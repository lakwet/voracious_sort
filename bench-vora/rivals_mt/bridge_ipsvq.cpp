// The hybrid of the vqsort paper (section 4.2) behind the bridge's C interface:
// `ipsvq_<type>(keys, n, threads)`. IPS4o whose base case calls vqsort (local patched copy of
// its headers, one function changed by tools/rivals_mt.sh), with the paper's settings: base case
// of 8192 keys, blocks of 1024, classifier unrolled 6 times.
#define IPS4OML_BASE_CASE_SIZE 8192
#define IPS4OML_BLOCK_SIZE 1024
#define IPS4OML_UNROLL_CLASSIFIER 6
#include <cstddef>
#include <cstdint>
#include <functional>
#include <map>

#include "ips4o.hpp"

#ifdef _WIN32
#define API extern "C" __declspec(dllexport)
#else
#define API extern "C"
#endif

template <class Pool>
Pool& pool_of(int threads) {
    // Never destroyed: Windows ends their threads before a library's destructors run.
    static auto& pools = *new std::map<int, Pool*>();
    auto& pool = pools[threads];
    if (!pool) pool = new Pool(threads);
    return *pool;
}
#define IPSVQ(name, T)                                                                        \
    API void ipsvq_##name(T* a, size_t n, size_t t) {                                         \
        if (t < 2) return ips4o::sort(a, a + n, std::less<T>());                              \
        ips4o::parallel::sort(a, a + n, std::less<T>(),                                       \
                              pool_of<ips4o::StdThreadPool>(static_cast<int>(t)));            \
    }
IPSVQ(u32, uint32_t)
IPSVQ(i32, int32_t)
IPSVQ(u64, uint64_t)
IPSVQ(i64, int64_t)
