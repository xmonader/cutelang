#pragma once

#include <QtCore/QByteArray>
#include <QtCore/QDir>
#include <QtCore/QFile>
#include <QtCore/QHash>
#include <QtCore/QIODevice>
#include <QtCore/QList>
#include <QtCore/QMetaObject>
#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QSet>
#include <QtCore/QString>
#include <QtCore/QTextStream>
#include <QtCore/QUrl>
#include <QtCore/QVariant>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <memory>
#include <optional>
#include <type_traits>
#include <utility>
#include <variant>
#include <vector>

namespace cute {

inline void print(const QString &s) {
  QTextStream out(stdout);
  out << s << '\n';
  out.flush();
}

inline QString str(const QString &s) { return s; }
inline QString str(const char *s) { return QString::fromUtf8(s); }
inline QString str(bool b) { return b ? QStringLiteral("true") : QStringLiteral("false"); }
inline QString str(int v) { return QString::number(v); }
inline QString str(unsigned int v) { return QString::number(v); }
inline QString str(long v) { return QString::number(static_cast<qlonglong>(v)); }
inline QString str(unsigned long v) { return QString::number(static_cast<qulonglong>(v)); }
inline QString str(long long v) { return QString::number(static_cast<qlonglong>(v)); }
inline QString str(unsigned long long v) { return QString::number(static_cast<qulonglong>(v)); }
inline QString str(double v) { return QString::number(v); }

inline int &argc_storage() {
  static int value = 0;
  return value;
}
inline char **&argv_storage() {
  static char **value = nullptr;
  return value;
}
inline void init_args(int argc, char **argv) {
  argc_storage() = argc;
  argv_storage() = argv;
}
inline int &argc() { return argc_storage(); }
inline char **argv() { return argv_storage(); }
inline QList<QString> args() {
  QList<QString> out;
  char **v = argv_storage();
  for (int i = 0; i < argc_storage(); ++i) {
    out.append(QString::fromLocal8Bit(v[i]));
  }
  return out;
}

template <class T> class Owned {
public:
  Owned() = default;
  Owned(std::nullptr_t) {}
  explicit Owned(T *p, bool deferred = false) : p_(p), deferred_(deferred) {}
  Owned(Owned &&o) noexcept : p_(o.p_), owns_(o.owns_), deferred_(o.deferred_) {
    o.p_ = nullptr;
    o.owns_ = false;
  }
  Owned &operator=(Owned &&o) noexcept {
    if (this != &o) {
      destroy();
      p_ = o.p_;
      owns_ = o.owns_;
      deferred_ = o.deferred_;
      o.p_ = nullptr;
      o.owns_ = false;
    }
    return *this;
  }
  Owned(const Owned &) = delete;
  Owned &operator=(const Owned &) = delete;
  ~Owned() { destroy(); }

  T *get() const { return p_; }
  T *operator->() const { return p_; }
  T &operator*() const { return *p_; }
  operator T *() const { return p_; }
  explicit operator bool() const { return p_ != nullptr; }
  T *release() {
    owns_ = false;
    return p_;
  }

private:
  void destroy() {
    if (p_ != nullptr && owns_) {
      if (deferred_) {
        if constexpr (std::is_base_of_v<QObject, T>) {
          p_->deleteLater();
        } else {
          delete p_;
        }
      } else {
        delete p_;
      }
    }
    p_ = nullptr;
    owns_ = false;
  }
  T *p_ = nullptr;
  bool owns_ = true;
  bool deferred_ = false;
};

template <class T, class F> Owned<T> make_owned(F &&f) {
  std::unique_ptr<T> p(new T());
  f(*p);
  return Owned<T>(p.release());
}

template <class T, class P, class F> T *make_child(P parent, F &&f) {
  T *p = new T(parent);
  f(*p);
  return p;
}

template <class O, class F> auto transfer(O &owned, F &&f) {
  using R = decltype(f(owned.get()));
  if constexpr (std::is_void_v<R>) {
    f(owned.get());
    owned.release();
  } else {
    R r = f(owned.get());
    owned.release();
    return r;
  }
}

template <class T, class U> T coalesce(const std::optional<T> &a, U &&b) {
  return a.has_value() ? *a : T(std::forward<U>(b));
}
template <class T, class U> T coalesce(T *a, U &&b) {
  return a != nullptr ? *a : T(std::forward<U>(b));
}
template <class T> bool is_null(T *p) { return p == nullptr; }
template <class T> bool is_null(const QPointer<T> &p) { return p.isNull(); }
template <class T> bool is_null(const std::optional<T> &o) { return !o.has_value(); }
template <class T> bool not_null(const T &v) { return !is_null(v); }

template <class T> T *force_unwrap(T *p, const char *what) {
  if (p == nullptr) {
    std::fprintf(stderr, "fatal: null force unwrap: %s\n", what);
    std::abort();
  }
  return p;
}
template <class T> T force_unwrap(const std::optional<T> &o, const char *what) {
  if (!o.has_value()) {
    std::fprintf(stderr, "fatal: null force unwrap: %s\n", what);
    std::abort();
  }
  return *o;
}

template <class T> struct Ok {
  T value;
};
template <class T> Ok(T) -> Ok<T>;
template <class T> struct Err {
  T error;
};
template <class T> Err(T) -> Err<T>;

template <class T, class E> class Result {
public:
  template <class U> Result(Ok<U> ok) : ok_(true), data_(std::in_place_index<0>, std::forward<U>(ok.value)) {}
  template <class U> Result(Err<U> err) : ok_(false), data_(std::in_place_index<1>, std::forward<U>(err.error)) {}
  bool isOk() const { return ok_; }
  bool isErr() const { return !ok_; }
  T &value() { return std::get<0>(data_); }
  const T &value() const { return std::get<0>(data_); }
  E &error() { return std::get<1>(data_); }
  const E &error() const { return std::get<1>(data_); }

private:
  bool ok_;
  std::variant<T, E> data_;
};

template <class T> T abs(T v) { return v < T(0) ? -v : v; }
template <class T, class U> auto min(T a, U b) -> decltype(a < b ? a : b) { return a < b ? a : b; }
template <class T, class U> auto max(T a, U b) -> decltype(a > b ? a : b) { return a > b ? a : b; }

struct IntRange {
  struct iterator {
    qint64 v;
    qint64 operator*() const { return v; }
    iterator &operator++() {
      ++v;
      return *this;
    }
    bool operator!=(const iterator &o) const { return v != o.v; }
  };
  qint64 a;
  qint64 b;
  iterator begin() const { return iterator{a}; }
  iterator end() const { return iterator{b}; }
};

inline IntRange irange(qint64 a, qint64 b, bool inclusive) {
  qint64 stop = inclusive ? b + 1 : b;
  if (stop < a) {
    stop = a;
  }
  return IntRange{a, stop};
}

template <class R, class F> auto map(const R &r, F &&f) {
  using V = std::decay_t<decltype(f(*r.begin()))>;
  QList<V> out;
  for (const auto &x : r) {
    out.append(f(x));
  }
  return out;
}

template <class R, class F> auto filter(const R &r, F &&f) {
  using V = std::decay_t<decltype(*r.begin())>;
  QList<V> out;
  for (const auto &x : r) {
    if (f(x)) {
      out.append(x);
    }
  }
  return out;
}

template <class C> C sorted(C c) {
  std::sort(c.begin(), c.end());
  return c;
}

template <class T> QString join(const QList<T> &list, const QString &sep) {
  QString out;
  bool first = true;
  for (const auto &item : list) {
    if (!first) {
      out += sep;
    }
    first = false;
    out += str(item);
  }
  return out;
}

} // namespace cute
