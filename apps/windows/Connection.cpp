#include "pch.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
#include <filesystem>
#include <fstream>
#include "MainWindow.xaml.h"
#include <winrt/Windows.Networking.h>
#include <winrt/Windows.Networking.Connectivity.h>
#include <winrt/Windows.Data.Json.h>
#include <winrt/Windows.ApplicationModel.DataTransfer.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Windows::Networking::Connectivity::NetworkInformation;
namespace {
void publishNetwork() {
    aud_network_changed("");
    try {
        using namespace Windows::Networking::Connectivity;
        auto profile = NetworkInformation::GetInternetConnectionProfile();
        if (!profile) {
            // Local-only connections may still reach a private library.
            aud_network_cost(NetworkInformation::GetConnectionProfiles().Size() ? 0 : 3);
        } else {
            auto cost = profile.GetConnectionCost();
            const auto type = cost.NetworkCostType();
            const bool limited = type == NetworkCostType::Fixed || type == NetworkCostType::Variable ||
                cost.Roaming() || cost.OverDataLimit() || cost.ApproachingDataLimit() ||
                cost.BackgroundDataUsageRestricted();
            aud_network_cost(limited ? 2 : type == NetworkCostType::Unrestricted ? 1 : 0);
        }
    } catch (hresult_error const&) { aud_network_cost(0); }
    try {
        std::string addresses;
        for (auto const& host : NetworkInformation::GetHostNames()) {
            auto info = host.IPInformation();
            if (!info) continue;
            auto adapter = info.NetworkAdapter();
            if (!adapter) continue;
            const auto kind = adapter.IanaInterfaceType();
            if (kind == 6 || kind == 71) addresses += winrt::to_string(host.CanonicalName()) + " ";
        }
        aud_network_changed(addresses.c_str());
    } catch (hresult_error const&) { /* Leave cleartext connections disabled. */ }
}

ContentDialog prompt(UIElement const& root, hstring const& title) {
    ContentDialog box;
    box.XamlRoot(root.XamlRoot());
    box.Title(box_value(title));
    box.CloseButtonText(L"取消");
    box.DefaultButton(ContentDialogButton::Close);
    return box;
}
}

void MainWindow::setupAccount() {
    AccountAccess().Click([this](auto&&,auto&&) { openAccess(); });
    RecentLogin().Click([this](auto&&,auto&&) { requestPanel("accounts"); });
    ProfileButton().Click([this](auto&&,auto&&) { requestPanel("account"); });
    AccountButton().Click([this](auto&&,auto&&) { requestPanel("accounts"); });
    LanButton().Click([this](auto&&,auto&&) {
        if (lanGrant_ && lanGrant_ == aud_network_generation()) requestPanel("network", {}, {}, 0);
        else confirmLAN(true);
    });
    try {
        networkToken_ = NetworkInformation::NetworkStatusChanged([weak=get_weak(),ui=Root().DispatcherQueue()](auto&&) {
            publishNetwork();
            ui.TryEnqueue([weak] {
                if (auto self = weak.get()) {
                    self->lanGrant_ = 0;
                    if (self->LanButton().Visibility() == Visibility::Visible)
                        self->LanStatus().Text(L"未加密 · 重新确认");
                }
            });
        });
        publishNetwork();
    } catch (hresult_error const&) { aud_network_changed(""); }
}

void MainWindow::openAccess() {
    if (busy_ || LoginView().Visibility()!=Visibility::Visible) return;
    auto site = winrt::to_string(SiteBox().Text());
    auto name = winrt::to_string(AccountBox().Text());
    if (site.empty() || name.empty()) {
        LoginStatus().Text(L"请先填写站点地址和账号");
        (site.empty() ? SiteBox() : AccountBox()).Focus(FocusState::Programmatic);
        return;
    }
    uint64_t grant{};
    if (site.starts_with("http://")) {
        if (!lanGrant_ || site!=lanSite_ || lanGrant_ != aud_network_generation()) {
            confirmLAN(false,true);
            return;
        }
        grant = lanGrant_;
    }
    PasswordInput().Password(L"");
    LoginStatus().Text(L"正在连接账号服务…");
    requestPanel("access.open",std::move(site),std::move(name),static_cast<int64_t>(grant));
}

