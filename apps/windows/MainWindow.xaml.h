#pragma once
#include "MainWindow.g.h"

namespace winrt::Audnext::implementation {
struct MainWindow : MainWindowT<MainWindow> {
    MainWindow();

private:
    struct Request {
        uint64_t serial;
        std::string query;
        uint32_t offset;
    };
    struct Result {
        std::vector<std::string> rows;
        bool more{};
        bool failed{};
    };
    static constexpr uint32_t pageSize = 100;
    static Result search(AudShelf* shelf, Request const& request);
    void request(uint32_t offset);
    void display(Request const& request, Result const& result);

    uint64_t serial_{};
    uint32_t offset_{};
    bool smoke_{};
    std::mutex mutex_;
    std::condition_variable_any changed_;
    std::optional<Request> pending_;
    // Destroy first so all queue state outlives the worker.
    std::jthread worker_;
};
}

namespace winrt::Audnext::factory_implementation {
struct MainWindow : MainWindowT<MainWindow, implementation::MainWindow> {};
}
