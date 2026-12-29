// Stand-in for oneTBB's concurrent_queue, the only thing IPS4o / IPS2Ra take from it: a queue
// of jobs, looked at when a thread runs out of work. `empty` reads a counter without the lock,
// as idle threads spin on it.
#pragma once
#include <atomic>
#include <cstddef>
#include <deque>
#include <mutex>
namespace tbb {
template <class T>
class concurrent_queue {
    std::mutex lock_;
    std::deque<T> jobs_;
    std::atomic<std::size_t> size_{0};

 public:
    void push(const T& job) {
        std::lock_guard<std::mutex> hold(lock_);
        jobs_.push_back(job);
        size_.store(jobs_.size(), std::memory_order_release);
    }
    bool try_pop(T& job) {
        if (empty()) return false;
        std::lock_guard<std::mutex> hold(lock_);
        if (jobs_.empty()) return false;
        job = jobs_.front();
        jobs_.pop_front();
        size_.store(jobs_.size(), std::memory_order_release);
        return true;
    }
    bool empty() const { return size_.load(std::memory_order_acquire) == 0; }
};
}  // namespace tbb