winrt::fire_and_forget MainWindow::confirmLAN(bool reconnect, bool accountAccess) {
    auto lifetime = get_strong();
    auto generation = aud_network_generation();
    auto site = SiteBox().Text();
    try {
        auto dialog = prompt(Root(), generation ? L"此局域网站点未加密" : L"请先连接可信的 Wi-Fi 或有线网络");
        if (generation) {
            dialog.Content(box_value(site + L"\n密码和登录凭据将以明文传输，局域网中的其他人可能看到它们。请优先使用 HTTPS。切换网络或退出应用后需重新确认。"));
            dialog.PrimaryButtonText(L"确认并连接");
        } else dialog.Content(box_value(hstring(L"HTTP 仅支持局域网私有 IP 和端口。")));
        auto answer = co_await dialog.ShowAsync();
        if (!generation || answer != ContentDialogResult::Primary || generation != aud_network_generation() ||
            site != SiteBox().Text()) co_return;
        lanSite_ = winrt::to_string(site);
        lanGrant_ = generation;
        if (reconnect) requestPanel("network", {}, {}, static_cast<int64_t>(generation));
        else if (accountAccess) openAccess();
        else connect(generation);
    } catch (hresult_error const&) { LoginStatus().Text(L"无法打开风险确认，请稍后重试"); }
}

void MainWindow::requestPanel(std::string operation, std::string key, std::string value, int64_t arg) {
    if (operation == "about.check") { showUpdates(true); return; }
    if (busy_) return;
    if (operation=="discover" && !offline_ && !demo_) {
        if (LibraryOverlay().Visibility()==Visibility::Visible) closeLibrary();
        if (AlbumView().Visibility()==Visibility::Visible) {
            resetAlbum();
            unlinkShelfCover();
            BrowserView().Visibility(Visibility::Visible);
            renderTransport();
        }
        selectSection(discoverSection);
        return;
    }
    hideHistory();
    Request job;
    job.action = Action::Panel;
    if (operation != "accounts" && operation != "accounts.remove" && operation != "network") {
        if (LibraryOverlay().Visibility() == Visibility::Visible)
            job.panelOffset = static_cast<int64_t>(LibraryScroll().VerticalOffset());
        const bool material=std::any_of(materialControls_.begin(),materialControls_.end(),
            [&](auto const& item){return item.first.action==operation;});
        if (!material && !preferenceFor(operation) && operation!="mini.line" &&
            !(settingsSound_.ring && operation.starts_with("sound.")) &&
            !(readingScale_.host && operation=="appearance.font")) {
            LibraryWait().IsActive(true);
            LibraryRows().IsHitTestVisible(false);
        }
    }
    job.operation = std::move(operation);
    job.item = std::move(key);
    job.query = std::move(value);
    job.at = arg;
    busy_ = true;
    enqueue(std::move(job));
}

