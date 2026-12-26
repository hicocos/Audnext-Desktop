#include "pch.h"
#include "MainWindow.xaml.h"
#include <filesystem>
#include <winrt/Microsoft.Web.WebView2.Core.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace Microsoft::Web::WebView2::Core;
using namespace Windows::Foundation;

namespace {
// Isolated InPrivate profile, without native account data, a host object,
// clipboard reads or web message handlers. The widget runs in a sandboxed frame.
IAsyncOperation<hstring> humanCheck(XamlRoot root, hstring markup) {
    auto directory=std::filesystem::temp_directory_path()/L"Audnext"/L"Verification";
    CoreWebView2EnvironmentOptions options;
    auto environment=co_await CoreWebView2Environment::CreateWithOptionsAsync(
        L"",directory.wstring(),options);
    auto profile=environment.CreateCoreWebView2ControllerOptions();
    profile.ProfileName(L"AudnextVerification");
    profile.IsInPrivateModeEnabled(true);
    ContentDialog dialog;
    dialog.XamlRoot(root);
    dialog.Title(box_value(hstring(L"请在 2 分钟内完成极验")));
    dialog.CloseButtonText(L"取消验证");
    WebView2 browser;
    browser.Width(424);
    browser.Height(416);
    dialog.Content(browser);
    // Start with explicit InPrivate options, then attach the control before
    // awaiting initialization. WinUI may wait for the visual tree to load.
    auto initializing=browser.EnsureCoreWebView2Async(environment,profile);
    auto visible=dialog.ShowAsync();
    hstring reply;
    try {
        co_await initializing;
        auto core=browser.CoreWebView2();
        auto settings=core.Settings();
        settings.AreDevToolsEnabled(false);
        settings.IsWebMessageEnabled(false);
        settings.AreHostObjectsAllowed(false);
        settings.IsGeneralAutofillEnabled(false);
        settings.IsPasswordAutosaveEnabled(false);
        settings.AreDefaultContextMenusEnabled(false);
        settings.AreDefaultScriptDialogsEnabled(false);
        settings.IsStatusBarEnabled(false);
        core.NavigationStarting([](auto&&,auto&& args){
            if (args.Uri()!=L"about:blank") args.Cancel(true);
        });
        core.NewWindowRequested([](auto&&,auto&& args){args.Handled(true);});
        core.PermissionRequested([](auto&&,auto&& args){args.State(CoreWebView2PermissionState::Deny);});
        core.DownloadStarting([](auto&&,auto&& args){args.Cancel(true);});
        if (visible.Status()==AsyncStatus::Started) browser.NavigateToString(markup);
        apartment_context ui;
        const auto expires=std::chrono::steady_clock::now()+std::chrono::seconds(120);
        while (visible.Status()==AsyncStatus::Started && std::chrono::steady_clock::now()<expires) {
            co_await winrt::resume_after(std::chrono::milliseconds(240));
            co_await ui;
            if (visible.Status()!=AsyncStatus::Started) break;
            auto result=co_await browser.ExecuteScriptAsync(L"window.audnextResponse || null");
            if (visible.Status()!=AsyncStatus::Started) break;
            if (!result.empty() && result!=L"null") { reply=result; break; }
        }
        if (visible.Status()==AsyncStatus::Started && reply.empty()) reply=L"timeout";
    } catch (hresult_error const&) {
        reply=L"failed";
    }
    if (visible.Status()==AsyncStatus::Started) dialog.Hide();
    co_await visible;
    browser.Close();
    co_return reply;
}
}

winrt::fire_and_forget MainWindow::verifyPanel(PanelCommand command,std::string html) {
    auto lifetime=get_strong();
    try {
        auto reply=co_await humanCheck(Root().XamlRoot(),winrt::to_hstring(html));
        busy_=false;
        if (LibraryOverlay().Visibility()!=Visibility::Visible || worker_.get_stop_token().stop_requested()) co_return;
        if (!reply.empty() && reply.size()<=32768 && reply.c_str()[0]==L'{') {
            requestPanel(command.action,command.key,winrt::to_string(reply),command.arg);
        } else LibraryNote().Text(reply.empty() || reply==L"\"cancel\"" ?
            L"已取消验证，可稍后重试" : L"未完成人机验证，请稍后重试");
    } catch (...) {
        busy_=false;
        LibraryNote().Text(L"无法打开验证窗口，请检查 WebView2 运行时");
    }
}

winrt::fire_and_forget MainWindow::verifyAccount(int32_t stage,std::string prompt) {
    auto lifetime=get_strong();
    Request job;
    job.action=Action::Login;
    job.command=-1;
    try {
        if (stage==2) {
            LoginStatus().Text(L"等待 Telegram 绑定…");
            ContentDialog dialog;
            dialog.XamlRoot(Root().XamlRoot());
            dialog.Title(box_value(hstring(L"绑定 Telegram 后登录")));
            dialog.CloseButtonText(L"取消");
            dialog.PrimaryButtonText(L"绑定并登录");
            StackPanel content;
            content.Spacing(12);
            TextBlock info;
            info.TextWrapping(TextWrapping::Wrap);
            info.Text(winrt::to_hstring(prompt));
            PasswordBox field;
            field.PlaceholderText(L"12 位绑定码");
            field.MaxLength(32);
            content.Children().Append(info);
            content.Children().Append(field);
            dialog.Content(content);
            if (co_await dialog.ShowAsync()==ContentDialogResult::Primary) {
                job.password=winrt::to_string(field.Password());
                job.command=stage;
            }
            field.Password(L"");
        } else if (stage==3) {
            LoginStatus().Text(L"等待人机验证…");
            auto reply=co_await humanCheck(Root().XamlRoot(),winrt::to_hstring(prompt));
            if (reply==L"timeout") job.query="人机验证已超时，请重新登录";
            else if (reply==L"\"mode\"") job.query="站点无感验证配置不匹配";
            else if (reply.empty() || reply==L"\"cancel\"") job.query="已取消验证";
            else if (reply.size()<=32768 && reply.c_str()[0]==L'{') {
                job.password=winrt::to_string(reply);
                job.command=stage;
            } else job.query="极验加载失败，请检查网络后重试";
        }
    } catch (...) {
        job.query="无法打开验证窗口，请检查 Microsoft Edge WebView2 运行时";
    }
    if (worker_.get_stop_token().stop_requested()) {
        SecureZeroMemory(job.password.data(),job.password.size());
        co_return;
    }
    LoginStatus().Text(job.command<0 ? L"正在关闭验证…" : L"正在提交验证…");
    enqueue(std::move(job));
}
}
