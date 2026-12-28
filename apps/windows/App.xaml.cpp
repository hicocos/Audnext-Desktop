#include "pch.h"
#include "App.xaml.h"
#include "MainWindow.xaml.h"

namespace winrt::Audnext::implementation {
App::App() { InitializeComponent(); }

void App::OnLaunched(Microsoft::UI::Xaml::LaunchActivatedEventArgs const&) {
    if (activateBackgroundWindow()) { Exit(); return; }
    window = winrt::make<MainWindow>();
    window.Activate();
}
}
