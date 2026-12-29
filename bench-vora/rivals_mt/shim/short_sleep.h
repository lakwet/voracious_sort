// Windows rounds a sleep up to its timer's tick (1 to 15.6 ms); ParlayLib's idle workers ask
// for 100 ns per worker. Here the time asked for, the core given up to any other thread.
#pragma once
#include <chrono>
#include <thread>
namespace bridge {
template <class R, class P>
void short_sleep(std::chrono::duration<R, P> time) {
    const auto end = std::chrono::steady_clock::now() + time;
    do std::this_thread::yield();
    while (std::chrono::steady_clock::now() < end);
}
}  // namespace bridge
