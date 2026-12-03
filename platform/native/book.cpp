#include "hpts/engine.hpp"
#include <algorithm>
#include <charconv>
#include <cstring>
#include <stdexcept>

// Matching borrows the Rust callback and its context for one synchronous call.
struct Fill { std::uint64_t maker, order; std::int64_t price, quantity; };
using Authorize = int (*)(void*, const Fill*, std::size_t);

namespace {
struct Book final : hpts::DerivativesSettlement {
    hpts::Engine engine;
    void* context = nullptr;
    Authorize authorize = nullptr;
    Book() : engine(*this) {}

    bool accept(const hpts::Command&, const std::vector<hpts::Event>& events) override {
        std::vector<Fill> fills;
        for (const auto& event : events) {
            if (event.type != hpts::EventType::Trade) continue;
            std::uint64_t maker = 0;
            const auto& id = event.maker_account_id;
            const auto result = std::from_chars(id.data(), id.data() + id.size(), maker);
            if (result.ec != std::errc{} || result.ptr != id.data() + id.size())
                throw std::logic_error("invalid native account identifier");
            fills.push_back({maker, event.maker_order_id, event.price, event.quantity});
        }
        return authorize(context, fills.data(), fills.size()) == 1;
    }
};
} // namespace

extern "C" void* book_new() noexcept {
    try { return new Book; }
    catch (...) { return nullptr; }
}
extern "C" void book_delete(void* handle) noexcept { delete static_cast<Book*>(handle); }

extern "C" int book_command(void* handle, std::uint64_t command, std::uint64_t account,
    std::uint64_t order, std::int64_t qty, std::int64_t price, int cancel, int ioc,
    void* context, Authorize authorize, char* reason, std::size_t capacity) noexcept {
    try {
        auto& book = *static_cast<Book*>(handle);
        hpts::Command input;
        input.command_id = command;
        input.account_id = std::to_string(account);
        input.order_id = order;
        input.type = cancel ? hpts::CommandType::Cancel : hpts::CommandType::Submit;
        input.side = qty < 0 ? hpts::Side::Sell : hpts::Side::Buy;
        if (qty == INT64_MIN) return -1;
        input.quantity = qty < 0 ? -qty : qty;
        input.price = price;
        input.immediate_or_cancel = ioc != 0;
        book.context = context;
        book.authorize = authorize;
        const auto outcome = book.engine.process(input);
        book.context = nullptr;
        book.authorize = nullptr;
        if (!outcome.accepted && capacity > 0) {
            const auto n = std::min(capacity - 1, outcome.reason.size());
            std::memcpy(reason, outcome.reason.data(), n);
            reason[n] = '\0';
        }
        return outcome.accepted ? 1 : 0;
    } catch (...) { return -1; }
}
