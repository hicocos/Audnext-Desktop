#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Windowing.h>
#include <winrt/Windows.Graphics.h>
#include <filesystem>
#include <fstream>
#include <winrt/Windows.Networking.Connectivity.h>
#if __has_include("MainWindow.g.cpp")
#include "MainWindow.g.cpp"
#endif

namespace winrt::Audnext::implementation {
using Microsoft::UI::Xaml::Visibility;

MainWindow::MainWindow() {
    InitializeComponent();
    // Size to the work area, leaving space for the taskbar at high DPI.
    using namespace Microsoft::UI::Windowing;
    auto window = AppWindow();
    // Use the same multi-size resource for the taskbar and both window modes.
    wchar_t module[32768]{};
    auto length = GetModuleFileNameW(nullptr, module, static_cast<DWORD>(std::size(module)));
    if (length && length < std::size(module)) {
        auto icon = std::filesystem::path(module).parent_path() / L"Audnext.ico";
        try { window.SetIcon(icon.wstring()); } catch (winrt::hresult_error const&) {}
    }
    auto area = DisplayArea::GetFromWindowId(window.Id(), DisplayAreaFallback::Primary).WorkArea();
    auto dpi = GetDpiForSystem();
    auto width = (std::min)(area.Width, MulDiv(1024, dpi, 96));
    auto height = (std::min)(area.Height, MulDiv(760, dpi, 96));
    window.MoveAndResize({area.X + (area.Width - width) / 2, area.Y + (area.Height - height) / 2, width, height});
    AlbumView().SizeChanged([this](auto&&, auto&& args) {
        sizeAlbum(args.NewSize().Width,args.NewSize().Height);
    });
    auto command = std::wstring_view(GetCommandLineW());
    updateSmoke_ = command.ends_with(L" --update-smoke");
    smoke_ = command.ends_with(L" --smoke");
    siteSmoke_ = command.ends_with(L" --site-smoke");
    downloadSmoke_ = command.ends_with(L" --download-smoke");
    offlineSmoke_ = command.ends_with(L" --offline-smoke");
    rememberTest_ = command.ends_with(L" --remember-smoke");
    restoreTest_ = command.ends_with(L" --restore-smoke");
    clearedTest_ = command.ends_with(L" --cleared-smoke");

    // One worker owns the reader, its refresh state, and every Rust page.
    // Only searches can supersede a queued search. Writes lock the controls.
    worker_ = std::jthread([this, weak = get_weak(), ui = BookList().DispatcherQueue()](std::stop_token stop) {
        winrt::init_apartment();
        std::unique_ptr<AudShelf, decltype(&aud_shelf_free)> shelf{nullptr, aud_shelf_free};
        std::unique_ptr<AudReader, decltype(&aud_reader_free)> reader{nullptr, aud_reader_free};
        constexpr size_t maxCovers = 4;
        size_t polls = 0;
        std::optional<uint64_t> homeTicket;
        while (!stop.stop_requested()) {
            if (homeTicket) {
                const auto state = aud_reader_home_status(reader.get());
                if (state == 2) {
                    ui.TryEnqueue([weak, serial = *homeTicket] {
                        if (auto w = weak.get(); w && w->serial_ == serial && !w->busy_ &&
                            !w->backgroundHidden() && w->currentSection() == AUD_HOME && w->ReloadButton().IsEnabled() &&
                            w->BrowserView().Visibility() == Visibility::Visible && w->LibraryOverlay().Visibility() != Visibility::Visible)
                            w->request(0, false, false, 32, true);
                    });
                }
                if (state != 1) homeTicket.reset();
            }
            std::unique_lock lock{mutex_};
            auto ready = [this] {
                return !transportPending_.empty() || pending_.has_value() || !coversPending_.empty() ||
                    presencePending_.has_value();
            };
            // Only wake early while a second home section is in flight.
            if (homeTicket) {
                if (!changed_.wait_for(lock, stop, std::chrono::milliseconds(100), ready)) continue;
            } else if (!changed_.wait(lock, stop, ready)) break;
            if (presencePending_.has_value() && transportPending_.empty()) {
                const bool visible = *presencePending_;
                presencePending_.reset();
                lock.unlock();
                if (reader) aud_reader_presence(reader.get(), AUD_PLATFORM_WINDOWS, visible ? 1 : 0);
                continue;
            }
            // Keep the debounced search visible to both timers. A playback
            // control can run ahead of it, but only a new query replaces it.
            if (transportPending_.empty() && pending_ && pending_->editing && !pending_->demo) {
                auto ticket = pending_->serial;
                // The deadline belongs to this keystroke. A transport command
                // must not restart the search delay on every wake-up.
                const auto due = pending_->searchDue;
                if (changed_.wait_until(lock, stop, due, [this, ticket] {
                    return !transportPending_.empty() || !pending_ || pending_->serial != ticket;
                })) continue;
            }
            bool transport = !transportPending_.empty();
            if (!transport && !pending_) {
                // Fill the four image slots for every view, prioritizing
                // visible rows. Poll them in turn, yielding to player input.
                auto& queue=coversPending_;
                auto active=std::count_if(queue.begin(),queue.end(),[](auto const& r){ return r.proof!=0; });
                auto next=queue.end();
                if (static_cast<size_t>(active)<maxCovers) {
                    for (auto it=queue.begin();it!=queue.end();++it)
                        if (!it->proof && (next==queue.end() || it->coverRank<next->coverRank)) next=it;
                }
                if (next==queue.end()) next=std::find_if(queue.begin(),queue.end(),[](auto const& r){ return r.proof!=0; });
                if (next!=queue.end() && next!=queue.begin()) std::rotate(queue.begin(),next,next+1);
            }
            auto job = transport ? std::move(transportPending_.front()) :
                pending_ ? std::move(*pending_) : std::move(coversPending_.front());
            if (transport) transportPending_.pop_front();
            else if (pending_) pending_.reset();
            else coversPending_.pop_front();
            lock.unlock();
            if (stop.stop_requested()) break;
            if (job.demo && job.action == Action::Page && !shelf) shelf.reset(aud_shelf_demo(100000));
            if ((job.action <= Action::Offline || job.action == Action::Panel) && !reader) reader.reset(aud_reader_new());
            if (reader && job.action==Action::Page && job.section==AUD_HOME && !job.demo &&
                job.index==0 && (job.options & 8)==0 && job.query.empty()) {
                Request local;
                local.operation="home.preview";
                auto preview=executePanel(reader.get(),local).panel;
                if (!preview.note.empty()) {
                    ui.TryEnqueue([weak, serial=job.serial, preview=std::move(preview)] {
                        if (auto window=weak.get(); window && window->serial_==serial &&
                            window->BrowserView().Visibility()==Visibility::Visible &&
                            window->currentSection()==AUD_HOME) {
                            if (window->rows_.empty()) window->waitForShelf(winrt::to_hstring(preview.note));
                            if (!preview.title.empty()) window->Status().Text(winrt::to_hstring(preview.title));
                        }
                    });
                }
            }
            if (reader && job.action == Action::Thumbnail && !job.proof)
                job.proof = job.operation=="identity" ? 1 : aud_reader_request_thumbnail(reader.get(),job.item.c_str());
            auto result = execute(reader.get(), shelf.get(), job);
            if (job.action == Action::Page && job.section == AUD_HOME && !job.demo && result.error.empty())
                homeTicket = job.serial;
            else if (job.action == Action::Page || job.action == Action::Logout)
                homeTicket.reset();
            if (job.action == Action::Panel && job.operation == "access.cancel") continue;
            if (job.action==Action::Panel && result.panel.navigate=="layout") {
                // The new grid density invalidates the reader's thumbnail
                // tickets. A stale poll cannot stand in for the new image.
                lock.lock();
                std::erase_if(coversPending_,[&](auto const& queued){
                    return queued.serial==job.serial && queued.operation!="identity";
                });
                lock.unlock();
            }
            if (result.imagePending) {
                // Yield to transport and navigation while the authorized GET
                // is in flight. A newer page supersedes all its thumbnails.
                lock.lock();
                // A passive status poll must not swallow the outstanding
                // account read or an image belonging to the same page.
                if (pending_ && pending_->serial!=job.serial) continue;
                coversPending_.push_back(std::move(job));
                const auto active=static_cast<size_t>(std::count_if(coversPending_.begin(),coversPending_.end(),
                    [](auto const& r){ return r.proof!=0; }));
                if (active<maxCovers && active<coversPending_.size()) continue;
                if (++polls<active) continue;
                polls=0;
                changed_.wait_for(lock, stop, std::chrono::milliseconds(16), [this] {
                    return !transportPending_.empty() || pending_.has_value();
                });
                continue;
            }
            if (reader && !job.demo && (job.action==Action::Page || job.action==Action::Panel))
                result.style=aud_reader_display(reader.get());
            if (reader && !job.demo && (job.action==Action::Page ||
                (job.action==Action::Panel && (job.operation=="mini" || job.operation.starts_with("mini.")))))
                result.miniOptions=aud_reader_mini_options(reader.get());
            if (reader && !job.demo && (job.action==Action::Page || job.action==Action::Panel ||
                job.action==Action::SleepTimer || job.action==Action::Display))
                result.timerOptions=aud_reader_timer_options(reader.get());
            if (reader && !job.demo && result.error.empty() && aud_reader_active(reader.get()) &&
                ((job.action==Action::Page && job.section==AUD_HOME) ||
                 (job.action==Action::Panel && job.operation.starts_with("home.")))) {
                Request links;
                links.operation="home.links";
                result.homeLinks=executePanel(reader.get(),links).panel.actions;
            }
            // Poll for queue transitions and system media keys while hidden.
            // End, error and automatic advancement still use the full update.
            job.backgroundPoll = job.backgroundPoll && result.error.empty() && !result.signedOut &&
                !result.advanced && !result.jacketRevision && result.audio.state>=1 && result.audio.state<=3;
            if (reader && !job.backgroundPoll && !job.demo && !result.signedOut && job.action>Action::Offline &&
                job.action!=Action::Thumbnail && job.action!=Action::Display && job.action!=Action::Logout) {
                const auto tools=aud_reader_listening_tools(reader.get());
                result.listening=ListeningTools{tools.effect ? tools.effect:"",tools.fast!=0,tools.intro,tools.outro};
                const auto pins=aud_reader_bookmark_times(reader.get());
                result.pins.emplace();
                if (pins.times && pins.count<=512) result.pins->assign(pins.times,pins.times+pins.count);
            }
            if (reader && job.action == Action::Progress && !job.item.empty()) {
                std::unique_ptr<AudAlbum, decltype(&aud_album_free)> update{
                    aud_reader_poll_album(reader.get(), nullptr), aud_album_free};
                if (update && job.item == aud_album_text(update.get(), 4))
                    copyAlbum(result, reader.get(), update.get());
            }
            if (reader && !job.backgroundPoll && aud_reader_active(reader.get()) && job.action != Action::Thumbnail &&
                job.action != Action::Display && job.action != Action::Sound &&
                job.action > Action::Offline) {
                if (job.action != Action::Poll && job.action != Action::Volume) {
                    result.progress = aud_reader_progress(reader.get(), 1);
                    if (result.progress.state >= 0) result.progressText = aud_reader_progress_text(reader.get());
                }
                result.sleep = aud_reader_sleep(reader.get());
                result.volume = aud_reader_volume(reader.get());
                result.selectionRate=aud_reader_rate(reader.get(),0);
                result.transportRate=aud_reader_rate(reader.get(),1);
                result.repeat = aud_reader_repeat(reader.get());
                result.queue = aud_reader_queue(reader.get());
                result.queueHasMore = aud_reader_queue_has_more(reader.get()) != 0;
                result.jumpSeconds = aud_reader_jump_seconds(reader.get());
                result.heart = aud_reader_heart(reader.get());
                result.substituted = aud_reader_substituted(reader.get()) != 0;
                result.delivery = aud_reader_delivery(reader.get());
                result.canStream = aud_reader_can_stream(reader.get()) != 0;
                result.publicMetadata = aud_reader_media_public(reader.get()) != 0;
                if (job.action == Action::Detail || job.action == Action::Reopen ||
                    (job.action == Action::Skip && !job.proof) || job.action == Action::Progress)
                    result.rule = aud_reader_skip(reader.get());
                // Action::Progress already refreshes the download catalog every second.
                if (job.action!=Action::Poll || result.advanced) {
                    result.download = aud_reader_download_state(reader.get());
                    if (result.download.state >= 0) {
                        result.downloadText=aud_reader_download_text(reader.get());
                        result.downloadTitle=aud_reader_download_line(reader.get(),0);
                        result.downloadCaption=aud_reader_download_line(reader.get(),1);
                    }
                }
            }
            if (reader && job.action == Action::Progress)
                result.homeReady = aud_reader_home_status(reader.get()) == 2;
            if (reader && job.action == Action::Progress && !aud_reader_active(reader.get())) {
                result.signedOut = true;
                result.error = "会话已失效，请重新登录";
            }
            if (job.action == Action::Logout || result.signedOut) {
                shelf.reset();
                reader.reset();
            }
            if (!ui.TryEnqueue([weak, job = std::move(job), result = std::move(result)] {
                if (auto window = weak.get()) window->display(job, result);
            })) break;
        }
        reader.reset();
        shelf.reset();
        winrt::uninit_apartment();
    });

    // Restore on the reader's existing worker while WinUI wires up the
    // controls. The dispatcher applies the reply after window construction.
    const bool backgroundSmoke = command.ends_with(L" --background-smoke");
    if (!backgroundSmoke && !updateSmoke_ && !smoke_ && !offlineSmoke_ &&
        !siteSmoke_ && !downloadSmoke_ && !rememberTest_) {
        busy_ = true;
        Request job;
        job.action = Action::Restore;
        enqueue(std::move(job));
    }

    Closed([this](auto&&, auto&&) {
        closeBackground();
        if (update_.timer) update_.timer.Stop();
        discardFeature();
        closeGlass();
        releaseMediaKeys();
        if (networkToken_.value) Windows::Networking::Connectivity::NetworkInformation::NetworkStatusChanged(networkToken_);
        volumeTask_.Stop();
        volumePreview_.Stop();
        rateTask_.Stop();
        progressTimer_.Stop();
        timer_.Stop();
        scrub_.Stop();
        // An outstanding search must not keep Quit waiting for the site.
        // Writes and any in-progress credential rotation still finish.
        if (pageRequest_) aud_page_request_cancel(pageRequest_.get());
        worker_.request_stop();
        if (worker_.joinable()) worker_.join();
    });
    setupPlayback();
    setupTransport();
    setupBackground();
    setupListeningTools();
    setupMixer();
    setupCaptions();
    setupShortcuts();
    setupAccount();
    setupLibrary();
    setupShelf();
    setupGlass();
    setupFinder();
    SignIn().Click([this](auto&&, auto&&) { login(); });
    OfflineButton().Click([this](auto&&, auto&&) { openOffline(); });
    ForgetLogin().Click([this](auto&&, auto&&) {
        if (busy_) return;
        busy_ = true;
        showLogin(L"正在清除自动登录…");
        Request job;
        job.action = Action::Forget;
        enqueue(std::move(job));
    });
    SiteBox().KeyDown([this](auto&&, auto&& args) {
        if (args.Key() == Windows::System::VirtualKey::Enter) {
            args.Handled(true);
            AccountBox().Focus(Microsoft::UI::Xaml::FocusState::Keyboard);
        }
    });
    AccountBox().KeyDown([this](auto&&, auto&& args) {
        if (args.Key() == Windows::System::VirtualKey::Enter) {
            args.Handled(true);
            PasswordInput().Focus(Microsoft::UI::Xaml::FocusState::Keyboard);
        }
    });
    PasswordInput().KeyDown([this](auto&&, auto&& args) {
        if (args.Key() == Windows::System::VirtualKey::Enter) {
            args.Handled(true);
            login();
        }
    });
    StartHelp().Click([this](auto&&, auto&&) { requestPanel("about.start"); });
    SignOut().Click([this](auto&&, auto&&) { logout(); });
    auto destination = [this](auto const& button, int section) {
        button.Click([this,section](auto&&,auto&&) {
            if (!busy_ && !demo_ && !offline_) selectSection(section);
        });
    };
    destination(NavHome(),AUD_HOME);
    destination(NavCatalog(),AUD_CATALOG);
    destination(NavShelf(),AUD_SHELF);
    destination(NavListening(),AUD_LISTENING);
    destination(NavDownloads(),AUD_DOWNLOADS);
    AllNotes().Click([this](auto&&,auto&&){ requestPanel("notebook"); });
    ListeningLog().Click([this](auto&&,auto&&){ requestPanel(offline_ ? "local.days" : "recent",{},{},offline_ ? 30 : 0); });
    watchSearch(SearchBox(),[this]{ editSearch(); });
    BookList().SelectionChanged([this](auto&&, auto&&) { selectionChanged(); });
    FavoriteButton().Click([this](auto&&, auto&&) { favorite(); });
    Previous().Click([this](auto&&, auto&&) { if (index_ > 0) request(index_ - 1); });
    Next().Click([this](auto&&, auto&&) { request(index_ + 1); });
    ReloadButton().Click([this](auto&&, auto&&) { request(0, false, true); });
    if (backgroundSmoke) {
        showLogin(L"");
    } else if (updateSmoke_) {
        if (!GetEnvironmentVariableW(L"AUDNEXT_TEST_RENDER", nullptr, 0)) ExitProcess(233);
        showLogin(L"");
        setupUpdates();
    } else if (smoke_) {
        openBrowser(true);
    } else if (offlineSmoke_) {
        if (!GetEnvironmentVariableW(L"AUDNEXT_SMOKE_PORT", nullptr, 0)) ExitProcess(63);
        snapshot(L"login");
    } else if (siteSmoke_ || downloadSmoke_ || rememberTest_) {
        wchar_t port[6]{};
        auto length = GetEnvironmentVariableW(L"AUDNEXT_SMOKE_PORT", port, 6);
        if (!length || length > 5 || std::wstring_view(port).find_first_not_of(L"0123456789") != std::wstring_view::npos) {
            ExitProcess(2);
        }
        SiteBox().Text(std::wstring(L"https://127.0.0.1:") + port);
        AccountBox().Text(L"fixture-reader");
        PasswordInput().Password(L"fixture-password");
        RememberLogin().IsChecked(rememberTest_);
        if (downloadSmoke_) openAccess();
        else login();
    } else {
        showLogin(L"正在检查自动登录…");
        if (!restoreTest_ && !clearedTest_) setupUpdates();
    }
}

void MainWindow::enqueue(Request job) {
    {
        std::lock_guard lock{mutex_};
        if ((job.action == Action::Favorite && job.section==AUD_CATALOG) ||
            (job.action == Action::Detail && job.command == 2) ||
            job.action == Action::Control || job.action == Action::Speed ||
            job.action == Action::Skip || job.action == Action::ReadSkip ||
            job.action == Action::Sync || job.action == Action::SleepTimer || job.action == Action::Panel || job.action == Action::Like ||
            job.action == Action::Volume || job.action == Action::Repeat || job.action == Action::Captions || job.action == Action::Display ||
            job.action == Action::Sound || job.action == Action::Hints) {
            job.serial = serial_;
            if (job.action == Action::Volume && !transportPending_.empty() &&
                transportPending_.back().action == Action::Volume) transportPending_.pop_back();
            transportPending_.push_back(std::move(job));
        } else {
            job.serial = ++serial_;
            if (pageRequest_) aud_page_request_cancel(pageRequest_.get());
            pageRequest_.reset();
            if (job.action == Action::Page && !job.demo) {
                pageRequest_.reset(aud_page_request_new(), aud_page_request_free);
                job.pageRequest = pageRequest_;
                job.searchDue = std::chrono::steady_clock::now() +
                    std::chrono::milliseconds(job.section == AUD_DOWNLOADS ? 60 : 180);
            }
            coversPending_.clear();
            pending_ = std::move(job);
        }
    }
    changed_.notify_one();
}

void MainWindow::login() {
    if (busy_) return;
    auto address = winrt::to_string(SiteBox().Text());
    using Microsoft::UI::Xaml::FocusState;
    if (address.empty() || AccountBox().Text().empty() || PasswordInput().Password().empty()) {
        LoginStatus().Text(address.empty() ? L"请填写站点地址" : AccountBox().Text().empty() ? L"请填写账号" : L"请填写密码");
        if (address.empty()) SiteBox().Focus(FocusState::Programmatic);
        else if (AccountBox().Text().empty()) AccountBox().Focus(FocusState::Programmatic);
        else PasswordInput().Focus(FocusState::Programmatic);
        return;
    }
    if (address.starts_with("http://")) {
        if (!lanGrant_ || address != lanSite_ || lanGrant_ != aud_network_generation()) {
            confirmLAN(false);
            return;
        }
        connect(lanGrant_);
    } else connect(0);
}
void MainWindow::connect(uint64_t grant) {
    if (busy_) return;
    Request job;
    job.action = Action::Login;
    if (grant) RememberLogin().IsChecked(false);
    job.save = RememberLogin().IsChecked().Value();
    job.recent = SaveAccount().IsChecked().Value();
    job.proof = grant;
    SaveAccount().IsEnabled(false);
    RecentLogin().IsEnabled(false);
    job.site = winrt::to_string(SiteBox().Text());
    job.user = winrt::to_string(AccountBox().Text());
    job.password = winrt::to_string(PasswordInput().Password());
    PasswordInput().Password(L"");
    if (job.site.empty() || job.user.empty() || job.password.empty() ||
        job.site.find('\0') != std::string::npos || job.user.find('\0') != std::string::npos || job.password.find('\0') != std::string::npos) {
        showLogin(L"请填写有效的站点地址、账号和密码");
        return;
    }
    busy_ = true;
    SiteBox().IsEnabled(false);
    AccountBox().IsEnabled(false);
    PasswordInput().IsEnabled(false);
    SignIn().IsEnabled(false);
    RememberLogin().IsEnabled(false);
    ForgetLogin().IsEnabled(false);
    OfflineButton().IsEnabled(false);
    StartHelp().IsEnabled(false);
    AccountAccess().IsEnabled(false);
    LoginStatus().Text(L"正在连接站点…");
    enqueue(std::move(job));
}

void MainWindow::openOffline() {
    if (busy_) return;
    busy_ = true;
    showLogin(L"正在打开本机下载…");
    Request job;
    job.action = Action::Offline;
    enqueue(std::move(job));
}

void MainWindow::showLogin(hstring const& message) {
    dismissSound();
    showListening({});
    hideHistory();
    contributor_.reset();
    searchOrigin_.reset();
    returning_.reset();
    composing_=nullptr;
    beforeComposition_=L"";
    focusResults_=false;
    downloadsEdited_ = false;
    recordsEdited_ = false;
    miniLoaded_=false;
    singleLine_=false;
    pinned_=miniLights_=true;
    applyStyle({0,100,124,0,1},false);
    showTimerOptions({30,4,0});
    closeLibrary();
    volumeTask_.Stop();
    previewVolume(-1);
    rateTask_.Stop();
    rateWriting_=false;
    RateOptions().Hide();
    showRates({},{});
    VolumeOptions().Hide();
    RepeatOptions().Hide();
    showMixer({100,0,0},{});
    clearTransport();
    resetAlbum();
    progressTimer_.Stop();
    SyncPanel().Visibility(Visibility::Collapsed);
    SyncText().Text(L"");
    conflictToken_ = 0;
    switching_ = true;
    BrowserView().Visibility(Visibility::Collapsed);
    LoginView().Visibility(Visibility::Visible);
    clearPage();
    identityLoaded_=false;
    AccountPortrait().Source(nullptr);
    AccountFallback().Visibility(Visibility::Visible);
    AccountLabel().Text(L"");
    desk::label(ProfileButton(),L"账号中心");
    Microsoft::UI::Xaml::Controls::ToolTipService::SetToolTip(ProfileButton(),nullptr);
    ScopeLabel().Text(L"全部书库");
    desk::label(ScopeButton(),L"选择书库范围");
    DownloadTab().Text(L"本机下载");
    InboxBadge().Text(L"消息");
    NoticeDot().Visibility(Visibility::Collapsed);
    SearchBox().Text(L"");
    PasswordInput().Password(L"");
    LoginStatus().Text(message);
    RememberLogin().IsEnabled(!busy_);
    RecentLogin().IsEnabled(!busy_);
    SaveAccount().IsEnabled(!busy_);
    ForgetLogin().Visibility(Visibility::Collapsed);
    ForgetLogin().IsEnabled(!busy_);
    SiteBox().IsEnabled(!busy_);
    AccountBox().IsEnabled(!busy_);
    PasswordInput().IsEnabled(!busy_);
    SignIn().IsEnabled(!busy_);
    OfflineButton().IsEnabled(!busy_);
    StartHelp().IsEnabled(!busy_);
    AccountAccess().IsEnabled(!busy_);
    switching_ = false;
}

void MainWindow::logout() {
    if (busy_) return;
    busy_ = true;
    showLogin(L"正在退出…");
    Request job;
    job.action = Action::Logout;
    enqueue(std::move(job));
}

void MainWindow::openBrowser(bool demo, bool offline) {
    hideHistory();
    contributor_.reset();
    searchOrigin_.reset();
    returning_.reset();
    focusResults_=false;
    switching_ = true;
    searchPending_ = false;
    composing_=nullptr;
    beforeComposition_=L"";
    demo_ = demo;
    offline_ = offline;
    DiscoverButton().Visibility(demo || offline ? Visibility::Collapsed : Visibility::Visible);
    ReadingTools().Visibility(demo ? Visibility::Collapsed : Visibility::Visible);
    InboxButton().Visibility(demo || offline ? Visibility::Collapsed : Visibility::Visible);
    InboxBadge().Text(L"消息");
    NoticeDot().Visibility(Visibility::Collapsed);
    badgeDelay_ = 0;
    announcementFirst_ = false;
    ProfileButton().Visibility(demo || offline ? Visibility::Collapsed : Visibility::Visible);
    AccountButton().Visibility(demo || offline ? Visibility::Collapsed : Visibility::Visible);
    LanButton().Visibility(!demo && !offline && winrt::to_string(SiteBox().Text()).starts_with("http://") ? Visibility::Visible : Visibility::Collapsed);
    LanStatus().Text(L"未加密 · 暂停");
    if (!demo) progressTimer_.Start();
    busy_ = false;
    LoginView().Visibility(Visibility::Collapsed);
    BrowserView().Visibility(Visibility::Visible);
    LayoutButton().Visibility(demo ? Visibility::Collapsed : Visibility::Visible);
    Heading().Text(demo ? L"示例书架" : offline ? L"离线书架" : L"我的书架");
    AccountLabel().Text(demo || offline ? hstring{} : AccountBox().Text().empty() ? hstring(L"账号中心") : AccountBox().Text());
    AllNotes().Visibility(demo ? Visibility::Collapsed : Visibility::Visible);
    ListeningLog().Visibility(demo ? Visibility::Collapsed : Visibility::Visible);
    PasswordInput().Password(L"");
    AccountBox().Text(L"");
    ExitLabel().Text(demo || offline ? L"返回登录" : L"退出登录");
    desk::label(SignOut(),ExitLabel().Text());
    layoutRail(true);
    Sections().Visibility(demo || offline ? Visibility::Collapsed : Visibility::Visible);
    filters_ = 0;
    localFilter_ = localOrder_ = 0;
    searchMode_=0;
    OrderBar().Visibility(Visibility::Collapsed);
    ScopeButton().Visibility(demo || offline ? Visibility::Collapsed : Visibility::Visible);
    ScopeLabel().Text(L"全部书库");
    ListShortcut().Visibility(demo ? Visibility::Collapsed : Visibility::Visible);
    AudioFavorites().Visibility(Visibility::Collapsed);
    ReadingLabel().Text(update_.prompt ? L"我的收听 · 更新" : L"我的收听");
    selectSection(offline ? AUD_DOWNLOADS : demo ? AUD_SHELF : AUD_HOME);
    DownloadTab().Text(L"本机下载");
    SearchBox().PlaceholderText(demo ? L"搜索书名或作者" : offline ? L"搜索本机书名、作者、演播或系列" : L"搜书名、作者或粘贴书籍链接");
    SearchBox().Text(smoke_ ? L"森林" : L"");
    switching_ = false;
    request(0);
}

void MainWindow::clearPage() {
    clearSelectionPreview();
    unlinkShelfCover();
    readingShelf_.Stop();
    ShelfProgress().IsActive(false);
    EmptyTitle().Text(L"");
    pageToken_=0;
    people_=0;
    BookList().IsHitTestVisible(true);
    BookGrid().IsHitTestVisible(true);
    rows_.clear();
    actions_.clear();
    covers_.clear();
    placeholders_.clear();
    discardFeature();
    featured_.reset();
    listening_.clear();
    arrivals_.clear();
    series_.clear();
    HomeHeading().Visibility(Visibility::Collapsed);
    ContinuePanel().Visibility(Visibility::Collapsed);
    showHomeLinks({});
    ContinueCover().Source(nullptr);
    ContinueTitle().Text(L"");
    ContinueSubtitle().Text(L"");
    desk::label(ContinuePlay(),L"继续收听");
    desk::label(PlaySelected(),L"播放或续听选中的专辑 (Ctrl+Enter)");
    localRows_.clear();
    localRefreshIn_ = 0;
    EmptyPanel().Visibility(Visibility::Collapsed);
    setSearchArt(false);
    EmptyText().Text(L"");
    DetailButton().Visibility(Visibility::Collapsed);
    PlaySelected().Visibility(Visibility::Collapsed);
    LayoutButton().IsEnabled(false);
    DensityButton().IsEnabled(false);
    BookList().ItemsSource(nullptr);
    BookGrid().ItemsSource(nullptr);
    Previous().IsEnabled(false);
    Next().IsEnabled(false);
    FavoriteButton().Visibility(Visibility::Collapsed);
    ReloadButton().IsEnabled(false);
    Status().Text(L"");
}

void MainWindow::selectSection(int section) {
    if (section < 0 || section > discoverSection) return;
    section_ = section;
    queueGlass();
    const auto ordinary = desk::style(L"NavAction");
    const auto selected = desk::style(L"NavSelected");
    int index = 0;
    for (auto const& button : {NavShelf(), NavListening(), NavCatalog(), NavDownloads(), NavHome(), DiscoverButton()}) {
        const bool active = index++ == section;
        button.Style(active ? selected : ordinary);
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetItemStatus(button, active ? L"已选中" : L"");
    }
    moveGlassSelection(true);
    if (switching_ || busy_ || demo_ || offline_ || BrowserView().Visibility()!=Visibility::Visible) return;
    hideHistory();
    contributor_.reset();
    searchOrigin_.reset();
    focusResults_=false;
    switching_ = true;
    searchMode_ = 0;
    if (section==discoverSection) discoverTab_=0;
    SearchBox().Text(L"");
    switching_ = false;
    request(0);
}

void MainWindow::request(uint32_t index, bool editing, bool fresh, uint32_t order, bool preserve) {
    if (busy_) return;
    Request job;
    job.preserve=preserve;
    job.returning=std::move(returning_);
    returning_.reset();
    if (job.returning) job.item=job.returning->book;
    hideHistory();
    ReturnSearch().Visibility(searchOrigin_ && !contributor_ ? Visibility::Visible : Visibility::Collapsed);
    if (preserve) {
        int selected=selectedBook();
        if (selected>=0 && static_cast<size_t>(selected)<rows_.size()) job.item=rows_[selected].id;
        if (!job.returning && currentSection()==AUD_HOME)
            job.returning=originHere();
        BookList().IsHitTestVisible(false);
        BookGrid().IsHitTestVisible(false);
        DetailButton().Visibility(Visibility::Collapsed);
        PlaySelected().Visibility(Visibility::Collapsed);
        FavoriteButton().Visibility(Visibility::Collapsed);
        ReloadButton().IsEnabled(false);
        Previous().IsEnabled(false);
        Next().IsEnabled(false);
    } else {
        clearPage();
        readingShelf_.Interval(std::chrono::milliseconds(editing ? 380 : 210));
        readingShelf_.Start();
    }
    job.demo = demo_;
    job.section = static_cast<uint32_t>(currentSection());
    const bool records=job.section==AUD_LISTENING;
    TransferButton().Visibility(!demo_ && (job.section == AUD_DOWNLOADS || records) ? Visibility::Visible : Visibility::Collapsed);
    TransferButton().Content(winrt::box_value(hstring(records ? L"管理记录" : L"下载管理")));
    Microsoft::UI::Xaml::Controls::ToolTipService::SetToolTip(TransferButton(), winrt::box_value(hstring(records ?
        L"查看在听和已听完的书目，管理账号的最近收听记录" : L"暂停、续传、优先下载和更新离线许可")));
    searchControls();
    if (!demo_ && !offline_) {
        const wchar_t* labels[]{L"专辑收藏", L"在听", L"书库", L"本机下载", L"首页"};
        Heading().Text(discovering() ? L"发现":labels[job.section < 5 ? job.section : 0]);
    }
    if (contributor_) Heading().Text(L"作品");
    else if (searchOrigin_) Heading().Text(job.section==AUD_DOWNLOADS ? L"本机搜索" : L"搜索");
    else if (offline_) Heading().Text(L"离线书架");
    if (job.section != AUD_CATALOG) OrderBar().Visibility(Visibility::Collapsed);
    OrderBar().IsHitTestVisible(false);
    LocalFilter().IsEnabled(false);
    LocalOrder().IsEnabled(false);
    job.options = (job.section == AUD_CATALOG ? filters_ | order | searchMode_ :
        job.section == AUD_DOWNLOADS ? localFilter_ | order : order & 1024u) | (fresh ? 8 : 0);
    if (discovering() && !searchMode_)
        job.options=(discoverTab_==1 ? AUD_DISCOVER_NEW:AUD_DISCOVER_MIX) | (fresh ? 8u:0u);
    job.index = index;
    if (job.returning && index && job.section!=AUD_DOWNLOADS) job.options |= AUD_RETURN_PAGE;
    if (contributor_) { job.person=contributor_->id; job.personMode=contributor_->mode; }
    job.query = winrt::to_string(SearchBox().Text());
    job.editing = editing;
    Status().Text(waitingText());
    enqueue(std::move(job));
}

void MainWindow::selectionChanged() {
    prioritizeCovers();
    reflectSelection();
    auto i = selectedBook();
    const bool resume=!demo_ && !people_ && i>=0 && static_cast<size_t>(i)<rows_.size() &&
                      rows_[i].quickPlay;
    if (resume) {
        const bool current = isCurrent(rows_[i].id);
        const bool pause = current && audio_.state != 3;
        SelectedLabel().Text(pause ? L"暂停" : current || rows_[i].progress > 0 ? L"继续听" : L"播放");
        SelectedGlyph().UriSource(desk::symbol(pause ? L"pause-fill" : L"play-fill"));
        desk::label(PlaySelected(),SelectedLabel().Text()+L" · "+winrt::to_hstring(rows_[i].title)+L" (Ctrl+Enter)");
    }
    for (size_t row = 0; row < actions_.size(); ++row) revealPlay(row);
    PlaySelected().Visibility(resume ? Visibility::Visible : Visibility::Collapsed);
    const bool pending=currentSection()==AUD_DOWNLOADS && i>=0 && static_cast<size_t>(i)<rows_.size() && !rows_[i].local.resolved;
    DetailButton().Content(winrt::box_value(hstring(pending ? L"管理下载":currentSection()==AUD_CATALOG ? L"详情" : L"专辑详情")));
    DetailButton().Visibility(!demo_ && !people_ && i >= 0 && static_cast<size_t>(i) < rows_.size() ?
                              Visibility::Visible : Visibility::Collapsed);
    if (i < 0 || static_cast<size_t>(i) >= rows_.size() || rows_[i].favorite < 0) {
        FavoriteButton().Visibility(Visibility::Collapsed);
        return;
    }
    FavoriteGlyph().UriSource(desk::symbol(rows_[i].favorite ? L"heart-fill" : L"heart"));
    FavoriteLabel().Text(rows_[i].favorite ? L"取消收藏" : L"加入收藏");
    desk::label(FavoriteButton(),FavoriteLabel().Text());
    FavoriteButton().Visibility(Visibility::Visible);
}

void MainWindow::favorite() {
    auto i = selectedBook();
    if (busy_ || !ReloadButton().IsEnabled() || i < 0 || static_cast<size_t>(i) >= rows_.size() || rows_[i].favorite < 0) return;
    Request job;
    job.action = Action::Favorite;
    job.item = rows_[i].id;
    job.save = !rows_[i].favorite;
    job.section = static_cast<uint32_t>(currentSection());
    job.index = job.section == AUD_SHELF ? 0 : index_;
    job.query = winrt::to_string(SearchBox().Text());
    busy_ = true;
    Sections().IsHitTestVisible(false);
    SignOut().IsEnabled(false);
    if (job.section==AUD_CATALOG) {
        job.priorStatus=winrt::to_string(Status().Text());
        hideHistory();
        FavoriteButton().IsEnabled(false);
    } else {
        SearchBox().IsEnabled(false);
        clearPage();
    }
    Status().Text(L"正在更新收藏…");
    enqueue(std::move(job));
}

MainWindow::Result MainWindow::execute(AudReader* reader, AudShelf* shelf, Request& job) {
    Result result;
    auto fail = [&]() {
        result.error = aud_reader_error(reader);
        result.signedOut = !aud_reader_active(reader);
    };
    if (job.action == Action::Display) {
        if (!aud_reader_remember_display(reader,job.command,job.index)) fail();
        return result;
    }
    if (job.action == Action::Captions) return executeCaption(reader, job);
    if (job.action == Action::Volume || job.action == Action::Repeat) {
        if (job.action == Action::Volume && !aud_reader_set_volume(reader,job.index,job.save)) fail();
        if (job.action == Action::Repeat && !aud_reader_set_repeat(reader,job.at,job.end,job.index)) fail();
        return result;
    }
    if (job.action == Action::Like) {
        if (!aud_reader_like(reader,job.proof,job.save)) fail();
        return result;
    }
    if (job.action == Action::Sound || job.action == Action::Hints) return executePanel(reader,job);
    if (job.action == Action::Panel) {
        if (job.item.find('\0')!=std::string::npos || job.query.find('\0')!=std::string::npos)
            result.error="输入包含无效字符";
        else result = executePanel(reader, job);
        if (job.operation.starts_with("access.") || job.operation=="account.password" || job.operation=="account.telegram.bind" || job.operation=="account.email.verify" || job.operation=="points.preview" || job.operation=="export.save" || job.operation.ends_with(".verified")) {
            SecureZeroMemory(job.item.data(),job.item.size());
            SecureZeroMemory(job.query.data(),job.query.size());
            job.item.clear();
            job.query.clear();
        }
        return result;
    }
    if (job.action == Action::Login) {
        if (job.command<0) {
            aud_reader_cancel_login(reader);
            result.signedOut=true;
            result.error=job.query.empty() ? "已取消验证" : job.query;
            return result;
        }
        int ok = job.command ? aud_reader_verify_login(reader, job.command, job.password.c_str()) :
            aud_reader_begin_login(reader, job.site.c_str(), job.user.c_str(), job.password.c_str(), job.save, job.recent, job.proof);
        if (ok>1) {
            result.verification=ok;
            result.prompt=aud_reader_login_prompt(reader);
        }
        SecureZeroMemory(job.password.data(), job.password.size());
        job.password.clear();
        job.user.clear();
        job.site.clear();
        if (!ok) fail();
        return result;
    }
    if (job.action == Action::Restore) {
        if (auto origin = aud_reader_restore(reader)) result.origin = origin;
        else fail();
        return result;
    }
    if (job.action == Action::Forget) {
        if (!aud_reader_forget(reader)) fail();
        return result;
    }
    if (job.action == Action::Logout) {
        if (reader && !aud_reader_logout(reader)) fail();
        return result;
    }
    if (job.action == Action::Offline || job.action == Action::Download) {
        if (job.action == Action::Offline ? !aud_reader_offline(reader) : !aud_reader_download(reader, job.command)) fail();
        return result;
    }
    if (job.action==Action::ReadSkip || (job.action==Action::Skip && job.proof)) {
        if (job.action==Action::Skip &&
            !aud_reader_set_playing_skip(reader,job.proof,job.at,job.index,job.command)) fail();
        result.rule=aud_reader_playing_skip(reader,job.proof);
        if (result.rule.state<0 && result.error.empty()) fail();
        return result;
    }
    if (job.action == Action::SleepTimer || job.action == Action::Skip) {
        if (job.action == Action::SleepTimer && !aud_reader_set_sleep(reader, job.command, job.index, job.save,
                                                                      static_cast<uint32_t>(job.at))) fail();
        if (job.action == Action::Skip && !aud_reader_set_skip(reader, job.at, job.index, job.command)) fail();
        return result;
    }
    if (job.action == Action::Speed || job.action == Action::Sync || job.action == Action::Progress) {
        if (job.action == Action::Progress && job.section == AUD_DOWNLOADS) {
            Request local = job;
            local.action = Action::Page;
            return execute(reader, shelf, local);
        }
        if (job.action == Action::Progress && (job.operation=="badge.poll" || job.operation=="transfers.monitor"))
            return executePanel(reader, job);
        if (job.action == Action::Speed && !aud_reader_apply_rate(reader,job.save,job.proof,
                static_cast<uint32_t>(job.command),static_cast<int32_t>(job.at))) fail();
        if (job.action == Action::Sync && !aud_reader_sync(reader, job.command, job.proof)) fail();
        return result;
    }
    if (job.action >= Action::Thumbnail) return media(reader, job);
    if (job.action == Action::Favorite && !aud_reader_favorite(reader, job.item.c_str(), job.save)) {
        fail();
        return result;
    }
    if (job.action==Action::Favorite && job.section==AUD_CATALOG) return result;
    std::unique_ptr<AudPage, decltype(&aud_page_free)> page{
        job.demo ? aud_search(shelf, job.query.c_str(), job.index * pageSize, pageSize + 1)
                 : aud_reader_query(reader, job.section, job.query.c_str(), job.index, job.options,
                                    job.personMode, job.person.empty() ? nullptr : job.person.c_str(), job.pageRequest.get()),
        aud_page_free};
    if (!page) {
        if (job.demo) result.error = "无法读取示例书架";
        else fail();
        return result;
    }
    if (!job.demo && job.section == AUD_HOME && job.index == 0 && !job.preserve)
        aud_reader_warm_home(reader);
    result.library = aud_page_library(page.get());
    result.counts = aud_page_counts(page.get());
    result.recentSort = aud_page_recent_sort(page.get()) != 0;
    result.pageIndex = aud_page_index(page.get());
    result.people = aud_page_people(page.get());
    result.pageToken = aud_page_token(page.get());
    result.catalogOrder = aud_page_order(page.get());
    result.grid = aud_page_grid(page.get()) != 0;
    result.tracks = !job.demo && aud_reader_track_support(reader);
    auto count = aud_page_len(page.get());
    result.more = job.demo ? count > pageSize : aud_page_has_next(page.get()) != 0;
    for (uint32_t i = 0; i < count && i < pageSize; ++i) {
        auto id = aud_page_item_id(page.get(), i);
        result.rows.push_back({id ? id : "", aud_page_title(page.get(), i),
                               aud_page_author(page.get(), i), aud_page_favorite(page.get(), i), aud_page_progress(page.get(),i),
                               aud_page_quick_play(page.get(),i) != 0,aud_page_home_group(page.get(),i),
                               aud_page_duration(page.get(),i),aud_page_portrait(page.get(),i)!=0,{},{},{},{}});
        auto& row=result.rows.back();
        if (job.preserve && job.section == AUD_HOME && aud_reader_home_cover_retained(reader, i))
            result.retainedCovers.push_back(row.id);
        if (const auto byline=aud_page_byline(page.get(),i)) row.byline=byline;
        row.completed=aud_page_completed(page.get(),i)!=0;
        row.local=aud_page_local(page.get(),i);
        for (uint32_t field=0;field<3;++field) {
            auto& target=field==0 ? row.titleMatches:field==1 ? row.creditMatches:row.bylineMatches;
            for (uint32_t ordinal=0;ordinal<16;++ordinal) {
                auto mark=aud_page_match(page.get(),i,field,ordinal);
                if (!mark.length) break;
                target.push_back(mark);
            }
        }
    }
    return result;
}

void MainWindow::display(Request const& job, Result const& result) {
    if (job.serial != serial_) return;
    if (job.backgroundPoll) {
        polling_=false;
        audio_=result.audio;
        levels_=result.levels;
        updateMediaKeys();
        if (siteSmoke_ || offlineSmoke_) checkPlayer(result.audio);
        else if (!backgroundHidden()) audio(Action::Poll);
        return;
    }
    if (job.action==Action::Hints) {
        if (result.signedOut) showLogin(winrt::to_hstring(result.error));
        else fillHistory(job,result);
        return;
    }
    if (result.pins && bookmarkTimes_!=*result.pins) {
        bookmarkTimes_=*result.pins;
        ++bookmarkRevision_;
    }
    if (result.listening && *result.listening!=toolIndicators_) showListening(*result.listening);
    if (job.action == Action::Sound) { displaySound(job,result); return; }
    if (job.action == Action::Display) {
        if (job.command==2 && result.timerOptions.minutes) showTimerOptions(result.timerOptions);
        if (result.signedOut) showLogin(winrt::to_hstring(result.error));
        else if (!result.error.empty()) {
            if (job.command>=3 && activePlayer()) {
                markResult_=L"小窗偏好未保存";
                markUntil_=GetTickCount64()+3000;
                renderTransport();
            } else PlayerStatus().Text(winrt::to_hstring(result.error));
        }
        if (offlineSmoke_ && job.command == 2) {
            if (!result.error.empty() || timerOptions_.night != job.index) ExitProcess(96);
            if (job.index == 1) snapshot(L"nightplayer");
            else if (!playing_.key.starts_with("10000000-0000-4000-8000-000000000043/") || !addInstant()) ExitProcess(98);
        }
        return;
    }
    if (result.miniOptions && !result.signedOut && result.error.empty() && (!miniLoaded_ || job.action==Action::Panel))
        applyMiniOptions(*result.miniOptions);
    if (result.style.percent && !result.signedOut && !job.demo)
        applyStyle(result.style,job.action==Action::Panel && job.operation!="layout");
    if (result.timerOptions.minutes && !result.signedOut && !job.demo) showTimerOptions(result.timerOptions);
    if (offlineSmoke_ && job.action != Action::Thumbnail) {
        wchar_t directory[MAX_PATH]{};
        auto length = GetEnvironmentVariableW(L"AUDNEXT_TEST_RENDER", directory, MAX_PATH);
        if (length && length < MAX_PATH) {
            std::ofstream trace(std::filesystem::path(directory) / "steps.txt", std::ios::app);
            trace << playerStep_ << ' ' << static_cast<int>(job.action) << ' ' << result.audio.state
                  << ' ' << result.audio.position << ' ' << backgroundQuery_ << '\n';
        }
    }
    if (job.action == Action::Thumbnail) {
        if (result.signedOut) showLogin(winrt::to_hstring(result.error));
        else if (job.operation=="identity") {
            if (!identityLoaded_ && !result.accountName.empty())
                showIdentity(result.accountName,result.png);
            if (rememberTest_ || restoreTest_) {
                if (AccountLabel().Text()!=L"示例读者" || !AccountPortrait().Source()) ExitProcess(69);
                if (rememberTest_) quitApplication();
                else logout();
            }
        } else if (job.operation=="paper") {
            if (!result.png.empty() && LibraryOverlay().Visibility()==Visibility::Visible)
                for (auto const& [id,image]:boardImages_) if (job.item==id) showImage(image,result.png);
        } else if (!result.png.empty()) {
            // The reader may return one shared request token for the
            // banner and grid. Resolve the current rows by identity.
            const bool feature=featured_ && job.item==featured_->id;
            if (feature) {
                featureDelay_.Stop();
                showFeatureImage(result.png);
            }
            for (size_t i=0;i<covers_.size() && i<rows_.size();++i) {
                if (rows_[i].id!=job.item) continue;
                const bool upgrade=covers_[i].Source() && currentSection()==AUD_CATALOG && grid_ &&
                    i<actions_.size() && !actions_[i].largeCover;
                if (covers_[i].Source() && !upgrade) continue;
                setSleeve(i,result.png);
                if (feature && ContinueCover().Source()) covers_[i].Source(ContinueCover().Source());
                else showImage(covers_[i],result.png,upgrade);
            }
        }
        return;
    }
    if (job.action > Action::Offline && job.action != Action::Logout && !demo_) {
        substituted_ = result.substituted;
        delivery_ = result.delivery;
        showRates(result.selectionRate,result.transportRate);
    }
    if (job.action > Action::Offline && job.action != Action::Logout && publicMetadata_ != result.publicMetadata) {
        publicMetadata_ = result.publicMetadata;
        mediaChapter_ = -2;
        updateMediaKeys();
    }
    if (job.action > Action::Offline && job.action != Action::Logout &&
        (result.heart.token != heart_.token || result.heart.state != heart_.state)) {
        heart_ = result.heart;
        updateHeart();
    }
    if (job.action > Action::Offline && job.action != Action::Logout && !demo_ &&
        (result.volume.percent != volume_.percent || result.volume.muted != volume_.muted ||
         result.volume.disconnected != volume_.disconnected || result.repeat.current != repeat_.current ||
         result.repeat.chapter_start != repeat_.chapter_start || result.repeat.chapter_end != repeat_.chapter_end ||
         result.repeat.upper != repeat_.upper || result.repeat.lower != repeat_.lower ||
         job.action == Action::Repeat || job.action == Action::Volume))
        showMixer(result.volume,result.repeat);
    if (job.action == Action::Volume) {
        if (result.signedOut) { busy_ = false; showLogin(winrt::to_hstring(result.error)); }
        else if (!result.error.empty()) VolumeValue().Text(winrt::to_hstring(result.error));
        return;
    }
    if (!result.progressText.empty()) displayProgress(result);
    if (job.action > Action::Offline && job.action != Action::Logout) {
        queue_ = result.queue;
        queueHasMore_ = result.queueHasMore;
        if (jumpSeconds_ != result.jumpSeconds) {
            jumpSeconds_ = result.jumpSeconds;
            auto step = std::to_wstring(jumpSeconds_) + L" 秒";
            RewindAudioStep().Text(hstring(std::to_wstring(jumpSeconds_)));
            ForwardAudioStep().Text(hstring(std::to_wstring(jumpSeconds_)));
            desk::tip(RewindAudio(),hstring(L"快退 " + step));
            desk::tip(ForwardAudio(),hstring(L"快进 " + step));
            NowRewindStep().Text(hstring(std::to_wstring(jumpSeconds_)));
            NowForwardStep().Text(hstring(std::to_wstring(jumpSeconds_)));
            desk::tip(NowRewind(),hstring(L"快退 " + step));
            desk::tip(NowForward(),hstring(L"快进 " + step));
        }
        showSleep(result.sleep);
    }
    if (job.action == Action::Progress) {
        if (result.signedOut) { showLogin(winrt::to_hstring(result.error)); return; }
        if (job.operation == "badge.poll" && (!result.error.empty() || result.panel.value >= 0)) {
            badgeDelay_ = 119;
            if (result.error.empty()) updateBadge(result.panel);
        }
        if (job.operation=="transfers.monitor" && transferView_ && job.proof==transferGeneration_ &&
            !transferMenuOpen_ && !prompting_ && !busy_ && ::GetKeyState(VK_LBUTTON)>=0 && LibraryOverlay().Visibility()==Visibility::Visible) {
            if (result.error.empty()) refreshTransfers(result.panel);
            else {
                transferView_.reset();
                LibraryNote().Text(L"自动更新已暂停。点刷新可重试。");
            }
        }
        if (AlbumView().Visibility() == Visibility::Visible && !job.item.empty() && job.item == album_.key) {
            // Keep chapter selection, the current page, focus mode and the seek preview intact.
            if (result.album.key == album_.key && result.album.artwork != album_.artwork) {
                discardAlbumGlass();
                album_.artwork = result.album.artwork;
                album_.backdrop = result.album.backdrop;
                album_.tint = result.album.tint;
                displayAlbumArtwork();
                prepareAlbumGlass();
                queueGlass();
            }
            if (result.rule.state >= 0 && !SkipOptions().IsOpen() &&
                (rule_.state != result.rule.state || rule_.revision != result.rule.revision ||
                 rule_.intro != result.rule.intro || rule_.outro != result.rule.outro))
                showRule(result.rule);
        }
        displayDownload(result);
        if (result.homeReady && !busy_ && currentSection() == AUD_HOME && ReloadButton().IsEnabled() &&
            BrowserView().Visibility() == Visibility::Visible && LibraryOverlay().Visibility() != Visibility::Visible) {
            request(0, false, false, 32, true);
            return;
        }
        if (job.section == AUD_DOWNLOADS && !busy_ && result.error.empty() &&
            currentSection() == AUD_DOWNLOADS && BrowserView().Visibility() == Visibility::Visible &&
            LibraryOverlay().Visibility() != Visibility::Visible) {
            localRefreshIn_ = activePlayer() ? 10 : 60;
            if (result.rows.size() != rows_.size() || rows_.size() != localRows_.size() ||
                !std::equal(result.rows.begin(), result.rows.end(), rows_.begin(),
                    [](auto const& a, auto const& b) { return a.id == b.id && a.title == b.title; })) {
                request(index_,false,false,32,true);
                return;
            }
            Next().IsEnabled(result.more);
            bool refreshButtons = false;
            for (size_t i = 0; i < rows_.size(); ++i) {
                auto& row = rows_[i];
                auto const& fresh = result.rows[i];
                auto const& view = localRows_[i];
                if (row.local.resolved!=fresh.local.resolved || row.local.state!=fresh.local.state || row.local.due!=fresh.local.due ||
                    row.local.bytes_fraction!=fresh.local.bytes_fraction) refreshButtons=true;
                row.local=fresh.local;
                if (row.subtitle != fresh.subtitle || row.byline!=fresh.byline) {
                    row.subtitle = fresh.subtitle;
                    row.byline=fresh.byline;
                    row.creditMatches=fresh.creditMatches;
                    row.bylineMatches=fresh.bylineMatches;
                    const bool compact=grid_ && !row.byline.empty();
                    view.subtitle.TextHighlighters().Clear();
                    view.subtitle.Text(winrt::to_hstring(compact ? row.byline:row.subtitle));
                    markMatch(view.subtitle,compact ? row.bylineMatches:row.creditMatches);
                    desk::label(view.line,winrt::to_hstring(row.title + "\n" + row.subtitle));
                }
                if (row.progress != fresh.progress || row.quickPlay != fresh.quickPlay || row.duration != fresh.duration) {
                    refreshButtons = refreshButtons || row.quickPlay != fresh.quickPlay || row.duration != fresh.duration ||
                                     (row.progress > 0) != (fresh.progress > 0);
                    row.duration = fresh.duration;
                    row.progress = fresh.progress;
                    row.quickPlay = fresh.quickPlay;
                    const bool show = row.shelfFraction() > 0 && row.shelfFraction() < 10000;
                    view.meter.Value(show ? row.shelfFraction() : 0);
                    view.meter.Visibility(show ? Visibility::Visible : Visibility::Collapsed);
                }
            }
            populateDownloads();
            if (refreshButtons) updateBookActions(true);
            else if (activePlayer()) updateShelfPositions(false);
        }
        return;
    }
    polling_ = false;
    // A pending passive read can finish after the user starts a panel action.
    if (job.action != Action::Poll && job.action != Action::Page) busy_ = false;
    if (searchPending_ && (job.action == Action::Control || job.action == Action::SleepTimer ||
                           job.action == Action::Speed || job.action == Action::Like || job.action == Action::Sync)) {
        if (result.signedOut) searchPending_=false;
        else editSearch();
    }
    if (job.action == Action::Captions) { displayCaptions(job, result); return; }
    if (job.action == Action::Repeat) {
        if (result.signedOut) showLogin(winrt::to_hstring(result.error));
        else if (!result.error.empty()) RepeatNote().Text(winrt::to_hstring(result.error));
        else RepeatOptions().Hide();
        return;
    }
    if (job.action == Action::Like) {
        if (result.signedOut) showLogin(winrt::to_hstring(result.error));
        else if (!result.error.empty()) {
            if (follows_) PlayerStatus().Text(winrt::to_hstring(result.error));
            else Status().Text(winrt::to_hstring(result.error));
        }
        return;
    }
    if (job.action == Action::Panel) {
        if (result.signedOut) showLogin(winrt::to_hstring(result.error));
        else {
            displayPanel(job, result);
            if (job.operation=="layout" && searchPending_) editSearch();
        }
        return;
    }
    if (job.action == Action::Restore || job.action == Action::Forget) {
        if (!result.error.empty()) {
            if (restoreTest_ || clearedTest_) ExitProcess(65);
            showLogin(winrt::to_hstring(result.error));
            ForgetLogin().Visibility(Visibility::Visible);
        } else if (job.action == Action::Forget || result.origin.empty()) {
            if (restoreTest_) ExitProcess(66);
            RememberLogin().IsChecked(false);
            showLogin(job.action == Action::Forget ? L"已清除本机自动登录凭据" : L"密码不会保存。自动登录凭据由 Windows 保护。");
            if (clearedTest_) quitApplication();
        } else {
            if (clearedTest_ || (restoreTest_ && !result.origin.starts_with("https://127.0.0.1:"))) ExitProcess(67);
            SiteBox().Text(winrt::to_hstring(result.origin));
            AccountBox().Text(L"");
            RememberLogin().IsChecked(true);
            openBrowser(false);
        }
        return;
    }
    if (job.action == Action::Sync || job.action == Action::Speed) {
        PlaybackSpeed().IsEnabled(selectionRate_.token!=0);
        if (job.action==Action::Speed) {
            rateWriting_=false;
            const auto current=job.save ? transportRate_:selectionRate_;
            if (!rateTask_.IsRunning() && job.proof==current.token && !result.signedOut) {
                renderRate(current,job.save);
                if (RateOptions().IsOpen() && current.token==editingRate_.token) {
                    if (!result.error.empty()) {
                        fillRates(current);
                        RateHint().Text(winrt::to_hstring(result.error));
                    }
                } else confirmRate(current,job.save,!result.error.empty());
            }
        }
        if (job.action==Action::Speed && AlbumView().Visibility()==Visibility::Visible)
            renderStatus(follows_ ? audio_ : AudStatus{});
        if (result.signedOut) { showLogin(winrt::to_hstring(result.error)); return; }
        if (!result.error.empty()) SyncText().Text(winrt::to_hstring(result.error));
        if ((siteSmoke_ || offlineSmoke_) && job.action == Action::Speed) {
            if (offlineSmoke_ && (playerStep_==-5 || playerStep_==-6)) {
                if (!result.error.empty() || audio_.state!=3 || audio_.audible!=frames_ ||
                    selectionRate_.percent!=(playerStep_==-5 ? 155u:150u) || !showingRate_) ExitProcess(133);
                if (playerStep_==-5) snapshot(L"speedstep");
                else {
                    hideReadout();
                    playerStep_=2;
                    audio(Action::Chapter,0,album_.chapters[1].offset);
                }
                return;
            }
            if (!result.error.empty() || result.progress.speed != 150) ExitProcess(53);
            if (offlineSmoke_ && follows_ && audio_.state==3) audio(Action::Control,2);
            else audio(Action::Play, 0, -1);
        }
        return;
    }
    if (job.action==Action::ReadSkip) {
        if (result.signedOut) { showLogin(winrt::to_hstring(result.error)); return; }
        if (result.rule.state<0 || job.proof!=transportRate_.token) {
            Status().Text(winrt::to_hstring(result.error));
        } else if (TransportBar().Visibility()==Visibility::Visible) {
            presentRule(result.rule,job.proof);
            if (offlineSmoke_ && compact_) {
                if (!skipToken_ || result.rule.intro!=1 || result.rule.outro!=1 || sampleDuration_<=0) ExitProcess(124);
                chooseSkipSeconds(false,3);
                chooseSkipSeconds(true,0);
                if (!RevertSkip().IsEnabled() || IntroSeconds().Value()!=15 || OutroSeconds().Value()!=0 ||
                    draftRule_.intro!=1 || SkipWarning().Visibility()!=Visibility::Visible) ExitProcess(177);
                resetSkipDraft();
                if (RevertSkip().IsEnabled() || IntroSeconds().Value()!=1 || OutroSeconds().Value()!=1) ExitProcess(178);
                chooseSkipSeconds(false,1);
                chooseSkipSeconds(true,0);
                snapshot(L"miniskip");
            }
        }
        return;
    }
    if (job.action == Action::SleepTimer || job.action == Action::Skip) {
        if (job.action==Action::Skip) lockSkip(false);
        if (result.signedOut) { showLogin(winrt::to_hstring(result.error)); return; }
        if (job.action == Action::SleepTimer) {
            if (!result.error.empty()) {
                SleepError().Text(winrt::to_hstring(result.error));
                SleepError().Visibility(Visibility::Visible);
                PlayerStatus().Text(winrt::to_hstring(result.error));
            } else if (job.command != 5) SleepOptions().Hide();
            else SleepError().Visibility(Visibility::Collapsed);
        } else {
            if (!job.proof || (job.proof==selectionRate_.token && result.rule.state>=0)) showRule(result.rule);
            if (SkipOptions().IsOpen() && job.proof==skipToken_) {
                if (result.error.empty() || result.rule.state<0) SkipOptions().Hide();
                else {
                    presentRule(result.rule,job.proof);
                    SkipHint().Text(winrt::to_hstring(result.error));
                }
            }
        }
        if ((siteSmoke_ || offlineSmoke_) && playerStep_ == -1) {
            if (!result.error.empty()) ExitProcess(81);
            if (job.action == Action::Skip) {
                if (rule_.state != (offlineSmoke_ ? 1 : 0) || rule_.intro != 1 || rule_.outro != 1)
                    ExitProcess(82);
                FinishChapter().IsOn(true);
                FadeAudio().SelectedIndex(1);
                schedule(1, 1800);
            } else {
                if (sleep_.mode != 1 || sleep_.seconds < 1790 || sleep_.seconds > 1800 ||
                    !sleep_.finish_chapter || sleep_.fade_seconds != 5) ExitProcess(83);
                SleepOptions().ShowAt(SleepButton());
                snapshot(L"timer");
            }
        }
        return;
    }
    if (job.action == Action::Favorite) {
        Sections().IsHitTestVisible(true);
        SignOut().IsEnabled(true);
        SearchBox().IsEnabled(true);
        FavoriteButton().IsEnabled(true);
        if (job.section==AUD_CATALOG && !result.signedOut) {
            pageToken_=0;
            const auto it=std::find_if(rows_.begin(),rows_.end(),[&](auto const& row){ return row.id==job.item; });
            if (!result.error.empty() || it==rows_.end()) {
                clearPage();
                ReloadButton().IsEnabled(true);
                Status().Text(result.error.empty() ? hstring(L"书目已变化，请刷新"):winrt::to_hstring(result.error));
                showShelfMessage(true);
            } else {
                it->favorite=job.save ? 1:0;
                reflectFavorite(static_cast<size_t>(it-rows_.begin()),true);
                selectionChanged();
                Status().Text(winrt::to_hstring(job.priorStatus));
                if (siteSmoke_) checkOnline();
            }
            if (searchPending_) editSearch();
            return;
        }
    }
    if ((smoke_ || siteSmoke_ || downloadSmoke_ || offlineSmoke_ || rememberTest_ || restoreTest_) && !result.error.empty()) ExitProcess(10 + checkStep_);
    if (job.action == Action::Logout) {
        RememberLogin().IsChecked(false);
        showLogin(result.error.empty() ? hstring(L"已退出登录") : winrt::to_hstring(result.error));
        if (restoreTest_) quitApplication();
        if (siteSmoke_) {
            if (checkStep_ != 7 || !rows_.empty() || !PasswordInput().Password().empty() ||
                BrowserView().Visibility() != Visibility::Collapsed) ExitProcess(20);
            quitApplication();
        }
        return;
    }
    if (result.signedOut) {
        showLogin(winrt::to_hstring(result.error));
        return;
    }
    if (job.action == Action::Login && result.verification) {
        busy_=true;
        verifyAccount(result.verification,result.prompt);
        return;
    }
    if (job.action == Action::Login || job.action == Action::Offline) {
        openBrowser(false, job.action == Action::Offline);
        return;
    }
    if (job.action == Action::Download) {
        if (job.command == 3 && result.error.empty() && download_.local) {
            resetAlbum();
            BrowserView().Visibility(Visibility::Visible);
            request(index_);
            return;
        }
        displayDownload(result);
        if (!result.error.empty()) {
            DownloadInfo().Text(winrt::to_hstring(result.error));
        }
        else if (job.command == 4 || job.command == 5) audio(Action::Play, 0, -1);
        return;
    }
    if (job.action == Action::Detail || job.action == Action::Reopen) {
        BrowserView().IsHitTestVisible(true);
        if (job.command == 2) SearchBox().IsEnabled(true);
        if (!result.error.empty()) {
            Status().Text(winrt::to_hstring(result.error));
            return;
        }
        if (job.action == Action::Detail && job.command == 2) {
            audio_ = result.audio;
            levels_ = result.levels;
            jacketRevision_ = 0;
            playing_ = result.album;
            mediaChapter_ = -2;
            follows_ = false;
            markUntil_ = 0;
            showPlayingArtwork();
            Status().Text(winrt::to_hstring(job.query));
            renderTransport();
            return;
        }
        if (job.action == Action::Reopen && job.command == 1) {
            audio_ = result.audio;
            levels_ = result.levels;
            mediaChapter_ = -2;
            jacketRevision_ = 0;
            playing_ = result.album;
            showPlayingArtwork();
        }
        displayAlbum(result,&job);
        return;
    }
    if (job.action == Action::Play || job.action == Action::Chapter || job.action == Action::Control || job.action == Action::Poll) {
        if ((job.action!=Action::Poll || result.advanced) && AlbumView().Visibility()==Visibility::Visible)
            displayDownload(result);
        if (!result.error.empty()) {
            if (job.action == Action::Control && result.audio.state >= 1 && result.audio.state <= 3) {
                if (follows_) PlayerStatus().Text(winrt::to_hstring(result.error));
                else Status().Text(winrt::to_hstring(result.error));
                return;
            }
            bool here = follows_ || job.action == Action::Play || job.action == Action::Chapter;
            clearTransport();
            if (here) {
                renderStatus({});
                PlayerStatus().Text(winrt::to_hstring(result.error));
            } else Status().Text(winrt::to_hstring(result.error));
            return;
        }
        if (job.action == Action::Play || job.action == Action::Chapter || result.advanced) {
            if (result.advanced && result.current && follows_) {
                audio_ = result.audio;
                levels_ = result.levels;
                displayAlbum(result);
            }
            mediaChapter_ = -2;
            jacketRevision_ = 0;
            playing_ = result.advanced ? result.album : album_;
            if (!result.advanced) follows_ = true;
            showPlayingArtwork();
        } else if (result.jacketRevision && result.album.key == playing_.key) {
            // Keep the open directory, selection, scrub and media clock intact.
            jacketRevision_ = result.jacketRevision;
            playing_.artwork = result.album.artwork;
            playing_.backdrop = result.album.backdrop;
            playing_.tint = result.album.tint;
            tintedKey_.clear();
            mediaAlbum_.clear();
            showPlayingArtwork();
        }
        audio_ = result.audio;
        levels_ = result.levels;
        if (follows_) renderStatus(audio_);
        renderTransport();
        if (job.skipDirection && !result.advanced && activePlayer() && playing_.key==job.item)
            acknowledgeSkip(job.skipDirection,job.skipFrom,audio_.position);
        if (siteSmoke_ || offlineSmoke_) checkPlayer(result.audio);
        return;
    }
    readingShelf_.Stop();
    ShelfProgress().IsActive(false);
    const bool retained=job.preserve && result.pageToken && result.pageToken==pageToken_ && grid_==result.grid;
    if (job.preserve && !retained) {
        // Only carry over native image objects the core verified for this
        // exact merge. Never use row numbers as keys after the feed changes.
        std::deque<FeatureCover> kept;
        for (auto const& id : result.retainedCovers) {
            const auto cached=std::find_if(featureImages_.begin(),featureImages_.end(),
                [&](auto const& entry){ return entry.id == id; });
            if (cached != featureImages_.end()) {
                kept.push_back(*cached);
                continue;
            }
            for (size_t i=0; i<rows_.size() && i<actions_.size() && i<covers_.size(); ++i) {
                if (rows_[i].id == id && actions_[i].png && covers_[i].Source()) {
                    kept.push_back({id,*actions_[i].png,covers_[i].Source()});
                    break;
                }
            }
        }
        clearPage();
        featureImages_=std::move(kept);
    }
    BookList().IsHitTestVisible(true);
    BookGrid().IsHitTestVisible(true);
    ReloadButton().IsEnabled(true);
    EmptyPanel().Visibility(Visibility::Collapsed);
    setSearchArt(false);
    EmptyText().Text(L"");
    OrderBar().IsHitTestVisible(true);
    LocalFilter().IsEnabled(true);
    LocalOrder().IsEnabled(true);
    if (!result.error.empty()) {
        Status().Text(winrt::to_hstring(result.error));
        focusResults_=false;
        // Do not guess whether saving the sort or loading the page failed.
        // The next successful catalog response restores its actual order.
        OrderBar().Visibility(Visibility::Collapsed);
        showShelfMessage(true);
        return;
    }
    pageToken_=result.pageToken;
    people_=result.people;
    if (!retained) rows_ = result.rows;
    grid_ = !demo_ && result.grid;
    if (job.section == AUD_DOWNLOADS) {
        localOrder_=result.catalogOrder;
        displayLocalMenus();
    }
    if (job.section==AUD_CATALOG && !discovering() && !people_ && job.query.find("://")==std::string::npos)
        showOrder(result.catalogOrder, result.recentSort, job.query.find_first_not_of(" \r\n\t")!=std::string::npos);
    else OrderBar().Visibility(Visibility::Collapsed);
    if (!demo_ && !offline_) {
        ScopeLabel().Text(winrt::to_hstring(result.library));
        desk::label(ScopeButton(),L"选择书库范围 · "+ScopeLabel().Text());
        AudioFavorites().Visibility(result.tracks ? Visibility::Visible : Visibility::Collapsed);
    }
    if (job.section == AUD_HOME && !retained) presentHome(result,job.returning);
    const auto previousIndex=index_;
    index_ = job.demo ? job.index:result.pageIndex;
    if (job.section==AUD_DOWNLOADS && !retained) populateDownloads(job.returning ? job.returning->feature:std::string{});
    if (job.section == AUD_DOWNLOADS && rows_.empty() && index_ > 0) { request(index_ - 1); return; }
    if (retained) {
        selectionChanged();
        for (uint32_t i=0;i<covers_.size();++i)
            if (covers_[i].IsLoaded() && !covers_[i].Source()) loadCover(i,serial_);
        if (featured_ && !ContinueCover().Source()) loadFeatured();
    } else {
        int restore=-1;
        if (!job.item.empty()) {
            for (size_t i=0;i<rows_.size();++i)
                if (rows_[i].id==job.item) { restore=static_cast<int>(i); break; }
        }
        addRows(restore);
        if (job.returning && job.returning->page==index_) restoreViewport(*job.returning);
        if (job.section==AUD_CATALOG || searchOrigin_ || job.returning)
            revealResults(job.returning || index_<previousIndex ? -1 : index_>previousIndex ? 1 : 0);
    }
    layoutCatalog();
    const auto pagination = index_ > 0 || result.more || job.section == AUD_DOWNLOADS ? Visibility::Visible : Visibility::Collapsed;
    Previous().Visibility(pagination);
    Next().Visibility(pagination);
    Previous().IsEnabled(index_ > 0);
    Next().IsEnabled(result.more);
    updateTrail(winrt::to_hstring(result.counts),result.more);
    if (focusResults_) {
        focusResults_=false;
        if (SearchBox().FocusState()!=Microsoft::UI::Xaml::FocusState::Unfocused) focusFirstResult();
    }
    if (rows_.empty()) {
        showShelfMessage();
        Status().Text(featured_ ? L"共 1 本" : L"共 0 本");
    } else {
        Status().Text(L"第 " + std::to_wstring(index_ + 1) + L" 页 · 本页 " +
                      std::to_wstring(rows_.size()) + L" 本");
    }
    if (job.section == AUD_HOME && !result.counts.empty()) Status().Text(winrt::to_hstring(result.counts));
    if (job.section==AUD_CATALOG && !demo_) {
        if (job.query.find("://")!=std::string::npos) {
            Status().Text(L"来自书籍分享  ·  双击查看专辑");
        } else {
            auto label = people_==256 ? L"位作者" : people_==512 ? L"位演播者" : L"本";
            auto prefix = pagination==Visibility::Visible ? L"本页 ":
                          job.query.empty() ? L"共 ":L"找到 ";
            Status().Text(hstring(prefix)+winrt::to_hstring(rows_.size())+L" "+label);
        }
        reflectSelection();
    }
    displayDownload(result);
    if (offlineSmoke_ && playerStep_ >= 5) {
        if (job.section != AUD_DOWNLOADS || job.query != "林舟" || rows_.size() != 1) ExitProcess(75);
        backgroundQuery_ = true;
        return;
    }
    requestIdentity();
    if ((siteSmoke_ || offlineSmoke_) && playerStep_ == 4) {
        if (!activePlayer() || TransportBar().Visibility() != Visibility::Visible || rows_.empty()) ExitProcess(71);
        ++playerStep_;
        return;
    }
    if (rememberTest_ || restoreTest_) {
        if (rows_.size() != 1 || rows_.front().favorite != 1 || !PasswordInput().Password().empty()) ExitProcess(68);
        // The identity read must update the actual rail before sign-out.
        return;
    } else if (smoke_) {
        if (BookList().Items().Size() != pageSize || job.query != "森林" ||
            rows_.front().title.find("森林") == std::string::npos) ExitProcess(2);
        quitApplication();
    } else if (siteSmoke_) {
        checkOnline();
    } else if (downloadSmoke_ || offlineSmoke_) {
        if (offlineSmoke_ && inlineProbe_ == InlineProbe::Empty) {
            if (!rows_.empty() || !searchOrigin_ || EmptyPanel().Visibility()!=Visibility::Visible) ExitProcess(114);
            snapshot(L"empty");
            return;
        }
        if (downloadSmoke_ && job.section==AUD_CATALOG) {
            previewCatalog();
            return;
        }
        if (downloadSmoke_ && (job.section == AUD_SHELF || job.section == AUD_HOME)) {
            if (!featured_ || rows_.size() != 5 || !grid_ || BookGrid().Items().Size()!=5) ExitProcess(91);
            snapshot(L"home");
        }
        else {
            if (rows_.size() != (offlineSmoke_ && job.query.empty() ? 4u:1u) || rows_[0].id != "10000000-0000-4000-8000-000000000043" ||
                (offlineSmoke_ && (job.section != AUD_DOWNLOADS || rows_[0].subtitle.find("已下载") == std::string::npos)))
                ExitProcess(60);
            if (offlineSmoke_ && inlineProbe_ == InlineProbe::Returned && job.query.empty() &&
                (searchOrigin_ || selectedBook()!=0)) ExitProcess(115);
            if (grid_) BookGrid().SelectedIndex(0); else BookList().SelectedIndex(0);
            if (offlineSmoke_ && inlineProbe_ == InlineProbe::Initial) {
                if (!featured_ || featured_->id!=rows_.front().id || !featured_->quickPlay ||
                    ContinuePanel().Visibility()!=Visibility::Visible || rows_[1].local.state!=3) ExitProcess(210);
                snapshot(L"offline");
            }
            else if (offlineSmoke_ && job.query.empty()) SearchBox().Text(L"森林");
            else if (offlineSmoke_) snapshot(L"shelf");
            else ExitProcess(203);
        }
    }
}

// No screen access. Render only the isolated offline fixture's own XAML.
winrt::fire_and_forget MainWindow::snapshot(std::wstring name) {
    auto lifetime = get_strong();
    wchar_t directory[MAX_PATH]{};
    auto size = GetEnvironmentVariableW(L"AUDNEXT_TEST_RENDER", directory, MAX_PATH);
    if ((offlineSmoke_ || downloadSmoke_ || updateSmoke_) && size && size < MAX_PATH) {
        try {
            winrt::apartment_context ui;
            if (name==L"lists" || name==L"listdetail" || name==L"listadd") {
                for (int tick=0;tick<55;++tick) {
                    const auto ready=std::count_if(boardImages_.begin(),boardImages_.end(),
                        [](auto const& item){return item.second.Source()!=nullptr;});
                    if (ready>=3) break;
                    co_await winrt::resume_after(std::chrono::milliseconds(40));
                    co_await ui;
                }
            }
            if (name==L"chapterlocator") {
                co_await winrt::resume_after(std::chrono::milliseconds(160));
                co_await ui;
                if (!locator_.showing || locator_.mode!=1 || locator_.start!=8000 || locator_.length!=8000) ExitProcess(138);
                previewJump(locator_.length);
                if (ApplyJump().IsEnabled()) ExitProcess(138);
                previewJump(locator_.length/2);
                setJumpMode(false);
                if (!ApplyJump().IsEnabled() || locator_.at!=12000) ExitProcess(138);
                previewJump(2125);
                setJumpMode(true);
                if (locator_.index!=0 || locator_.at!=2125 || JumpSlider().Value()!=2125 || JumpPrevious().IsEnabled()) ExitProcess(142);
                adjacentJump(1);
                if (locator_.index!=1 || locator_.at!=8000 || JumpNext().IsEnabled()) ExitProcess(142);
                previewJump(locator_.length/2);
                if (JumpSlider().Value()!=4000 || locator_.at!=12000) ExitProcess(138);
            }
            if (name==L"focuscalm") {
                co_await winrt::resume_after(std::chrono::milliseconds(400));
                co_await ui;
                previewIdleRoom();
            }
            if (name==L"focusroll") {
                co_await winrt::resume_after(std::chrono::milliseconds(420));
                co_await ui;
                browseRoom(1);
            }
            if (name==L"rate") {
                co_await winrt::resume_after(std::chrono::milliseconds(90));
                co_await ui;
                if (!RateOptions().IsOpen() || rateTransport_ || !editingRate_.token) ExitProcess(123);
                // The preset marker is independent from the audio command.
                ratePreview(100);
                co_await winrt::resume_after(std::chrono::milliseconds(65));
                co_await ui;
                ratePreview(editingRate_.percent);
            }
            const auto delay=name==L"toolslide" ? 82:name==L"arrival" || name==L"focusroll" || name==L"tolist" || name==L"togrid" ? 115:
                name==L"focusenter" ? 158:name==L"focusreturn" ? 67:400;
            co_await winrt::resume_after(std::chrono::milliseconds(delay));
            co_await ui;
            // The synthetic home has four real covers and one title plate.
            // A slower hosted runner can still be decoding the last image.
            if ((name == L"home" || name == L"narrow") && placeholders_.size() == 5) {
                for (int attempt = 0; attempt < 16; ++attempt) {
                    if (placeholders_.size()!=5 || std::count_if(placeholders_.begin(), placeholders_.end(),
                        [](auto const& view) { return view.Visibility()==Visibility::Collapsed; })>=4) break;
                    co_await winrt::resume_after(std::chrono::milliseconds(100));
                    co_await ui;
                }
            }
            if (name==L"catalog" || name==L"discover") {
                for (int i=0;i<18 && placeholders_.size()>=10 && std::any_of(placeholders_.begin(),placeholders_.begin()+10,
                         [](auto const& view){return view.Visibility()!=Visibility::Collapsed;});++i) {
                    co_await winrt::resume_after(std::chrono::milliseconds(80));
                    co_await ui;
                }
            }
            if (name==L"home" && featured_) {
                for (size_t i=0;i<rows_.size() && i<covers_.size();++i)
                    if (rows_[i].id==featured_->id && covers_[i].IsLoaded() &&
                        (!covers_[i].Source() || !ContinueCover().Source())) ExitProcess(130);
            }
            Microsoft::UI::Xaml::Media::Imaging::RenderTargetBitmap bitmap;
            if (name == L"timer" || name == L"minitimer" || name == L"minicount") co_await bitmap.RenderAsync(SleepContent());
            else if (name == L"skip" || name == L"miniskip") co_await bitmap.RenderAsync(SkipContent());
            else if (name == L"rate") co_await bitmap.RenderAsync(RateContent());
            else if (name == L"minisound") co_await bitmap.RenderAsync(SoundContent());
            else if (name == L"volume") co_await bitmap.RenderAsync(VolumeContent());
            else if (name == L"repeat") co_await bitmap.RenderAsync(RepeatContent());
            else if (name == L"minitools") co_await bitmap.RenderAsync(MiniToolsContent());
            else if (name == L"directory" || name == L"minidirectory") co_await bitmap.RenderAsync(DirectoryPanel());
            else if (name == L"chapterlocator" || name == L"focuslocator") co_await bitmap.RenderAsync(JumpContent());
            else co_await bitmap.RenderAsync(Root());
            auto buffer = co_await bitmap.GetPixelsAsync();
            auto reader = Windows::Storage::Streams::DataReader::FromBuffer(buffer);
            std::vector<uint8_t> pixels(buffer.Length());
            reader.ReadBytes(pixels);
            std::ofstream file(std::filesystem::path(directory) / (name + L".bgra"), std::ios::binary);
            file << bitmap.PixelWidth() << " " << bitmap.PixelHeight() << "\n";
            file.write(reinterpret_cast<char const*>(pixels.data()), pixels.size());
        } catch (winrt::hresult_error const&) {
            // Some headless machines have no renderer. Keep the interaction assertions.
        }
    }
    if (name == L"update-notice" && updateSmoke_) {
        showUpdates(false);
        if (!UpdateMain().IsEnabled() || UpdateChangeCard().Visibility()!=Visibility::Visible ||
            (update_.installed ? (update_.alternate || update_.kind!=L"setup")
                               : (!update_.alternate || update_.kind!=L"portable"))) ExitProcess(235);
        snapshot(update_.installed ? L"update-installed" : L"update");
    } else if (name == L"update" && updateSmoke_) {
        updateCommand(AUD_UPDATE_SWITCH);
    } else if (name == L"update-installed" && updateSmoke_) {
        hideUpdates(true);
    } else if (name==L"chaptergroups" && downloadSmoke_) {
        using namespace Microsoft::UI::Xaml;
        if (ChapterGroup().SelectedIndex()!=12 || chapterPage_!=12 || chapterLabels_.size()!=100 ||
            ChapterGroup().CornerRadius().TopLeft<16 || !ChapterGroup().IsLoaded() ||
            Controls::ToolTipService::GetToolTip(Chapters().Items().GetAt(0).as<DependencyObject>())) ExitProcess(245);
        Controls::TextBlock sample;
        sample.Text(unbox_value<hstring>(ChapterGroup().SelectedItem()));
        sample.FontSize(ChapterGroup().FontSize());
        sample.Measure({500,100});
        const auto inset=ChapterGroup().Padding();
        if (sample.Text()!=L"1201 – 1300" ||
            sample.DesiredSize().Width+inset.Left+inset.Right+34>ChapterGroup().ActualWidth()) ExitProcess(248);
        Root().RequestedTheme(ElementTheme::Dark);
        snapshot(L"chaptergroupsnight");
    } else if (name==L"chaptergroupsnight" && downloadSmoke_) {
        using namespace Microsoft::UI::Xaml;
        if (ChapterGroup().ActualTheme()!=ElementTheme::Dark) ExitProcess(249);
        Root().RequestedTheme(ElementTheme::Default);
        ChapterGroup().SelectedIndex(13);
        if (chapterLabels_.size()!=16) ExitProcess(246);
        album_.chapters=std::move(fixtureChapters_);
        album_.duration=fixtureDuration_;
        findChapters(true);
        renderStatus({});
        if (chapterLabels_.size()!=2 || ChapterGroup().Visibility()!=Visibility::Collapsed) ExitProcess(247);
        download(1);
    } else if (name == L"login") openOffline();
    else if (name == L"access") {
        closeLibrary();
        PasswordInput().Password(L"fixture-password");
        login();
    }
    else if (name==L"home") {
        BookGrid().SelectedIndex(0);
        previewCoverHover(true);
        snapshot(L"browse");
    }
    else if (name==L"browse") {
        if (actions_.size()<3 || !actions_[2].mount) ExitProcess(250);
        const auto art=actions_[2].mount;
        if (art.Translation().x!=0 || art.Translation().y!=0 ||
            art.Scale().x!=1 || art.Scale().y!=1) ExitProcess(250);
        previewCoverHover(false);
        BookGrid().SelectedIndex(-1);
        turn_={true,0,0,{425,64},featureIndex_};
        moveTurn({349,64});
        snapshot(L"turn");
    }
    else if ((name == L"turn" || name == L"classic") &&
             GetEnvironmentVariableW(L"AUDNEXT_TEST_TRANSPARENCY",nullptr,0)>1) {
        if (name==L"turn") {
            if (turn_.step!=1 || featureIndex_!=0) ExitProcess(133);
            finishTurn();
        }
        if (!aud_material_set(7,name==L"turn" ? AUD_MATERIAL_CLASSIC:AUD_MATERIAL_OPAQUE)) ExitProcess(122);
        updateMaterial();
        if (usesGlass()) ExitProcess(122);
        snapshot(name==L"turn" ? L"classic":L"opaque");
    }
    else if (name == L"turn" || name==L"opaque") {
        if (name==L"turn") finishTurn();
        if (name==L"opaque") {
            if (!aud_material_set(7,0)) ExitProcess(122);
            updateMaterial();
        }
        changeFeature(1);
        switchFeed(true,true);
        if (listening_.size()!=3 || featureIndex_!=1 || rows_.size()!=2 || !seriesPage_) ExitProcess(103);
        // A synthetic hover has no input injection and never presses
        // the button. The regular spring and light render into the PNG.
        reflectAt(ContinueDetail(),{17,5},false,false);
        snapshot(L"series");
    }
    else if (name == L"series") {
        clearReflection();
        changeFeature(-1);
        switchFeed(false,true);
        if (featureIndex_!=0 || rows_.size()!=5) ExitProcess(103);
        auto point=AppWindow().Position();
        auto bounds=AppWindow().Size();
        normalBounds_={point.X,point.Y,bounds.Width,bounds.Height};
        const auto scale=Root().XamlRoot().RasterizationScale();
        AppWindow().Resize({static_cast<int32_t>(784*scale),static_cast<int32_t>(585*scale)});
        snapshot(L"narrow");
    }
    else if (name == L"narrow") {
        if (BrowserView().ActualWidth()<920 && !railCompact_) ExitProcess(116);
        AppWindow().MoveAndResize(normalBounds_);
        requestPanel("inbox");
    }
    else if (name == L"inbox") requestPanel("tools");
    else if (name == L"tools") {
        chooseCategory("外观与隐私");
        snapshot(L"toolslide");
    }
    else if (name == L"toolslide") {
        if (selectedGroup_!="外观与隐私") ExitProcess(160);
        snapshot(L"toolstyle");
    }
    else if (name == L"toolstyle") {
        chooseCategory("播放与声音");
        ToolFilter().Text(L"封面 缓存");
        filterTools(true);
        if (std::count_if(toolGroups_.begin(),toolGroups_.end(),[](auto const& group) {
            return group.card.Visibility()==Visibility::Visible;
        })!=1) ExitProcess(99);
        snapshot(L"toolsearch");
    }
    else if (name == L"toolsearch") {
        if (!soleTool_ || soleTool_->action!="storage") ExitProcess(172);
        ToolFilter().Text(L"锁屏");
        filterTools(true);
        if (soleTool_ || ToolEmpty().Visibility()==Visibility::Visible) ExitProcess(173);
        ToolFilter().Text(L"自定义壁纸");
        filterTools(true);
        if (soleTool_ || ToolEmpty().Visibility()!=Visibility::Visible) ExitProcess(174);
        snapshot(L"toolempty");
    }
    else if (name == L"toolempty") {
        findTool(L"播放设置");
        filterTools(true);
        if (ToolEmpty().Visibility()==Visibility::Visible || !soleTool_ || soleTool_->action!="playback") ExitProcess(176);
        findTool(L"");
        filterTools(true);
        requestPanel("account");
    }
    else if (name == L"account") {
        if (!AccountPortrait().Source() || AccountLabel().Text()!=L"示例读者") ExitProcess(241);
        Root().RequestedTheme(Microsoft::UI::Xaml::ElementTheme::Dark);
        snapshot(L"accountnight");
    }
    else if (name == L"accountnight") {
        Root().RequestedTheme(Microsoft::UI::Xaml::ElementTheme::Default);
        requestPanel("points");
    }
    else if (name == L"points") requestPanel("storage");
    else if (name == L"storage") requestPanel("listen",{},{},30);
    else if (name == L"listen") requestPanel("playback");
    else if (name == L"playback") {
        auto state=preferenceFor("playback.jump");
        if (!state || state->keys.size()!=5 || state->selected!=2) ExitProcess(156);
        state->keys[3].Focus(Microsoft::UI::Xaml::FocusState::Keyboard);
        requestPanel("playback.jump",{},{},30);
    }
    else if (name == L"playbackchoices") requestPanel("playback.jump",{},{},15);
    else if (name == L"sound") {
        if (LibraryBack().Visibility()!=Visibility::Visible) ExitProcess(94);
        chooseSettingSound(2);
    }
    else if (name == L"sounddetail") chooseSettingSound(settingsSound_.comparison.destination);
    else if (name == L"transfers") requestPanel("recent");
    else if (name == L"recent") requestPanel("home.edit");
    else if (name == L"shortcuts") requestPanel("sync.center");
    else if (name == L"sync") requestPanel("lists");
    else if (name == L"lists") requestPanel("list.view","20000000-0000-4000-8000-000000000701");
    else if (name == L"listdetail") {
        if (listHandles_.size()!=6 || listHandles_[1].command.arg!=listHandles_[2].command.arg ||
            listHandles_[0].command.arg==listHandles_[1].command.arg) ExitProcess(232);
        movingBook_=0;
        auto point=listHandles_[1].card.TransformToVisual(LibraryScroll()).TransformPoint({30.f,24.f});
        previewListMove(point,false);
        if (!targetBook_ || *targetBook_!=1) ExitProcess(233);
        snapshot(L"listmove");
    }
    else if (name == L"listmove") {
        cancelListMove();
        if (movingBook_ || targetBook_ || listHandles_[0].card.Opacity()!=1.) ExitProcess(234);
        requestPanel("list.catalog","20000000-0000-4000-8000-000000000701/3");
    }
    else if (name == L"listadd") requestPanel("mini");
    else if (name == L"miniprefs") requestPanel("mini.line",{},{},0);
    else if (name == L"appearance") {
        auto preview=materialSample_.get();
        if (!preview) ExitProcess(185);
        reflectAt(preview,{static_cast<float>(preview.ActualWidth()*0.46),42},false,false);
        snapshot(L"materialsample");
    }
    else if (name == L"materialsample") {
        if (usesGlass() && glassMoves() && GetEnvironmentVariableW(L"AUDNEXT_TEST_RENDER",nullptr,0)>1) {
            const auto lens=sampleLight_.get();
            if (!lens || !lens.IsLoaded()) ExitProcess(196);
            if (!lens.Background() || lens.ActualWidth()<48) ExitProcess(197);
            clearReflection();
            if (lens.Background()) ExitProcess(198);
        } else clearReflection();
        if (!readingScale_.host || readingScale_.draft!=100) ExitProcess(165);
        previewReadingScale(120);
        if (readingScale_.draft!=120 || style_.percent!=100 || readingScale_.selected!=2) ExitProcess(166);
        auto y=readingScale_.slider.TransformToVisual(LibraryRows()).TransformPoint({}).Y;
        LibraryScroll().ScrollToVerticalOffset(std::max(0.,y-LibraryScroll().ViewportHeight()/2));
        snapshot(L"readingscale");
    }
    else if (name == L"readingscale") {
        previewReadingScale(readingScale_.original,false);
        if (readingScale_.draft!=100) ExitProcess(167);
        requestPanel("appearance.theme",{},{},2);
    }
    else if (name == L"night") requestPanel("appearance.reset");
    else if (name == L"offline") {
        inlineProbe_=InlineProbe::Empty;
        SearchBox().Text(L"未收录的示例");
    }
    else if (name == L"empty") {
        inlineProbe_=InlineProbe::Returned;
        endSearch();
    }
    else if (name == L"shelf") {
        if (selectedBook()!=0 || rows_.empty() || !rows_.front().quickPlay) ExitProcess(116);
        inlineProbe_=InlineProbe::Playing;
        openBook(rows_.front().id,true);
    }
    else if (name == L"quick") {
        if (NowSkip().ActualWidth()<70 || NowEffects().ActualWidth()<44) ExitProcess(127);
        AppWindow().MoveAndResize(normalBounds_);
        inlineProbe_=InlineProbe::Pausing;
        openBook(rows_.front().id,true);
    }
    else if (name == L"directory") {
        DirectorySearch().Text(L"2");
        filterDirectory();
        if (directoryMatches_.size()!=1 || directoryMatches_[0]!=1 || selectedBook()!=0 || audio_.state!=3)
            ExitProcess(119);
        NowDirectory().Hide();
        setCompact(true);
        auto dark=timerOptions_;
        dark.night=1;
        showTimerOptions(dark);
        snapshot(L"mininight");
    }
    else if (name == L"mininight") {
        auto day=timerOptions_;
        day.night=0;
        showTimerOptions(day);
        openSettings("tools");
    }
    else if (name == L"nowtools") {
        if (!nowSettings_.play || !nowSettings_.play.IsEnabled() || nowSettings_.title.Text().empty() ||
            !toolGroups_.front().grid || toolGroups_.front().commands.at(2).command.arg!=5 ||
            toolGroups_.front().commands.at(4).command.arg!=6) ExitProcess(201);
        ToolFilter().Text(L"跳过片头");
        filterTools(true);
        if (toolGroups_.empty() || !toolGroups_.front().first || toolGroups_.front().pairs ||
            toolGroups_.front().first!=toolGroups_.front().commands.at(1).button) ExitProcess(169);
        ToolFilter().Text(L"");
        filterTools(true);
        requestPanel("tools.now",std::to_string(transportRate_.token),{},4);
    }
    else if (name==L"discover") commitTab(1,1);
    else if (name==L"catalog") {
        Root().RequestedTheme(Microsoft::UI::Xaml::ElementTheme::Dark);
        snapshot(L"catalognight");
    }
    else if (name==L"catalognight") {
        Root().RequestedTheme(Microsoft::UI::Xaml::ElementTheme::Default);
        requestPanel("layout","0",{},AUD_CATALOG);
    }
    else if (name==L"tolist") {
        if (grid_ || selectedBook()!=1) ExitProcess(213);
        requestPanel("layout","1",{},AUD_CATALOG);
    }
    else if (name==L"togrid") {
        if (!grid_ || selectedBook()!=1) ExitProcess(214);
        requestPanel("layout","cover.100",{},AUD_CATALOG);
    }
    else if (name==L"compactcovers") {
        if (!grid_ || selectedBook()!=1 || style_.cover!=100) ExitProcess(215);
        requestPanel("layout","cover.124",{},AUD_CATALOG);
    }
    else if (name==L"matches") commitTab(5,2);
    else if (name==L"filtered") {
        auto at=AppWindow().Position();
        auto size=AppWindow().Size();
        normalBounds_={at.X,at.Y,size.Width,size.Height};
        const auto scale=Root().XamlRoot().RasterizationScale();
        AppWindow().Resize({static_cast<int32_t>(784*scale),static_cast<int32_t>(585*scale)});
        snapshot(L"findcompact");
    }
    else if (name==L"findcompact") {
        if (BrowseHeader().ActualWidth()<702 && Microsoft::UI::Xaml::Controls::Grid::GetRow(ProgressModes())!=1) ExitProcess(205);
        AppWindow().MoveAndResize(normalBounds_);
        changeSearch(256,L"林",false);
    }
    else if (name==L"authors" || name==L"voices") openAlbum();
    else if (name==L"position") changeSearch(512,L"林",false);
    else if (name==L"bindings") {
        auto spot=originHere();
        if (spot.firstVisible.empty() || spot.firstVisible==rows_.front().id) ExitProcess(212);
        focusFirstResult();
        openAlbum();
    }
    else if (name==L"works") SearchBox().Text(L"潮汐");
    else if (name==L"suggest") {
        if (FindPalette().Visibility()!=Visibility::Visible ||
            !moveInHistory(Windows::System::VirtualKey::Down) ||
            !moveInHistory(Windows::System::VirtualKey::Delete)) ExitProcess(206);
    }
    else if (name==L"nomatches") endSearch();
    else if (name == L"skip") {
        previewTrim();
        saveSkip();
    }
    else if (name == L"nightplayer") {
        previewChapterHover(true);
        snapshot(L"chapterhover");
    }
    else if (name == L"chapterhover") {
        previewChapterHover(false);
        albumPage(true);
        if (!readingNotes_ || AlbumNotes().Visibility()!=Visibility::Visible) ExitProcess(118);
        snapshot(L"synopsis");
    }
    else if (name == L"synopsis") {
        albumPage(false);
        if (readingNotes_ || chapterMatches_.size()!=2 || audio_.audible!=frames_) ExitProcess(118);
        JumpTime().UpdateLayout();
        openJumpAt(JumpTime(),1);
        snapshot(L"chapterlocator");
    }
    else if (name == L"chapterlocator") {
        JumpOptions().Hide();
        if (audio_.audible!=frames_) ExitProcess(138);
        rememberDisplay(2, 0);
    }
    else if (name == L"timer") {
        SleepOptions().Hide();
        if (offlineSmoke_) {
            rememberDisplay(2, 1);
            co_return;
        }
        playerStep_ = 2;
        audio(Action::Chapter, 0, album_.chapters[1].offset);
    }
    else if (name == L"notebook") {
        if (!transferSearch_ || transferSearch_->action!="notebook.search" || !shortcut(Windows::System::VirtualKey::F)) ExitProcess(220);
        TransferQuery().Text(L"海边");
        findTransfers();
    }
    else if (name == L"notequery") {
        TransferQuery().Text(L"");
        findTransfers();
    }
    else if (name == L"notepick") requestPanel("marks");
    else if (name == L"albumbookmarks") requestPanel("lists");
    else if (name == L"listoffline") requestPanel("transfers.sort","1");
    else if (name == L"saved") {
        if (!transferSearch_ || !shortcut(Windows::System::VirtualKey::F)) ExitProcess(211);
        TransferQuery().Text(L"山海");
        TransferQuery().Text(L"暮色");
        findTransfers();
    }
    else if (name == L"queuefind") {
        TransferQuery().Text(L"");
        findTransfers();
    }
    else if (name == L"queueclear") requestPanel("batch.remove");
    else if (name == L"cleanup") {
        closeLibrary();
        openRates(false);
        snapshot(L"rate");
    }
    else if (name == L"rate") {
        RateOptions().Hide();
        VolumeOptions().ShowAt(VolumeButton());
        snapshot(L"volume");
    }
    else if (name == L"volume") {
        VolumeOptions().Hide();
        RepeatOptions().ShowAt(RepeatButton());
        snapshot(L"repeat");
    }
    else if (name == L"repeat") {
        RepeatOptions().Hide();
        captionTest_ = 1;
        openCaptions();
    }
    else if (name == L"captions") {
        toggleRoom();
        if (!room_ || !roomReading_ || audio_.state!=3) ExitProcess(112);
        snapshot(L"focus");
    }
    else if (name == L"focus") {
        if (size && size<MAX_PATH) checkRoomScrub(true);
        snapshot(L"focusscrub");
    }
    else if (name == L"focusscrub") {
        if (size && size<MAX_PATH) checkRoomScrub(false);
        browseRoom(2);
        snapshot(L"focusroll");
    }
    else if (name == L"focusroll") {
        if (roomManual_==2) browseRoom(1);
        checkRoomPull(true);
        snapshot(L"focuspull");
    }
    else if (name == L"focuspull") {
        checkRoomPull(false);
        snapshot(L"focusbrowse");
    }
    else if (name == L"focusbrowse") {
        if (roomManual_!=5 || audio_.audible!=frames_) ExitProcess(117);
        if (size && size<MAX_PATH && !shortcut(Windows::System::VirtualKey::J)) ExitProcess(138);
        snapshot(L"focuslocator");
    }
    else if (name == L"focuslocator") {
        if (size && size<MAX_PATH) {
            if (!room_ || roomManual_!=5 || locator_.mode!=1 || locator_.at!=10700 ||
                JumpSlider().Value()!=2700 || audio_.audible!=frames_) ExitProcess(138);
            JumpOptions().Hide();
        }
        const auto point=AppWindow().Position();
        const auto bounds=AppWindow().Size();
        normalBounds_={point.X,point.Y,bounds.Width,bounds.Height};
        const auto scale=Root().XamlRoot().RasterizationScale();
        previewText_=style_.percent;
        style_.percent=150;
        AppWindow().Resize({static_cast<int32_t>(768*scale),static_cast<int32_t>(585*scale)});
        browseRoom(1);
        snapshot(L"focuscompact");
    }
    else if (name == L"focuscompact") {
        if (roomManual_!=6 || audio_.audible!=frames_) ExitProcess(141);
        style_.percent=previewText_;
        AppWindow().MoveAndResize(normalBounds_);
        followRoom();
        if (roomManual_!=-1) ExitProcess(117);
        roomText_=false;
        followRoom();
        if (roomReading_ || roomCount_!=2 || audio_.audible!=frames_) ExitProcess(113);
        snapshot(L"focuschapters");
    }
    else if (name == L"focuschapters") {
        roomText_=true;
        exitRoom(true);
        if (room_ || CaptionPanel().Visibility()!=Visibility::Visible || audio_.state!=3) ExitProcess(113);
        closeCaptions();
        toggleRoom();
        if (!room_) ExitProcess(139);
        snapshot(L"focusenter");
    }
    else if (name == L"focusenter") {
        exitRoom(false);
        snapshot(L"focusreturn");
    }
    else if (name == L"focusreturn") {
        if (room_ || AlbumBody().Visibility()!=Visibility::Visible || audio_.audible!=frames_) ExitProcess(139);
        previewAlbum_=true;
        scrubPreview(false,12000);
        snapshot(L"seek");
    }
    else if (name == L"seek") {
        if (audio_.state!=3 || audio_.audible!=frames_) ExitProcess(117);
        beginFine(false,60);
        moveFine(114);
        snapshot(L"fine");
    }
    else if (name==L"fine") {
        if (!fine_.held || fine_.target==fine_.origin || audio_.state!=3 || audio_.audible!=frames_) ExitProcess(132);
        finishFine(false);
        if (fine_.held || scrub_.IsRunning() || static_cast<int64_t>(SeekBar().Value())!=audio_.position) ExitProcess(132);
        previewDrag(true);
        snapshot(L"drag");
    }
    else if (name == L"drag") {
        if (audio_.state!=3 || audio_.audible!=frames_ || audio_.position>=12000 || !scrub_.IsRunning())
            ExitProcess(128);
        playerStep_=-3;
        previewDrag(false);
    }
    else if (name==L"chapter") {
        if (audio_.state!=3 || audio_.position!=12000 || audio_.audible!=frames_) ExitProcess(135);
        clearPreview();
        beginFine(false,60);
        moveFine(114);
        if (!fine_.held || fine_.target!=12054) ExitProcess(135);
        playerStep_=-7;
        finishFine(true);
    }
    else if (name == L"rewind") {
        clearReflection();
        if (audio_.state!=3 || audio_.audible!=frames_ || audio_.position!=0) ExitProcess(129);
        clearPreview();
        playerStep_=-5;
        using Key=Windows::System::VirtualKey;
        if (!shortcut(Key::Number2) || !shortcut(Key::Number2) || !shortcut(Key::Number1)) ExitProcess(133);
    }
    else if (name == L"speedstep") {
        playerStep_=-6;
        if (!shortcut(Windows::System::VirtualKey::Number1)) ExitProcess(133);
    }
    else if (name == L"player" && offlineSmoke_) {
        auto point=AppWindow().Position();
        auto bounds=AppWindow().Size();
        normalBounds_={point.X,point.Y,bounds.Width,bounds.Height};
        const auto scale=Root().XamlRoot().RasterizationScale();
        AppWindow().Resize({static_cast<int32_t>(768*scale),static_cast<int32_t>(585*scale)});
        snapshot(L"compact");
    }
    else if (name == L"compact") {
        AppWindow().MoveAndResize(normalBounds_);
        toggleRoom();
        snapshot(L"focuscalm");
    }
    else if (name == L"focuscalm") {
        wakeRoom();
        leaveAlbum();
    }
    else if (name == L"player") leaveAlbum();
    else if (name == L"background") {
        if (offlineSmoke_) SearchBox().Text(L"林舟");
        remote(Windows::Media::SystemMediaTransportControlsButton::Pause);
    }
    else if (name == L"mini" && offlineSmoke_) {
        if (!shortcut(Windows::System::VirtualKey::C)) ExitProcess(153);
        snapshot(L"miniline");
    }
    else if (name == L"miniline") {
        if (!compact_ || !singleLine_ || !activePlayer() || NowSeek().ActualWidth()<350 ||
            NowPrevious().Visibility()==Visibility::Visible || Root().ActualHeight()>145) ExitProcess(154);
        if (!shortcut(Windows::System::VirtualKey::L)) ExitProcess(150);
        snapshot(L"minidirectory");
    }
    else if (name == L"minidirectory") {
        if (!NowDirectory().IsOpen() || !compact_ || !activePlayer()) ExitProcess(151);
        DirectorySearch().Text(L"2");
        filterDirectory();
        if (directoryMatches_.size()!=1 || directoryMatches_.front()!=1) ExitProcess(152);
        NowDirectory().Hide();
        showMiniTools();
        snapshot(L"minitools");
    }
    else if (name == L"minitools") {
        if (!singleLine_ || !MiniTools().IsOpen() || miniTools_.size()!=6 || miniTools_[3].detail.Text().empty())
            ExitProcess(186);
        chooseMiniTool(3);
    }
    else if (name == L"minitimer") {
        if (!singleLine_ || !compact_ || !activePlayer() || !SleepOptions().IsOpen() || !FinishChapter().IsOn()) ExitProcess(132);
        timerTab(true,true);
        snapshot(L"minicount");
    }
    else if (name == L"minicount") {
        if (!timerTab_ || sleep_.mode!=1 || !SleepOptions().IsOpen() || CountForm().Visibility()!=Visibility::Visible) ExitProcess(161);
        SleepOptions().Hide();
        readPlayingSkip();
    }
    else if (name == L"miniskip") {
        SkipOptions().Hide();
        openSound(true);
    }
    else if (name == L"minisound") {
        if (!singleLine_ || !compact_ || !SoundOptions().IsOpen() || !activePlayer() || !SoundFast().IsOn()) ExitProcess(125);
        chooseSound(0);
    }
    else if (name == L"mini") expandPlayer();
}

void MainWindow::checkOnline() {
    if ((grid_ ? BookGrid().Items().Size() : BookList().Items().Size()) != 1 || rows_.size() != 1) ExitProcess(30 + checkStep_);
    switch (checkStep_++) {
    case 0:
        if (rows_[0].favorite != 1) ExitProcess(40);
        selectSection(AUD_LISTENING);
        break;
    case 1:
        if (rows_[0].subtitle != "已听 25%") ExitProcess(41);
        selectSection(AUD_CATALOG);
        break;
    case 2:
        if (rows_[0].favorite != 0) ExitProcess(42);
        if (grid_) BookGrid().SelectedIndex(0); else BookList().SelectedIndex(0);
        favorite();
        break;
    case 3:
        if (rows_[0].favorite != 1) ExitProcess(43);
        SearchBox().Text(L"森林");
        break;
    case 4:
        if (!Next().IsEnabled() || rows_[0].title != "森林来信") ExitProcess(44);
        request(1);
        break;
    case 5:
        if (!Previous().IsEnabled() || Next().IsEnabled() || rows_[0].title != "森林回声") ExitProcess(45);
        request(0);
        break;
    case 6:
        if (Previous().IsEnabled() || rows_[0].title != "森林来信") ExitProcess(46);
        if (grid_) BookGrid().SelectedIndex(0); else BookList().SelectedIndex(0);
        openAlbum();
        break;
    default: ExitProcess(47);
    }
}
}
