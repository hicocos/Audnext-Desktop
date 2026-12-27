#include "pch.h"
#include "App.xaml.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <filesystem>
#include <fstream>

namespace winrt::Audnext::desk {
void checkpoint(char const* step, hstring const& info) {
    if (!std::wstring_view(GetCommandLineW()).ends_with(L" --smoke")) return;
    wchar_t path[MAX_PATH]{};
    auto size=GetEnvironmentVariableW(L"AUDNEXT_WINDOW_TRACE",path,MAX_PATH);
    if (!size || size>=MAX_PATH) return;
    std::ofstream log(std::filesystem::path(path),std::ios::app);
    log<<step;
    if (!info.empty()) log<<" "<<winrt::to_string(info);
    log<<"\n";
}
}

namespace winrt::Audnext::implementation {
App::App() {
    if (std::wstring_view(GetCommandLineW()).ends_with(L" --smoke")) {
        UnhandledException([](auto&&,auto&& args) { desk::checkpoint("XAML error",args.Message()); });
    }
    desk::checkpoint("Application resources");
    InitializeComponent();
}

void App::OnLaunched(Microsoft::UI::Xaml::LaunchActivatedEventArgs const&) {
    try {
        window = winrt::make<MainWindow>();
        desk::checkpoint("Activate window");
        window.Activate();
        desk::checkpoint("Window active");
    } catch (hresult_error const& error) {
        desk::checkpoint("Launch error",winrt::to_hstring(error.code().value)+L" "+error.message());
        throw;
    }
}
}