MainWindow::Result MainWindow::executePanel(AudReader* reader, Request const& job) {
    Result result;
    const char* data = nullptr;
    if (job.operation=="avatar.choose") {
        try {
            std::ifstream file(std::filesystem::path(job.path),std::ios::binary|std::ios::ate);
            const auto length=static_cast<int64_t>(file.tellg());
            if (!file || length<=0 || length>16*1024*1024) {
                result.error="请选用不超过 16 MB 的有效图片"; return result;
            }
            std::vector<uint8_t> bytes(static_cast<size_t>(length));
            file.seekg(0);
            if (!file.read(reinterpret_cast<char*>(bytes.data()),length)) {
                result.error="无法读取所选图片"; return result;
            }
            data=aud_reader_avatar_preview(reader,job.item.c_str(),bytes.data(),static_cast<uint32_t>(bytes.size()));
        } catch (std::exception const&) { result.error="无法打开图片"; return result; }
    } else if (job.action != Action::Panel || job.operation == "network" || job.operation.starts_with("accounts") ||
               job.operation == "layout" || job.operation == "instant.add" || job.operation == "home.preview" || job.operation == "badge") {
        data = aud_reader_panel(reader, job.operation.c_str(), job.item.c_str(), job.query.c_str(), job.at);
    } else {
        data = aud_reader_visit_panel(reader, job.operation.c_str(), job.item.c_str(), job.query.c_str(), job.at, job.panelOffset);
    }
    if (!data) {
        result.error = aud_reader_error(reader);
        result.signedOut = !aud_reader_active(reader) && !job.operation.starts_with("accounts") && !job.operation.starts_with("access.");
        return result;
    }
    try {
        auto root = Windows::Data::Json::JsonObject::Parse(winrt::to_hstring(data));
        auto buttons = [](auto const& object) {
            std::vector<PanelCommand> list;
            for (auto const& item : object.GetNamedArray(L"actions")) {
                auto command = item.GetObject();
                auto text = [&](wchar_t const* name) { return winrt::to_string(command.GetNamedString(name)); };
                auto field = [&](wchar_t const* name) { return command.HasKey(name) ? text(name) : std::string{}; };
                list.push_back({text(L"label"), text(L"action"), text(L"key"), text(L"confirm"),
                    text(L"prompt"), text(L"value"), static_cast<int64_t>(command.GetNamedNumber(L"arg")),
                    field(L"icon"),field(L"tone"),field(L"hint"),field(L"keywords"),
                    static_cast<uint32_t>(command.GetNamedNumber(L"badge",0.)),
                    command.GetNamedBoolean(L"enter",false)});
            }
            return list;
        };
        auto& p = result.panel;
        p.actions = buttons(root);
        if (root.HasKey(L"previous")) {
            p.previous = winrt::to_string(root.GetNamedString(L"previous"));
            p.offset = static_cast<int64_t>(root.GetNamedNumber(L"offset"));
        }
        p.navigate = winrt::to_string(root.GetNamedString(L"navigate"));
        p.title = winrt::to_string(root.GetNamedString(L"title"));
        p.note = winrt::to_string(root.GetNamedString(L"note"));
        p.next = winrt::to_string(root.GetNamedString(L"next"));
        p.value = static_cast<int64_t>(root.GetNamedNumber(L"value"));
        p.flags = static_cast<int>(root.GetNamedNumber(L"flags"));
        if (root.HasKey(L"reading")) {
            auto reading=root.GetNamedObject(L"reading");
            auto field=[&](wchar_t const* name) { return winrt::to_string(reading.GetNamedString(name)); };
            p.reading=ReadingSummary{field(L"kind"),field(L"headline"),field(L"caption"),field(L"query"),
                                     field(L"placeholder"),field(L"location"),field(L"empty"),field(L"guidance")};
        }
        if (root.HasKey(L"transfers")) {
            auto totals = root.GetNamedObject(L"transfers");
            auto count = [&](wchar_t const* key){ return static_cast<int>(totals.GetNamedNumber(key)); };
            p.transfers = TransferSummary{count(L"ready"), count(L"pending"), count(L"paused"), count(L"failed"),
                                          winrt::to_string(totals.GetNamedString(L"size")),
                                          winrt::to_string(totals.GetNamedString(L"duration")),
                                          winrt::to_string(totals.GetNamedString(L"free")),
                                          winrt::to_string(totals.GetNamedString(L"query")),
                                          winrt::to_string(totals.GetNamedString(L"location")),
                                          count(L"count"), count(L"due"),count(L"refresh"),totals.GetNamedBoolean(L"offline")};
        }
        if (p.flags==21 || p.flags==22) {
            std::unique_ptr<AudImage,decltype(&aud_image_free)> image{aud_reader_avatar(reader),aud_image_free};
            if (image) {
                auto source=aud_image_bytes(image.get());
                auto size=aud_image_size(image.get());
                if (source && size) p.picture.assign(source,source+size);
            }
        }
        for (auto const& entry : root.GetNamedArray(L"rows")) {
            auto r = entry.GetObject();
            p.rows.push_back({winrt::to_string(r.GetNamedString(L"key")),
                winrt::to_string(r.GetNamedString(L"title")), winrt::to_string(r.GetNamedString(L"info")),
                winrt::to_string(r.GetNamedString(L"detail")), static_cast<int64_t>(r.GetNamedNumber(L"at")),
                static_cast<int>(r.GetNamedNumber(L"flags")), buttons(r)});
            if (r.HasKey(L"emblem")) p.rows.back().emblem=winrt::to_string(r.GetNamedString(L"emblem"));
            if (r.HasKey(L"paper")) {
                auto paper=r.GetNamedObject(L"paper");
                auto& row=p.rows.back();
                row.statusLabel=winrt::to_string(paper.GetNamedString(L"badge"));
                row.number=winrt::to_string(paper.GetNamedString(L"number"));
                row.paperCover=winrt::to_string(paper.GetNamedString(L"cover"));
                row.warning=paper.GetNamedBoolean(L"warning");
                row.fraction=static_cast<int>(paper.GetNamedNumber(L"progress"));
                if (!row.paperCover.empty() && !row.paperCover.starts_with("reading/")) {
                    auto known=std::find_if(p.rows.begin(),p.rows.end()-1,[&](auto const& v){return v.paperCover==row.paperCover;});
                    if (known!=p.rows.end()-1) row.cover=known->cover;
                    else {
                        std::unique_ptr<AudImage,decltype(&aud_image_free)> image{
                            aud_reader_transfer_cover(reader,row.paperCover.c_str()),aud_image_free};
                        if (image) {
                            auto source=aud_image_bytes(image.get());
                            auto bytes=aud_image_size(image.get());
                            if (source && bytes) row.cover.assign(source,source+bytes);
                        }
                    }
                }
            }
            if (r.HasKey(L"transfer")) {
                auto transfer=r.GetNamedObject(L"transfer");
                auto& row=p.rows.back();
                row.statusLabel=winrt::to_string(transfer.GetNamedString(L"label"));
                row.caption=winrt::to_string(transfer.GetNamedString(L"caption"));
                row.warning=transfer.GetNamedBoolean(L"warning");
                row.listened=static_cast<int>(transfer.GetNamedNumber(L"listened"));
                bool retained=std::find(job.transferCovers.begin(),job.transferCovers.end(),row.key)!=job.transferCovers.end();
                std::unique_ptr<AudImage,decltype(&aud_image_free)> cover{
                    retained ? nullptr : aud_reader_transfer_cover(reader,row.key.c_str()),aud_image_free};
                if (cover) {
                    auto source=aud_image_bytes(cover.get());
                    auto bytes=aud_image_size(cover.get());
                    if (source && bytes) row.cover.assign(source,source+bytes);
                }
            }
            if (r.HasKey(L"meter")) {
                auto meter = r.GetNamedObject(L"meter");
                p.rows.back().state=static_cast<int>(meter.GetNamedNumber(L"state"));
                p.rows.back().fraction=static_cast<int>(meter.GetNamedNumber(L"fraction"));
            }
        }
    } catch (hresult_error const&) { result.error = "无法读取内容"; }
    return result;
}

