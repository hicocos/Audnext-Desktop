#pragma once
#include "MainWindow.g.h"

namespace winrt::Audnext::implementation {
struct MainWindow : MainWindowT<MainWindow> {
    MainWindow();

private:
    enum class Action { Login, Restore, Forget, Offline, Page, Favorite, Logout, Thumbnail, Detail, Reopen, Play, Control, Poll,
                        Progress, Speed, Sync, Download, Chapter, SleepTimer, Skip, Panel };
    struct Request {
        Action action{Action::Page};
        uint64_t serial{};
        bool demo{};
        uint32_t section{};
        uint32_t options{};
        uint32_t index{};
        std::string query;
        std::string site;
        std::string user;
        std::string password;
        std::string item;
        bool save{};
        bool recent{};
        std::string operation;
        bool editing{};
        int32_t command{};
        int64_t at{};
        bool probe{};
        uint64_t proof{};
    };
    struct Row {
        std::string id;
        std::string title;
        std::string subtitle;
        int32_t favorite;
    };
    struct Chapter { std::string name; int64_t offset; };
    struct Album {
        std::string title, credits, summary, restriction;
        std::vector<uint8_t> artwork;
        int64_t duration{};
        std::vector<Chapter> chapters;
    };
    struct PanelCommand {std::string label,action,key,confirm,prompt,value; int64_t arg{};};
    struct PanelEntry { std::string key, title, info, detail; int64_t at{}; int flags{}; std::vector<PanelCommand> actions; };
    struct PanelData { std::string title, note, next; int flags{}; int64_t value{}; std::vector<PanelEntry> rows; std::vector<PanelCommand> actions; std::string navigate; };
    struct Result {
        PanelData panel;
        Album album;
        std::vector<uint8_t> png;
        AudStatus audio{};
        AudSkip rule{};
        AudSleep sleep{};
        AudProgress progress{};
        AudDownload download{};
        std::string downloadText;
        std::string progressText;
        std::vector<Row> rows;
        std::string error;
        std::string origin;
        bool more{};
        bool signedOut{};
        bool current{};
        bool advanced{};
    };

    static constexpr uint32_t pageSize = 100;
    static Result execute(AudReader* reader, AudShelf* shelf, Request& job);
    void enqueue(Request job);
    void login();
    void connect(uint64_t grant);
    void setupAccount();
    void setupLibrary();
    void renderLibrary(PanelData const& data);
    winrt::fire_and_forget performPanel(PanelCommand command);
    void closeLibrary();
    void updateBadge(PanelData const& data);
    int badgeDelay_{};
    bool announcementFirst_{};
    void requestPanel(std::string operation, std::string key={}, std::string value={}, int64_t arg=0);
    void displayPanel(Request const& job, Result const& result);
    static Result executePanel(AudReader* reader, Request const& job);
    winrt::fire_and_forget confirmLAN(bool reconnect);
    winrt::fire_and_forget chooseAccount(PanelData data);
    winrt::event_token networkToken_{};
    uint64_t lanGrant_{};
    std::string lanSite_;
    void openOffline();
    void logout();
    void showLogin(hstring const& message);
    void openBrowser(bool demo, bool offline = false);
    void request(uint32_t index, bool editing = false, bool fresh = false);
    int currentSection() const;
    void selectSection(int section);
    uint32_t filters_{};
    void clearPage();
    void selectionChanged();
    void favorite();
    void display(Request const& job, Result const& result);
    void checkOnline();
    winrt::fire_and_forget snapshot(std::wstring name);
    void setupPlayback();
    void setupListeningTools();
    void schedule(int32_t mode, uint32_t value = 0, bool quick = false);
    void saveSkip();
    void showRule(AudSkip rule);
    void showSleep(AudSleep sleep);
    hstring sleepLabel() const;
    AudSkip rule_{};
    AudSleep sleep_{};
    void setupTransport();
    void renderTransport();
    void clearTransport();
    void setCompact(bool value);
    void expandPlayer();
    void seekNow(int64_t target);
    bool activePlayer() const;
    void updateMediaKeys();
    void releaseMediaKeys();
    void remote(Windows::Media::SystemMediaTransportControlsButton button);
    Windows::Media::SystemMediaTransportControls mediaKeys_{nullptr};
    winrt::event_token mediaToken_{};
    int32_t mediaState_{};
    void changeProgress(Action action, int32_t choice = 0);
    void displayProgress(Result const& result);
    void displayDownload(Result const& result);
    void download(int32_t command);
    bool playable() const;
    AudDownload download_{};
    Microsoft::UI::Dispatching::DispatcherQueueTimer progressTimer_{nullptr};
    bool selectingSpeed_{};
    uint64_t conflictToken_{};
    static winrt::fire_and_forget showImage(Microsoft::UI::Xaml::Controls::Image image, std::vector<uint8_t> bytes);
    void openAlbum();
    void leaveAlbum();
    void audio(Action action, int32_t command = 0, int64_t at = 0);
    void jump(int64_t position);
    void displayAlbum(Result const& result);
    void renderStatus(AudStatus status);
    void checkPlayer(AudStatus status);
    void resetAlbum();
    void addRows();
    void loadCover(uint32_t row, uint64_t serial);
    static void copyAlbum(Result& result, AudReader* reader, AudAlbum* album);
    static Result media(AudReader* reader, Request const& job);
    std::vector<Microsoft::UI::Xaml::Controls::Image> covers_;
    std::vector<Microsoft::UI::Xaml::Controls::TextBlock> subtitles_;
    std::deque<Request> coversPending_;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer_{nullptr};
    Microsoft::UI::Dispatching::DispatcherQueueTimer scrub_{nullptr};
    AudStatus audio_{};
    Album album_;
    Album playing_;
    bool follows_{};
    bool compact_{};
    bool pinned_{true};
    bool maximized_{};
    bool scrubbingBar_{};
    Windows::Graphics::RectInt32 normalBounds_{};
    Windows::Graphics::PointInt32 miniPosition_{};
    bool hasPosition_{};
    bool leavingTest_{};
    bool backgroundQuery_{};
    bool searchPending_{};
    int32_t highlighted_{-1};
    bool moving_{};
    bool polling_{};
    int playerStep_{};
    uint64_t frames_{};

    uint64_t serial_{};
    uint32_t index_{};
    bool demo_{};
    bool offline_{};
    bool downloadSmoke_{};
    bool capturedTransfer_{};
    bool offlineSmoke_{};
    bool switching_{};
    bool busy_{};
    bool smoke_{};
    bool siteSmoke_{};
    bool rememberTest_{};
    bool restoreTest_{};
    bool clearedTest_{};
    int checkStep_{};
    std::vector<Row> rows_;
    std::mutex mutex_;
    std::condition_variable_any changed_;
    std::optional<Request> pending_;
    std::deque<Request> transportPending_;
    // Destroy first so all queue state outlives the worker.
    std::jthread worker_;
};
}

namespace winrt::Audnext::factory_implementation {
struct MainWindow : MainWindowT<MainWindow, implementation::MainWindow> {};
}
