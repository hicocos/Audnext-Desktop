#pragma once
#include "MainWindow.g.h"

namespace winrt::Audnext::implementation {
struct MainWindow : MainWindowT<MainWindow> {
    MainWindow();

private:
    enum class Action { Login, Page, Favorite, Logout };
    struct Request {
        Action action{Action::Page};
        uint64_t serial{};
        bool demo{};
        uint32_t section{};
        uint32_t index{};
        std::string query;
        std::string site;
        std::string user;
        std::string password;
        std::string item;
        bool save{};
        bool editing{};
    };
    struct Row {
        std::string id;
        std::string title;
        std::string subtitle;
        int32_t favorite;
    };
    struct Result {
        std::vector<Row> rows;
        std::string error;
        bool more{};
        bool signedOut{};
    };

    static constexpr uint32_t pageSize = 100;
    static Result execute(AudReader* reader, AudShelf* shelf, Request& job);
    void enqueue(Request job);
    void login();
    void logout();
    void showLogin(hstring const& message);
    void openBrowser(bool demo);
    void request(uint32_t index, bool editing = false);
    void clearPage();
    void selectionChanged();
    void favorite();
    void display(Request const& job, Result const& result);
    void checkOnline();

    uint64_t serial_{};
    uint32_t index_{};
    bool demo_{};
    bool switching_{};
    bool busy_{};
    bool smoke_{};
    bool siteSmoke_{};
    int checkStep_{};
    std::vector<Row> rows_;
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