void MainWindow::displayPanel(Request const& job, Result const& result) {
    auto const& p = result.panel;
    if ((job.operation=="transfers.remove" || job.operation=="batch.next") && download_.local &&
        result.download.state>=0 && result.downloadTitle.empty() && AlbumView().Visibility()==Visibility::Visible)
        localAlbumRemoved_=true;
    if (p.navigate=="playing" || p.navigate=="detail") localAlbumRemoved_=false;
    LibraryWait().IsActive(false);
    LibraryRows().IsHitTestVisible(true);
    if (offlineSmoke_ && job.operation=="marks.add") {
        if (!result.error.empty()) ExitProcess(98);
        if (job.at==9600) requestPanel("marks.add",playing_.key,"回家时再听这段雨声。\n第一遍听见屋檐滴水，第二遍才听清脚步。\n再往后，远处有人轻轻关上了窗。\n下次从这里开始。",13600);
        else requestPanel("notebook");
        return;
    }
    if (offlineSmoke_ && job.operation=="transfers" && job.item=="live") {
        if (!p.transfers || p.transfers->query!=job.query || p.rows.size()!=(job.query.empty()?4u:1u) ||
            (!job.query.empty() && p.rows[0].state!=5)) ExitProcess(212);
        renderLibrary(p);
        if (TransferQuery().Text()!=winrt::to_hstring(job.query)) ExitProcess(213);
        snapshot(job.query.empty() ? L"queueclear":L"queuefind");
        return;
    }
    if (offlineSmoke_ && job.operation=="batch.remove") {
        auto pick=std::find_if(p.actions.begin(),p.actions.end(),[](auto const& c){return c.action=="batch.failed";});
        if (pick==p.actions.end()) ExitProcess(215);
        requestPanel(pick->action,pick->key);
        return;
    }
    if (offlineSmoke_ && job.operation=="batch.failed") {
        if (p.rows.size()!=3 || p.rows[1].flags!=1 || p.rows[1].state!=5 || p.rows[0].flags || p.rows[2].flags)
            ExitProcess(216);
        renderLibrary(p);
        snapshot(L"cleanup");
        return;
    }
    if (offlineSmoke_ && job.operation=="transfers.sort") {
        if (!p.transfers || p.transfers->ready!=1 || p.rows.size()!=4 || p.rows.front().fraction!=10000 || p.rows[1].state!=3 || p.rows[2].state!=5 || !p.rows[3].warning) ExitProcess(119);
        renderLibrary(p);
        snapshot(L"saved");
        return;
    }
    if (offlineSmoke_ && job.operation=="notebook.search") {
        if (!p.reading || p.reading->query!=job.query || p.rows.size()!=(job.query.empty()?3u:1u)) ExitProcess(221);
        renderLibrary(p);
        if (job.query.empty()) {
            if (!transferSearch_) ExitProcess(223);
            requestPanel("notebook.select",transferSearch_->key);
        } else snapshot(L"notequery");
        return;
    }
    if (offlineSmoke_ && job.operation=="notebook.select") {
        auto all=std::find_if(p.actions.begin(),p.actions.end(),[](auto const& c){return c.action=="notebook.pick";});
        if (all==p.actions.end()) ExitProcess(224);
        requestPanel(all->action,all->key);
        return;
    }
    if (offlineSmoke_ && job.operation=="notebook.pick") {
        if (p.rows.size()!=3 || p.rows[0].flags!=1 || p.rows[1].flags!=1 || p.rows[2].flags!=1) ExitProcess(225);
        renderLibrary(p);
        snapshot(L"notepick");
        return;
    }
    if (offlineSmoke_ && job.operation=="marks") {
        if (p.rows.size()!=3 || p.rows[1].fraction!=6000) ExitProcess(226);
        renderLibrary(p);
        snapshot(L"albumbookmarks");
        return;
    }
    if (offlineSmoke_ && job.operation=="lists") {
        if (p.rows.size()!=5 || std::any_of(p.actions.begin(),p.actions.end(),
            [](auto const& c){return c.action=="list.create";})) ExitProcess(227);
        renderLibrary(p);
        snapshot(L"listoffline");
        return;
    }
    if (offlineSmoke_ && job.operation=="notebook") {
        if (!result.error.empty() || p.rows.size()!=3) ExitProcess(98);
        renderLibrary(p);
        snapshot(L"notebook");
        return;
    }
    if (job.operation=="instant.add") {
        if (offlineSmoke_) {
            if (!result.error.empty() || p.navigate!="marked") ExitProcess(98);
            requestPanel("marks.add",playing_.key,"记下海边的这段对话，明天再听一遍。",9600);
            return;
        }
        if (playing_.key==job.item && activePlayer()) {
            markResult_=winrt::to_hstring(result.error.empty() ? p.note : result.error);
            markUntil_=GetTickCount64()+2700;
            if (follows_) renderStatus(audio_);
            renderTransport();
        }
        return;
    }
    if (p.navigate=="batch" && result.error.empty()) {
        downloadsEdited_=true;
        batchActive_=true;
        LibraryClose().Content(winrt::box_value(hstring(stopBatch_ ? L"正在停止…" : L"停止后续")));
        LibraryTitle().Text(winrt::to_hstring(p.title));
        LibraryNote().Text(winrt::to_hstring(p.note));
        LibraryRows().Children().Clear();
        ProgressBar progress;
        progress.Maximum(10000);
        progress.Value(static_cast<double>(p.value));
        progress.Height(6);
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(progress,LibraryTitle().Text());
        LibraryRows().Children().Append(progress);
        LibraryScroll().ScrollToVerticalOffset(0);
        requestPanel(stopBatch_ ? "batch.stop" : "batch.next",p.next);
        return;
    }
    if (batchActive_) {
        batchActive_=stopBatch_=false;
        LibraryClose().Content(winrt::box_value(hstring(L"完成")));
    }
    auto message = LibraryOverlay().Visibility() == Visibility::Visible ? LibraryNote() :
        LoginView().Visibility() == Visibility::Visible ? LoginStatus() :
        AlbumView().Visibility() == Visibility::Visible ? PlayerStatus() : Status();
    if (!result.error.empty()) {
        if (downloadSmoke_) ExitProcess(92);
        if (readingScale_.host && job.operation=="appearance.font") previewReadingScale(readingScale_.original,false);
        message.Visibility(Visibility::Visible);
        message.Text(winrt::to_hstring(result.error));
        if (auto setting=preferenceFor(job.operation)) showPreference(*setting);
        for (auto const& [command,view]:materialControls_) {
            if (command.action!=job.operation) continue;
            if (auto key=view.try_as<ToggleSwitch>()) key.IsOn(command.arg==0);
        }
        if (job.operation.starts_with("sound.")) restoreSoundPanel();
        if (job.operation == "network") lanGrant_ = 0;
        if (settingsFromMini_ && LibraryOverlay().Visibility()!=Visibility::Visible) {
            settingsFromMini_=false;
            if (activePlayer()) setCompact(true);
        }
        return;
    }
    if (job.operation.starts_with("home.") && currentSection()==AUD_HOME &&
        BrowserView().Visibility()==Visibility::Visible && !demo_ && !offline_) showHomeLinks(result.homeLinks);
    if (p.flags == 41) {
        accessTicket_ = p.value;
        LoginStatus().Text(L"请使用当前密码登录");
    }
    if (job.operation == "accounts") chooseAccount(p);
    else if (job.operation == "accounts.remove") {
        if (p.flags == 1) showLogin(L"已移除当前账号记录并退出");
        if (LoginView().Visibility() == Visibility::Visible) {
            AccountBox().Text(L"");
            SiteBox().Text(L"");
            PasswordInput().Password(L"");
            LoginStatus().Text(L"已清除账号记录");
        } else Status().Text(L"已清除账号记录");
    } else if (job.operation == "network") {
        if (p.flags == 1) {
            LanStatus().Text(L"未加密 · 暂停");
            request(0);
        } else {
            lanGrant_ = 0;
            LanStatus().Text(L"未加密 · 重新确认");
            Status().Text(L"局域网连接已暂停，本机下载仍可收听");
        }
    } else if (p.navigate == "reauth") {
        RememberLogin().IsChecked(false);
        showLogin(winrt::to_hstring(p.note));
    } else if (p.navigate == "save") {
        busy_=true;
        std::string destination;
        try { destination=winrt::to_string(chooseExport(p.value,p.flags==1)); }
        catch (...) { destination.clear(); }
        busy_=false;
        if (!worker_.get_stop_token().stop_requested() && LibraryOverlay().Visibility()==Visibility::Visible)
            requestPanel("export.save",p.next,std::move(destination));
    } else if (p.navigate == "saved") {
        LibraryNote().Text(winrt::to_hstring(p.note));
    } else if (p.navigate == "layout") {
        if (p.value == currentSection() && !demo_) {
            changeBookLayout(p.flags!=0);
            if (downloadSmoke_ && catalogStep_==1 && currentSection()==AUD_CATALOG) {
                if (job.item=="cover.100") snapshot(L"compactcovers");
                else if (job.item=="cover.124") request(1);
                else snapshot(grid_ ? L"togrid":L"tolist");
            } else if (downloadSmoke_ && catalogStep_==3 && currentSection()==AUD_CATALOG) {
                if (grid_) ExitProcess(216);
                changeSearch(0,L"林",true);
            }
        }
    } else if (p.navigate == "verify" && !p.actions.empty()) {
        busy_=true;
        LibraryNote().Text(L"等待人机验证…");
        verifyPanel(p.actions.front(),p.next);
    } else if (p.navigate == "copy") {
        try {
            Windows::ApplicationModel::DataTransfer::DataPackage clipboard;
            clipboard.SetText(winrt::to_hstring(p.note));
            Windows::ApplicationModel::DataTransfer::Clipboard::SetContent(clipboard);
            LibraryNote().Text(job.operation.ends_with(".copy") ? L"备注已复制" : L"链接已复制");
        } catch (hresult_error const&) { LibraryNote().Text(L"无法写入剪贴板"); }
    } else if (p.navigate=="player.tool" && job.operation=="tools.now") {
        openPlayerTool(p);
        if (offlineSmoke_) {
            if (!compact_ || !activePlayer() || audio_.state!=3 || settingsFromMini_ ||
                LibraryOverlay().Visibility()==Visibility::Visible || p.next!=std::to_string(transportRate_.token)) ExitProcess(171);
            setCompact(false);
            inlineProbe_=InlineProbe::Done;
            openAlbum();
        }
    } else if (p.navigate == "close" || p.navigate == "captions.cleared") {
        closeLibrary();
        if (p.navigate == "captions.cleared") closeCaptions();
    } else if (p.navigate == "updates") {
        showUpdates(true);
    } else if (p.navigate == "releases") {
        Windows::System::Launcher::LaunchUriAsync(Windows::Foundation::Uri(L"https://github.com/hicocos/Audnext-Desktop/releases"));
    } else if (p.navigate == "search") {
        closeLibrary();
        changeSearch(static_cast<uint32_t>(p.value),winrt::to_hstring(p.note),true);
    } else if (p.navigate == "library") {
        closeLibrary();
        searchOrigin_.reset();
        contributor_.reset();
        ScopeLabel().Text(winrt::to_hstring(p.title));
        if (currentSection() == AUD_SHELF || currentSection() == AUD_DOWNLOADS) {
            switching_ = true;
            SearchBox().Text(L"");
            SearchBox().PlaceholderText(L"搜书名、作者或粘贴书籍链接");
            selectSection(AUD_HOME);
            switching_ = false;
        }
        request(0,false,true);
    } else if (p.navigate == "detail") {
        recordsEdited_=false;
        closeLibrary();
        resetAlbum();
        BrowserView().Visibility(Visibility::Visible);
        Request detail;
        detail.action = Action::Detail;
        detail.item = p.next;
        busy_ = true;
        BrowserView().IsHitTestVisible(false);
        Status().Text(L"正在读取专辑…");
        enqueue(std::move(detail));
    } else if (p.navigate == "playing") {
        closeLibrary();
        Request reopen;
        reopen.action = Action::Reopen;
        reopen.command = 1;
        busy_ = true;
        enqueue(std::move(reopen));
    } else {
        if (job.operation.starts_with("transfers.") || job.operation=="list.download") downloadsEdited_=true;
        if (job.operation=="records.remove" || job.operation=="records.confirm" || job.operation=="sync.apply") recordsEdited_=true;
        if (job.operation=="sync.apply" && p.flags==51) {
            clearTransport();
            if (AlbumView().Visibility()==Visibility::Visible) renderStatus(AudStatus{});
        }
        const bool updated=(job.operation.starts_with("sound.") && updateSoundPanel(p)) ||
            refreshPreferences(p,job.operation);
        if (!updated) {
            // The cloud command includes the exact confirmed text size.
            // Rebuild that command and preserve the local handle position.
            auto& scale=readingScale_;
            const bool anchor=job.operation=="appearance.font" && scale.host && scale.slider.IsLoaded();
            const auto offset=anchor ? scale.slider.TransformToVisual(LibraryScroll()).TransformPoint({}).Y:0.f;
            Control focus{nullptr};
            if (anchor) {
                for (Control const& key:std::vector<Control>{scale.slider,scale.less,scale.more})
                    if (key.FocusState()==FocusState::Keyboard) focus=key;
                for (auto const& key:scale.keys) if (key.FocusState()==FocusState::Keyboard) focus=key;
            }
            // A colour change rebuilds the theme resources, material
            // choices and cloud confirmation. Carry only the identity
            // and selection, never a pointer into the old control tree.
            auto source=[&]() -> Control {
                if (job.operation=="appearance.theme") {
                    if (auto theme=preferenceFor(job.operation)) {
                        for (size_t i=0;i<theme->keys.size();++i)
                            if (theme->entry.actions[i].arg==job.at) return theme->keys[i];
                    }
                }
                for (auto const& [option,key]:materialControls_) {
                    if (option.action==job.operation &&
                        (option.action!="appearance.material" || option.arg==job.at)) return key;
                }
                return nullptr;
            };
            const auto before=source();
            const bool preserve=before && before.IsLoaded();
            const auto state=preserve ? before.FocusState():FocusState::Unfocused;
            const auto top=preserve ? before.TransformToVisual(LibraryScroll()).TransformPoint({}).Y:0.f;
            const auto theme=job.operation=="appearance.theme" ? preferenceFor(job.operation):nullptr;
            const auto previous=theme ? theme->selected:-1;
            renderLibrary(p,job.operation=="panel.back");
            if (previous>=0) {
                if (auto row=preferenceFor(job.operation); row && row->selected!=previous) {
                    movePreset(row->ring,static_cast<int>(row->keys.size()),previous,row->selected,0);
                    paintPreset(row->ring);
                }
            }
            if (preserve) {
                if (auto key=source(); key && key.IsLoaded()) {
                    if (state!=FocusState::Unfocused) key.Focus(state);
                    const auto y=key.TransformToVisual(LibraryScroll()).TransformPoint({}).Y;
                    LibraryScroll().ScrollToVerticalOffset(std::max(0.,LibraryScroll().VerticalOffset()+y-top));
                }
            }
            if (anchor && scale.host && scale.slider.IsLoaded()) {
                if (focus && focus.IsEnabled()) focus.Focus(FocusState::Keyboard);
                const auto y=scale.slider.TransformToVisual(LibraryScroll()).TransformPoint({}).Y;
                LibraryScroll().ScrollToVerticalOffset(std::max(0.,LibraryScroll().VerticalOffset()+y-offset));
            }
        }
        if (offlineSmoke_ && job.operation=="tools") {
            if (!settingsFromMini_ || p.rows.empty() || p.rows.front().flags!=68 || p.rows.front().actions.size()!=6 ||
                toolGroups_.empty() || toolGroups_.front().commands.size()!=6 || !activePlayer()) ExitProcess(168);
            for (auto const& cmd:p.rows.front().actions)
                if (cmd.action!="tools.now" || cmd.key!=std::to_string(transportRate_.token)) ExitProcess(168);
            snapshot(L"nowtools");
            return;
        }
        if (downloadSmoke_) {
            if (job.operation=="sound.select") {
                if (!updated || p.previous!="播放设置") ExitProcess(163);
                if (job.item=="clear" && settingsSound_.comparison.destination==0) snapshot(L"sounddetail");
                else if (job.item=="original" && settingsSound_.comparison.destination==2) requestPanel("panel.back");
                else ExitProcess(164);
                return;
            }
            if (job.operation=="playback.jump") {
                auto state=preferenceFor("playback.jump");
                if (!updated || !state || state->selected!=(job.at==30 ? 3:2)) ExitProcess(157);
                requestPanel("playback.next",{},{},job.at==30 ? 0:1);
                return;
            }
            if (job.operation=="playback.next") {
                auto state=preferenceFor("playback.next");
                if (!updated || !state || !state->toggle || state->toggle.IsOn()!=(job.at==1)) ExitProcess(158);
                if (!job.at) snapshot(L"playbackchoices");
                else requestPanel("sound");
                return;
            }
            if (p.rows.empty()) ExitProcess(93);
            if (job.operation == "panel.back") {
                if (p.title != "播放设置") ExitProcess(95);
                requestPanel("transfers");
                return;
            }
            if (job.operation=="mini") {
                if (miniLayouts_.size()!=2 || singleLine_ || !pinned_ || !miniLights_) ExitProcess(188);
                requestPanel("mini.line",{},{},1);
                return;
            }
            if (job.operation=="mini.line") {
                if (!updated || singleLine_!=(job.at==1)) ExitProcess(189);
                requestPanel("mini.pin",{},{},job.at ? 0:1);
                return;
            }
            if (job.operation=="mini.pin") {
                if (!updated || pinned_!=(job.at==1)) ExitProcess(190);
                requestPanel("mini.night",{},{},job.at ? 0:1);
                return;
            }
            if (job.operation=="mini.night") {
                if (!updated || timerOptions_.night!=job.at) ExitProcess(191);
                if (job.at) snapshot(L"miniprefs");
                else requestPanel("appearance");
                return;
            }
            if (job.operation == "appearance.theme") {
                if (!readingScale_.host || readingScale_.draft!=100) ExitProcess(165);
                previewReadingScale(120);
                commitReadingScale();
                return;
            }
            if (job.operation == "appearance.font") {
                requestPanel("appearance.cover",{},{},156);
                return;
            }
            if (job.operation == "appearance.cover") {
                if (style_.cover!=156 || style_.theme!=2 || style_.percent!=120) ExitProcess(97);
                closeLibrary();
                snapshot(L"night");
                return;
            }
            if (job.operation == "appearance.reset") {
                closeLibrary();
                requestPanel("discover");
                return;
            }
            if (job.operation=="lists") {
                if (p.rows.size()!=5 || !transferSearch_) ExitProcess(228);
                snapshot(L"lists");
                return;
            }
            if (job.operation=="list.view") {
                if (p.rows.size()!=6 || !p.reading || p.reading->kind!="list") ExitProcess(229);
                snapshot(L"listdetail");
                return;
            }
            if (job.operation=="list.catalog") {
                auto const& items=p.rows.front().actions;
                auto select=std::find_if(items.begin(),items.end(),[](auto const& c){return c.action=="list.catalog.toggle";});
                if (select==items.end()) ExitProcess(230);
                requestPanel(select->action,select->key,{},select->arg);
                return;
            }
            if (job.operation=="list.catalog.toggle") {
                if (p.rows.front().flags!=1) ExitProcess(231);
                snapshot(L"listadd");
                return;
            }
            if (job.operation == "sync.center") snapshot(L"sync");
            else if (job.operation == "home.edit") snapshot(L"shortcuts");
            else if (job.operation == "access.open") {
                for (auto key : {"access.prepare","access.existing","access.wallet","access.preview","access.recover"}) {
                    bool found=false;
                    for (auto const& row : p.rows)
                        for (auto const& action : row.actions) if (action.action==key) found=true;
                    if (!found || p.flags!=41) ExitProcess(96);
                }
                snapshot(L"access");
            }
            else snapshot(winrt::to_hstring(job.operation).c_str());
        }
    }
}

