#pragma once

#include "cute/runtime.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QMetaObject>
#include <QtCore/QTimer>

#include <coroutine>
#include <functional>
#include <optional>
#include <utility>

namespace QCoro {

template <class T> class Task {
public:
  struct promise_type {
    std::optional<T> value;
    std::coroutine_handle<> continuation = nullptr;
    std::function<void()> on_complete;
    bool finished = false;

    Task get_return_object() {
      return Task{std::coroutine_handle<promise_type>::from_promise(*this)};
    }
    std::suspend_never initial_suspend() noexcept { return {}; }
    struct final_awaiter {
      bool await_ready() noexcept { return false; }
      std::coroutine_handle<> await_suspend(std::coroutine_handle<promise_type> h) noexcept {
        auto &p = h.promise();
        p.finished = true;
        if (p.continuation) {
          auto c = p.continuation;
          p.continuation = nullptr;
          return c;
        }
        if (p.on_complete) {
          auto f = std::move(p.on_complete);
          f();
        }
        return std::noop_coroutine();
      }
      void await_resume() noexcept {}
    };
    final_awaiter final_suspend() noexcept { return {}; }
    void return_value(T v) { value.emplace(std::move(v)); }
    void unhandled_exception() { std::terminate(); }
  };

  explicit Task(std::coroutine_handle<promise_type> h) : handle_(h) {}
  Task(Task &&o) noexcept : handle_(o.handle_) { o.handle_ = nullptr; }
  Task &operator=(Task &&o) noexcept {
    if (this != &o) {
      if (handle_) {
        handle_.destroy();
      }
      handle_ = o.handle_;
      o.handle_ = nullptr;
    }
    return *this;
  }
  Task(const Task &) = delete;
  Task &operator=(const Task &) = delete;
  ~Task() {
    if (handle_) {
      handle_.destroy();
    }
  }

  bool done() const { return handle_ == nullptr || handle_.done(); }
  T result() { return std::move(*handle_.promise().value); }
  void set_on_complete(std::function<void()> f) {
    if (handle_) {
      handle_.promise().on_complete = std::move(f);
    }
  }

  struct awaiter {
    Task &task;
    bool await_ready() const noexcept { return task.done(); }
    void await_suspend(std::coroutine_handle<> h) noexcept {
      auto &p = task.handle_.promise();
      p.continuation = h;
      if (p.finished) {
        p.continuation = nullptr;
        h.resume();
      }
    }
    T await_resume() { return std::move(*task.handle_.promise().value); }
  };
  awaiter operator co_await() { return awaiter{*this}; }

private:
  std::coroutine_handle<promise_type> handle_;
};

template <> class Task<void> {
public:
  struct promise_type {
    std::coroutine_handle<> continuation = nullptr;
    std::function<void()> on_complete;
    bool finished = false;

    Task get_return_object() {
      return Task{std::coroutine_handle<promise_type>::from_promise(*this)};
    }
    std::suspend_never initial_suspend() noexcept { return {}; }
    struct final_awaiter {
      bool await_ready() noexcept { return false; }
      std::coroutine_handle<> await_suspend(std::coroutine_handle<promise_type> h) noexcept {
        auto &p = h.promise();
        p.finished = true;
        if (p.continuation) {
          auto c = p.continuation;
          p.continuation = nullptr;
          return c;
        }
        if (p.on_complete) {
          auto f = std::move(p.on_complete);
          f();
        }
        return std::noop_coroutine();
      }
      void await_resume() noexcept {}
    };
    final_awaiter final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() { std::terminate(); }
  };

  explicit Task(std::coroutine_handle<promise_type> h) : handle_(h) {}
  Task(Task &&o) noexcept : handle_(o.handle_) { o.handle_ = nullptr; }
  Task &operator=(Task &&o) noexcept {
    if (this != &o) {
      if (handle_) {
        handle_.destroy();
      }
      handle_ = o.handle_;
      o.handle_ = nullptr;
    }
    return *this;
  }
  Task(const Task &) = delete;
  Task &operator=(const Task &) = delete;
  ~Task() {
    if (handle_) {
      handle_.destroy();
    }
  }

  bool done() const { return handle_ == nullptr || handle_.done(); }
  void set_on_complete(std::function<void()> f) {
    if (handle_) {
      handle_.promise().on_complete = std::move(f);
    }
  }

  struct awaiter {
    Task &task;
    bool await_ready() const noexcept { return task.done(); }
    void await_suspend(std::coroutine_handle<> h) noexcept {
      auto &p = task.handle_.promise();
      p.continuation = h;
      if (p.finished) {
        p.continuation = nullptr;
        h.resume();
      }
    }
    void await_resume() {}
  };
  awaiter operator co_await() { return awaiter{*this}; }

private:
  std::coroutine_handle<promise_type> handle_;
};

template <class Obj, class Signal> struct SignalAwaiter {
  Obj *obj;
  Signal signal;
  bool await_ready() const noexcept { return obj == nullptr; }
  void await_suspend(std::coroutine_handle<> h) {
    auto conn = std::make_shared<QMetaObject::Connection>();
    *conn = QObject::connect(obj, signal, obj, [conn, h]() {
      QObject::disconnect(*conn);
      h.resume();
    });
  }
  void await_resume() {}
};

template <class Obj, class Signal> SignalAwaiter<Obj, Signal> qCoro(Obj *obj, Signal signal) {
  return SignalAwaiter<Obj, Signal>{obj, signal};
}

struct SleepAwaiter {
  int ms;
  bool await_ready() const noexcept { return ms <= 0; }
  void await_suspend(std::coroutine_handle<> h) {
    QTimer::singleShot(ms, [h]() { h.resume(); });
  }
  void await_resume() {}
};

inline SleepAwaiter sleep(int ms) { return SleepAwaiter{ms}; }

template <class T> T run_task(Task<T> task) {
  if (!task.done()) {
    task.set_on_complete([]() {
      if (QCoreApplication::instance() != nullptr) {
        QCoreApplication::quit();
      }
    });
    QCoreApplication::exec();
  }
  return task.result();
}

inline void run_task(Task<void> task) {
  if (!task.done()) {
    task.set_on_complete([]() {
      if (QCoreApplication::instance() != nullptr) {
        QCoreApplication::quit();
      }
    });
    QCoreApplication::exec();
  }
}

} // namespace QCoro
