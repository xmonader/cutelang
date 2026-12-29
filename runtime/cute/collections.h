// Lists and maps that own their objects. Included at the end of runtime.h.
//
// Every removing operation changes the container first and deletes last, so a
// `deinit` or a `destroyed` handler sees a list without the dying element and
// may change, clear or refill it, or delete whoever holds the list: no member
// is touched after a delete.
#pragma once

#include "runtime.h"

#include <list>
#include <numeric>
#include <vector>

namespace cute {

/// `[owned T]`. The owners and a list of checked references to the same objects
/// are kept side by side: `QList` needs copyable elements, and the second list
/// is what `for`, `map` and a borrowed `[T]` cost one reference count.
template <class T> class OwnedList {
public:
    OwnedList() = default;
    OwnedList(OwnedList &&other) noexcept { swap(other); }
    OwnedList &operator=(OwnedList &&other) noexcept {
        if (this != &other) {
            // Destroyed at the end, when this list holds the new objects.
            OwnedList old;
            old.swap(*this);
            swap(other);
        }
        return *this;
    }
    OwnedList(const OwnedList &) = delete;
    OwnedList &operator=(const OwnedList &) = delete;
    /// Deletes last to first, like locals, also what a `deinit` adds meanwhile.
    ~OwnedList() {
        changed();
        while (!slots_.empty()) clear();
    }

    qint64 size() const { return view_.size(); }
    bool isEmpty() const { return view_.isEmpty(); }
    /// The elements as a borrowed list, which later changes do not reach.
    QList<Checked<T>> view() const { return view_; }
    Checked<T> at(qint64 i) const {
        check_index(i, size());
        return view_.at(i);
    }

    void append(Owned<T> object) { insert(size(), std::move(object)); }
    /// Moves every object of `other` to the end.
    void append(OwnedList &&other) {
        OwnedList taken(std::move(other));
        for (Owned<T> &object : taken.slots_) append(std::move(object));
    }
    void prepend(Owned<T> object) { insert(0, std::move(object)); }
    void insert(qint64 i, Owned<T> object) {
        check_index(i, size() + 1);
        changed();
        view_.insert(i, object.checked());
        slots_.insert(slots_.begin() + i, std::move(object));
    }
    void reserve(qint64 n) {
        view_.reserve(n);
        slots_.reserve(static_cast<std::size_t>(std::max<qint64>(n, 0)));
    }

    /// Takes the object out; the caller owns it.
    [[nodiscard]] Owned<T> takeAt(qint64 i) {
        check_index(i, size());
        changed();
        Owned<T> out = std::move(slots_[static_cast<std::size_t>(i)]);
        slots_.erase(slots_.begin() + i);
        view_.removeAt(i);
        return out;
    }
    [[nodiscard]] Owned<T> takeFirst() { return isEmpty() ? Owned<T>() : takeAt(0); }
    [[nodiscard]] Owned<T> takeLast() { return isEmpty() ? Owned<T>() : takeAt(size() - 1); }
    [[nodiscard]] OwnedList takeAll() {
        changed();
        OwnedList out;
        out.swap(*this);
        return out;
    }
    void removeAt(qint64 i) { const Owned<T> gone = takeAt(i); }
    void removeFirst() {
        if (isEmpty()) fail("`removeFirst` on an empty list");
        removeAt(0);
    }
    void removeLast() {
        if (isEmpty()) fail("`removeLast` on an empty list");
        removeAt(size() - 1);
    }
    bool removeOne(const Checked<T> &object) {
        const qsizetype i = view_.indexOf(object);
        if (i < 0) return false;
        removeAt(i);
        return true;
    }
    void clear() {
        changed();
        std::vector<Owned<T>> gone;
        gone.swap(slots_);
        view_.clear();
        while (!gone.empty()) {
            const Owned<T> last = std::move(gone.back());
            gone.pop_back();
        }
    }
    /// Puts `object` at `i` and hands the old one to the caller.
    [[nodiscard]] Owned<T> replace(qint64 i, Owned<T> object) {
        check_index(i, size());
        changed();
        view_[i] = object.checked();
        return std::exchange(slots_[static_cast<std::size_t>(i)], std::move(object));
    }
    void set(qint64 i, Owned<T> object) { const Owned<T> old = replace(i, std::move(object)); }
    void move(qint64 from, qint64 to) {
        check_index(from, size());
        check_index(to, size());
        if (from == to) return;
        changed();
        Owned<T> object = std::move(slots_[static_cast<std::size_t>(from)]);
        slots_.erase(slots_.begin() + from);
        slots_.insert(slots_.begin() + to, std::move(object));
        view_.move(from, to);
    }
    void swapItemsAt(qint64 i, qint64 j) {
        check_index(i, size());
        check_index(j, size());
        changed();
        std::swap(slots_[static_cast<std::size_t>(i)], slots_[static_cast<std::size_t>(j)]);
        view_.swapItemsAt(i, j);
    }
    /// Takes the object out and deletes it when control is back in the event
    /// loop, so an object can remove itself from one of its own methods.
    void removeLater(qint64 i) {
        Owned<T> taken = takeAt(i);
        if (T *object = taken.release()) object->deleteLater();
    }

    /// Stops the program if `less` changes the list.
    template <class Less> void sort(Less &&less) {
        const QList<Checked<T>> before = view_;
        // Outlives the list, which `less` may delete.
        const std::shared_ptr<quint64> changes = counter();
        const quint64 at = *changes;
        std::vector<qsizetype> order(static_cast<std::size_t>(before.size()));
        std::iota(order.begin(), order.end(), 0);
        std::stable_sort(order.begin(), order.end(), [&](qsizetype a, qsizetype b) {
            const bool result = less(before.at(a), before.at(b));
            if (*changes != at) fail("a list changed while it was being sorted");
            return result;
        });
        std::vector<Owned<T>> order_slots;
        order_slots.reserve(order.size());
        view_.clear();
        for (const qsizetype i : order) {
            order_slots.push_back(std::move(slots_[static_cast<std::size_t>(i)]));
            view_.append(before.at(i));
        }
        slots_.swap(order_slots);
        changed();
    }
    /// Deletes the objects that `doomed` picks and says how many they were.
    /// Stops the program if `doomed` changes the list.
    template <class Test> qint64 removeIf(Test &&doomed) {
        const QList<Checked<T>> before = view_;
        const std::shared_ptr<quint64> changes = counter();
        const quint64 at = *changes;
        std::vector<bool> picked;
        picked.reserve(static_cast<std::size_t>(before.size()));
        for (const Checked<T> &element : before) {
            picked.push_back(doomed(element));
            if (*changes != at) fail("a list changed while it was being filtered");
        }
        OwnedList gone;
        std::vector<Owned<T>> kept;
        QList<Checked<T>> view;
        for (std::size_t i = 0; i < picked.size(); ++i) {
            if (picked[i]) {
                gone.view_.append(view_.at(static_cast<qsizetype>(i)));
                gone.slots_.push_back(std::move(slots_[i]));
            } else {
                view.append(view_.at(static_cast<qsizetype>(i)));
                kept.push_back(std::move(slots_[i]));
            }
        }
        slots_.swap(kept);
        view_.swap(view);
        changed();
        // `gone` deletes what it holds after this.
        return gone.size();
    }

    /// Every object gets another owner, such as a model that takes a list of
    /// items. The list keeps referring to them.
    QList<Checked<T>> release_all() {
        OwnedList gone;
        gone.swap(*this);
        for (Owned<T> &object : gone.slots_) static_cast<void>(object.release());
        return gone.view_;
    }

private:
    void swap(OwnedList &other) noexcept {
        changed();
        other.changed();
        slots_.swap(other.slots_);
        view_.swap(other.view_);
    }
    std::shared_ptr<quint64> counter() {
        if (!changes_) changes_ = std::make_shared<quint64>(0);
        return changes_;
    }
    void changed() {
        if (changes_) ++*changes_;
    }

    std::vector<Owned<T>> slots_;
    QList<Checked<T>> view_;
    /// Counts changes, for `sort` and `removeIf` to notice them.
    std::shared_ptr<quint64> changes_;
};

/// A literal of an owned list.
template <class T, class... A> OwnedList<T> owned_list(A &&...objects) {
    OwnedList<T> out;
    (out.append(Owned<T>(std::forward<A>(objects))), ...);
    return out;
}
/// What Qt returned with its objects, which are the caller's. A null entry, an
/// empty cell of a model, keeps its place and reads as a deleted object.
template <class T, class L> OwnedList<T> own_all(const L &objects) {
    OwnedList<T> out;
    for (const auto &object : objects) out.append(Owned<T>(static_cast<T *>(object)));
    return out;
}
/// `map` with a closure that returns new objects.
template <class T, class R, class F> OwnedList<T> map_owned(const R &source, F &&f) {
    OwnedList<T> out;
    for (const auto &x : source) out.append(Owned<T>(f(x)));
    return out;
}

/// `[K: owned T]`. Objects are deleted last to first in the order in which
/// their keys were added.
template <class K, class T> class OwnedMap {
    using Slots = std::list<std::pair<K, Owned<T>>>;

public:
    OwnedMap() = default;
    OwnedMap(OwnedMap &&other) noexcept { swap(other); }
    OwnedMap &operator=(OwnedMap &&other) noexcept {
        if (this != &other) {
            OwnedMap old;
            old.swap(*this);
            swap(other);
        }
        return *this;
    }
    OwnedMap(const OwnedMap &) = delete;
    OwnedMap &operator=(const OwnedMap &) = delete;
    ~OwnedMap() {
        while (!slots_.empty()) clear();
    }

    qint64 size() const { return view_.size(); }
    bool isEmpty() const { return view_.isEmpty(); }
    bool contains(const K &key) const { return view_.contains(key); }
    /// The values as a borrowed map, which later changes do not reach.
    QHash<K, Checked<T>> view() const { return view_; }
    Weak<T> lookup(const K &key) const {
        const auto it = view_.constFind(key);
        return it == view_.constEnd() ? Weak<T>() : Weak<T>(*it);
    }

    /// Adds the object; the one that had the key is deleted.
    void insert(const K &key, Owned<T> object) {
        view_.insert(key, object.checked());
        const auto found = index_.constFind(key);
        if (found == index_.constEnd()) {
            slots_.emplace_back(key, std::move(object));
            index_.insert(key, std::prev(slots_.end()));
        } else {
            const Owned<T> old = std::exchange((*found)->second, std::move(object));
        }
    }
    /// Takes the object out, or returns an empty owner.
    [[nodiscard]] Owned<T> take(const K &key) {
        const auto found = index_.constFind(key);
        if (found == index_.constEnd()) return Owned<T>();
        const auto slot = *found;
        // `key` may refer into the containers it is removed from.
        const K gone = key;
        Owned<T> out = std::move(slot->second);
        slots_.erase(slot);
        index_.remove(gone);
        view_.remove(gone);
        return out;
    }
    bool remove(const K &key) {
        if (!view_.contains(key)) return false;
        const Owned<T> gone = take(key);
        return true;
    }
    void clear() {
        Slots gone;
        gone.swap(slots_);
        index_.clear();
        view_.clear();
        while (!gone.empty()) {
            const Owned<T> last = std::move(gone.back().second);
            gone.pop_back();
        }
    }

private:
    void swap(OwnedMap &other) noexcept {
        slots_.swap(other.slots_);
        index_.swap(other.index_);
        view_.swap(other.view_);
    }

    Slots slots_;
    QHash<K, typename Slots::iterator> index_;
    QHash<K, Checked<T>> view_;
};

// ----- changes of borrowed and child lists -----

// `before` and `list` share their data until `list` is changed, assigned or
// destroyed with the object that holds it. `list` must not be read to find
// out: it may be gone. So its data is made its own first, and `before` is the
// only other holder.

/// Sorts `list` in place. Stops the program if `less` changes it.
template <class T, class Less> void sort(QList<T> &list, Less &&less) {
    if (list.size() < 2) return;
    list.detach();
    const QList<T> before = list;
    QList<T> out = list;
    out.detach();
    std::stable_sort(out.begin(), out.end(), [&](const T &a, const T &b) {
        const bool result = less(a, b);
        if (before.isDetached()) fail("a list changed while it was being sorted");
        return result;
    });
    list = std::move(out);
}
template <class T, class Test> qint64 remove_if(QList<T> &list, Test &&doomed) {
    if (list.isEmpty()) return 0;
    list.detach();
    const QList<T> before = list;
    QList<T> kept;
    for (const T &element : before) {
        const bool picked = doomed(element);
        if (before.isDetached()) fail("a list changed while it was being filtered");
        if (!picked) kept.append(element);
    }
    const qint64 count = list.size() - kept.size();
    list = std::move(kept);
    return count;
}
template <class T> nullable<T> value(const QList<T> &list, qint64 i) {
    return i < 0 || i >= list.size() ? nullable<T>{} : nullable<T>(list.at(i));
}
template <class T> T replace(QList<T> &list, qint64 i, const std::type_identity_t<T> &value) {
    check_index(i, list.size());
    return std::exchange(list[i], value);
}
template <class T> void move_item(QList<T> &list, qint64 from, qint64 to) {
    check_index(from, list.size());
    check_index(to, list.size());
    list.move(from, to);
}
/// Forgets a child and deletes it when control is back in the event loop.
template <class T> void remove_later(QList<Checked<T>> &list, qint64 i) {
    check_index(i, list.size());
    const Checked<T> gone = list.takeAt(i);
    if (gone.alive()) gone->deleteLater();
}

} // namespace cute
