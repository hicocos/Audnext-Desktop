#include "pch.h"
#include "MainWindow.xaml.h"
#include <filesystem>
#include <format>
#include <ctime>
#include <shellapi.h>
#include <shlobj.h>
#include <winrt/Windows.Data.Json.h>
#include <winrt/Microsoft.UI.Xaml.Input.h>
#pragma comment(lib, "Shell32.lib")
#pragma comment(lib, "Version.lib")

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
bool matchesInstaller(std::filesystem::path const& path, hstring const& expected);
}

void MainWindow::setupUpdates() {
    LoginUpdate().Click([this](auto&&,auto&&){ showUpdates(true); });
    UpdateView().Click([this](auto&&,auto&&){ showUpdates(false); });
    UpdateSnooze().Click([this](auto&&,auto&&){ update_.background=false; updateCommand(AUD_UPDATE_SNOOZE); });
    UpdateClose().Click([this](auto&&,auto&&){ hideUpdates(false); });
    UpdateLater().Click([this](auto&&,auto&&){ hideUpdates(true); });
    UpdateAutomatic().Click([this](auto&&,auto&&){
        updateCommand(update_.automatic ? AUD_UPDATE_DISABLE : AUD_UPDATE_ENABLE);
    });
    UpdateRefresh().Click([this](auto&&,auto&&){ updateCommand(AUD_UPDATE_CHECK); });
    UpdateKind().Click([this](auto&&,auto&&){ updateCommand(AUD_UPDATE_SWITCH); });
    UpdateWebsite().Click([](auto&&,auto&&){
        Windows::System::Launcher::LaunchUriAsync(Windows::Foundation::Uri(L"https://github.com/hicocos/Audnext-Desktop/releases/latest"));
    });
    UpdateMain().Click([this](auto&&,auto&&){
        if (update_.phase==L"downloading") updateCommand(AUD_UPDATE_CANCEL);
        else if (update_.phase==L"ready") updateCommand(AUD_UPDATE_OPEN);
        else if (update_.size) updateCommand(AUD_UPDATE_DOWNLOAD);
        else updateCommand(AUD_UPDATE_CHECK);
    });
    aud_update_command(AUD_UPDATE_START,0);
    update_.timer=Root().DispatcherQueue().CreateTimer();
    update_.timer.Interval(std::chrono::milliseconds(200));
    update_.timer.Tick([weak=get_weak()](auto&&,auto&&){
        if (auto self=weak.get()) self->pollUpdates();
    });
    update_.timer.Start();
}

void MainWindow::updateCommand(uint32_t command) {
    if (!aud_update_command(command,update_.revision)) {
        UpdateError().Text(L"更新服务暂不可用，请打开发布页");
        UpdateError().Visibility(Visibility::Visible);
    }
    update_.timer.Interval(std::chrono::milliseconds(150));
}

void MainWindow::showUpdates(bool check) {
    if (compact_) setCompact(false);
    hideHistory();
    auto focused=Input::FocusManager::GetFocusedElement(Root().XamlRoot());
    if (auto control=focused.try_as<Control>()) update_.focus=winrt::make_weak(control);
    update_.background=false;
    UpdateOverlay().Visibility(Visibility::Visible);
    drawUpdates();
    UpdateClose().Focus(FocusState::Programmatic);
    if (check && update_.phase!=L"downloading" && update_.phase!=L"verifying" && update_.phase!=L"checking")
        updateCommand(AUD_UPDATE_CHECK);
}

void MainWindow::hideUpdates(bool later) {
    if (update_.phase==L"verifying") return;
    if (later) updateCommand(AUD_UPDATE_SNOOZE);
    update_.background=update_.phase==L"downloading";
    UpdateOverlay().Visibility(Visibility::Collapsed);
    drawUpdates();
    if (auto control=update_.focus.get(); control && control.IsLoaded()) control.Focus(FocusState::Programmatic);
}