winrt::fire_and_forget MainWindow::chooseAccount(PanelData data) {
    auto lifetime = get_strong();
    try {
        auto dialog = prompt(Root(), L"最近使用");
        if (data.rows.empty()) {
            dialog.Content(box_value(hstring(L"登录时可勾选「记住账号」。密码不会保存。")));
            co_await dialog.ShowAsync();
            co_return;
        }
        bool login = LoginView().Visibility() == Visibility::Visible;
        ComboBox choices;
        choices.HorizontalAlignment(HorizontalAlignment::Stretch);
        for (auto const& row : data.rows) {
            auto text = (row.flags ? "当前 · " : "") + row.title + " · " + row.info;
            if (row.info.starts_with("http://")) text += "（未加密）";
            choices.Items().Append(box_value(winrt::to_hstring(text)));
        }
        choices.SelectedIndex(0);
        dialog.Content(choices);
        if (login) dialog.PrimaryButtonText(L"填入登录页");
        dialog.SecondaryButtonText(L"移除记录");
        auto answer = co_await dialog.ShowAsync();
        int i = choices.SelectedIndex();
        if (i < 0 || static_cast<size_t>(i) >= data.rows.size()) co_return;
        auto row = data.rows[i];
        if (answer == ContentDialogResult::Primary && login) {
            SiteBox().Text(winrt::to_hstring(row.info));
            AccountBox().Text(winrt::to_hstring(row.title));
            PasswordInput().Password(L"");
            RememberLogin().IsChecked(false);
            SaveAccount().IsChecked(true);
            PasswordInput().Focus(FocusState::Programmatic);
        } else if (answer == ContentDialogResult::Secondary) {
            auto confirm = prompt(Root(), L"移除此账号的本机记录？");
            confirm.Content(box_value(winrt::to_hstring(row.title + " · " + row.info +
                "\n移除当前账号会停止播放并退出。保留站点账号、设备、下载和待同步进度。")));
            confirm.PrimaryButtonText(L"确认移除");
            if (co_await confirm.ShowAsync() == ContentDialogResult::Primary)
                requestPanel("accounts.remove", row.key);
        }
    } catch (hresult_error const&) { LoginStatus().Text(L"无法显示本机账号"); }
}
}