void MainWindow::pollUpdates() {
    std::unique_ptr<char,decltype(&aud_update_snapshot_free)> data{aud_update_snapshot(update_.revision),aud_update_snapshot_free};
    if (!data) return;
    try {
        auto json=Windows::Data::Json::JsonObject::Parse(winrt::to_hstring(data.get()));
        auto& u=update_;
        u.revision=static_cast<uint64_t>(json.GetNamedNumber(L"revision"));
        u.size=static_cast<uint64_t>(json.GetNamedNumber(L"size"));
        u.checked=static_cast<uint64_t>(json.GetNamedNumber(L"checked"));
        u.phase=json.GetNamedString(L"phase");
        u.kind=json.GetNamedString(L"kind");
        u.latest=json.GetNamedString(L"latest");
        u.current=json.GetNamedString(L"current");
        u.notes=json.GetNamedString(L"notes");
        u.error=json.GetNamedString(L"error");
        u.prompt=json.GetNamedBoolean(L"prompt");
        u.installed=json.GetNamedBoolean(L"installed");
        u.automatic=json.GetNamedBoolean(L"automatic");
        u.alternate=json.GetNamedBoolean(L"alternate");
        u.percent=static_cast<int>(json.GetNamedNumber(L"percent"));
        auto file=json.GetNamedString(L"file");
        drawUpdates();
        if (updateSmoke_) {
            if (u.revision==1 && u.prompt && UpdateBanner().Visibility()==Visibility::Visible) {
                wchar_t setup[32768]{};
                auto size=GetEnvironmentVariableW(L"AUDNEXT_TEST_SETUP",setup,static_cast<DWORD>(std::size(setup)));
                if (!size || size>=std::size(setup) || !matchesInstaller(setup,u.current) || matchesInstaller(setup,u.latest)) ExitProcess(236);
                snapshot(L"update-notice");
            }
            else if (u.revision==2 && u.kind==L"setup" && !u.installed) hideUpdates(true);
            else if (u.revision==(u.installed ? 2u:3u) && !u.prompt) quitApplication();
            else ExitProcess(234);
            return;
        }
        if (!file.empty() && UpdateOverlay().Visibility()==Visibility::Visible) openUpdate(file);
    } catch (hresult_error const&) {
        UpdateError().Text(L"无法读取更新信息，请打开发布页");
        UpdateError().Visibility(Visibility::Visible);
    }
}

void MainWindow::drawUpdates() {
    auto& u=update_;
    const bool overlay=UpdateOverlay().Visibility()==Visibility::Visible;
    const bool checking=u.phase==L"checking" || !u.revision;
    const bool downloading=u.phase==L"downloading";
    const bool verifying=u.phase==L"verifying";
    const bool ready=u.phase==L"ready";
    const bool busy=checking || downloading || verifying;
    const bool setup=u.kind==L"setup";
    const bool newer=!u.latest.empty();
    auto visible=[](bool show){ return show ? Visibility::Visible : Visibility::Collapsed; };
    auto label=[](Button const& target,hstring const& value){ target.Content(box_value(value)); };
    u.timer.Interval(std::chrono::milliseconds(busy ? 180 : 1200));
    ReadingLabel().Text(u.prompt ? L"我的收听 · 更新" : L"我的收听");
    UpdateBanner().Visibility(visible(!overlay && (u.prompt || downloading || u.background)));
    UpdateNotice().Text(downloading ? hstring(std::format(L"正在下载 Audnext {}  ·  {}%",u.latest.c_str(),u.percent))
        : u.background && !u.error.empty() ? hstring(L"下载失败，可以重试") : ready ? L"更新包已下载  " + u.latest : L"发现新版本  " + u.latest);
    label(UpdateView(),downloading ? L"查看进度" : L"查看更新");
    UpdateSnooze().Visibility(visible(!downloading));
    if (!overlay) return;

    UpdateHeading().Text(checking ? hstring(L"正在检查更新…") :
        newer ? L"发现新版本 " + u.latest :
        !u.error.empty() ? hstring(L"暂时无法检查更新") :
        u.checked ? hstring(L"已是最新版本") : hstring(L"Audnext Desktop"));
    std::wstring version=std::format(L"当前版本 {}  ·  {}",u.current.c_str(),u.installed ? L"安装版" : L"便携版");
    if (setup && !u.installed) version+=L"  →  安装版";
    if (u.size) version+=std::format(L"  ·  {:.1f} MB",u.size/1048576.0);
    if (u.checked && !newer && !checking) {
        std::tm t{};
        const auto checked=static_cast<std::time_t>(u.checked);
        if (localtime_s(&t,&checked)==0)
            version+=std::format(L"  ·  上次检查 {:02}/{:02} {:02}:{:02}",t.tm_mon+1,t.tm_mday,t.tm_hour,t.tm_min);
    }
    UpdateVersion().Text(version);
    UpdateChangeCard().Visibility(visible(!checking && !u.notes.empty()));
    UpdateChanges().Text(u.notes);
    UpdateError().Visibility(visible(!u.error.empty()));
    UpdateError().Text(u.error);
    UpdateProgress().Visibility(visible(busy));
    UpdateProgress().IsIndeterminate(checking || verifying);
    UpdateProgress().Value(u.percent);
    UpdateAutomatic().IsChecked(u.automatic);
    UpdateAutomatic().IsEnabled(!busy);
    UpdateClose().IsEnabled(!verifying);
    UpdateOptions().Visibility(visible(!busy && newer));
    UpdateLater().Visibility(visible(u.automatic));
    UpdateKind().Visibility(visible(u.alternate));
    label(UpdateKind(),setup ? L"保留便携版" : L"改用安装版");
    UpdateRefresh().IsEnabled(!busy);
    UpdateRefresh().Visibility(visible(newer));
    UpdateMain().IsEnabled(!checking && !verifying);

    hstring message, action;
    if (checking || verifying) {
        message=checking ? L"正在获取 GitHub 最新正式版信息…" : L"正在重新核对更新包的大小和 SHA-256…";
        action=checking ? L"检查中…" : L"校验中…";
    } else if (downloading) {
        message=std::format(L"正在下载  {}%  ·  可以关闭此面板，继续收听。",u.percent);
        action=L"取消下载";
    } else if (!newer) {
        message=u.checked && u.error.empty() ? L"当前已安装最新的桌面正式版。" : L"可以稍后重试，或从正式发布页获取更新。";
        action=u.error.empty() ? L"检查更新" : L"重新检查";
    } else if (!u.size) {
        message=L"此版本暂未提供对应的更新包，请查看 GitHub 发布页。";
        action=L"重新检查";
    } else if (ready && setup) {
        message=u.installed ? L"将校验安装包、关闭应用并停止播放，升级完成后自动重新打开。系统可能提示发布者未知。"
                            : L"将校验安装包并退出便携版。安装后沿用现有数据，原便携版文件夹会保留。";
        action=L"退出并安装";
    } else if (ready) {
        message=L"点下方按钮校验并显示 ZIP。完整解压到新文件夹，退出旧版后运行新文件夹中的 Audnext.exe。";
        action=L"在文件夹中显示";
    } else if (setup) {
        message=u.installed ? L"下载后会校验文件，等你确认再退出升级。书签、设置和本机下载都会保留。"
                            : L"下载未签名的 EXE 安装包。以后可以在应用里直接升级，保留原有书签和下载。";
        action=u.error.empty() ? L"下载安装包" : L"重新下载";
    } else {
        message=L"下载 ZIP 并校验，保留便携版。也可以改用安装版，以后直接在应用里升级。";
        action=u.error.empty() ? L"下载便携包" : L"重新下载";
    }
    UpdateStatus().Text(message);
    label(UpdateMain(),action);
}

namespace {
// Check the installer's embedded version as well as the GitHub asset digest.
// Never pass a server-supplied command line or an arbitrary URL to the shell.
bool matchesInstaller(std::filesystem::path const& path, hstring const& expected) {
    DWORD unused{};
    DWORD length=GetFileVersionInfoSizeW(path.c_str(),&unused);
    if (!length || length>1024*1024) return false;
    std::vector<uint8_t> info(length);
    if (!GetFileVersionInfoW(path.c_str(),0,length,info.data())) return false;
    void* block=nullptr;
    UINT bytes{};
    if (!VerQueryValueW(info.data(),L"\\",&block,&bytes) || !block || bytes<sizeof(VS_FIXEDFILEINFO)) return false;
    auto const& v=*static_cast<VS_FIXEDFILEINFO const*>(block);
    if (v.dwSignature!=VS_FFI_SIGNATURE || LOWORD(v.dwFileVersionLS)!=0) return false;
    auto version=std::format(L"{}.{}",HIWORD(v.dwFileVersionMS),LOWORD(v.dwFileVersionMS));
    if (HIWORD(v.dwFileVersionLS)!=0 || std::count(expected.begin(),expected.end(),L'.')==2)
        version+=std::format(L".{}",HIWORD(v.dwFileVersionLS));
    return hstring(version)==expected;
}
}

void MainWindow::openUpdate(hstring const& raw) {
    std::filesystem::path file{raw.c_str()};
    if (update_.kind==L"setup") {
        if (file.extension()!=L".exe" || !matchesInstaller(file,update_.latest)) {
            UpdateError().Text(L"安装包版本不符，请重新检查更新");
            UpdateError().Visibility(Visibility::Visible);
            return;
        }
        SHELLEXECUTEINFOW launch{};
        launch.cbSize=sizeof(launch);
        launch.fMask=SEE_MASK_NOASYNC;
        launch.lpVerb=L"open";
        launch.lpFile=file.c_str();
        std::wstring options=std::format(L"/SP- /NORESTART /AUDNEXTWAIT={}",GetCurrentProcessId());
        if (update_.installed) options+=L" /SILENT /AUDNEXTUPDATE=1";
        launch.lpParameters=options.c_str();
        launch.nShow=SW_SHOWNORMAL;
        // Keep the window open on SmartScreen cancellation or failure. Let
        // the normal Closed handler persist playback and release all DLLs.
        if (ShellExecuteExW(&launch)) {
            quitApplication();
            return;
        }
        UpdateError().Text(L"没有启动安装程序。可重试或前往发布页手动更新。");
    } else {
        if (auto item=ILCreateFromPathW(file.c_str())) {
            auto result=SHOpenFolderAndSelectItems(item,0,nullptr,0);
            ILFree(item);
            if (SUCCEEDED(result)) return;
        }
        UpdateError().Text(L"无法打开文件夹，请从发布页下载便携包。");
    }
    UpdateError().Visibility(Visibility::Visible);
}
}
