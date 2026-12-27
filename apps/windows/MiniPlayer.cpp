#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace Microsoft::UI::Windowing;
using namespace std::chrono_literals;

// The title bar and presenter stay native. Hold the nearest edge in place
// as the content folds, clamping again after a monitor or DPI change.
void MainWindow::toggleMiniLine() {
    if (!compact_ || !activePlayer()) return;
    auto window=AppWindow();
    auto presenter=window.Presenter().as<OverlappedPresenter>();
    if (presenter.State()==OverlappedPresenterState::Minimized) return;
    auto point=window.Position();
    auto size=window.Size();
    auto area=DisplayArea::GetFromWindowId(window.Id(),DisplayAreaFallback::Primary).WorkArea();
    auto scale=Root().XamlRoot().RasterizationScale();
    singleLine_=!singleLine_;
    rememberDisplay(3,singleLine_ ? 1u:0u);
    const int height=std::min(area.Height,static_cast<int32_t>(std::round((singleLine_ ? 149.:244.)*scale)));
    const int width=std::min(area.Width,size.Width);
    const auto y=point.Y+(point.Y+size.Height/2>=area.Y+area.Height/2 ? size.Height-height:0);
    const auto left=std::clamp(point.X,area.X,area.X+area.Width-width);
    const auto top=std::clamp(y,area.Y,area.Y+area.Height-height);
    clearPreview();
    clearDirectory();
    dismissMiniTools();
    clearReflection();
    VolumeOptions().Hide();
    SleepOptions().Hide();
    SkipOptions().Hide();
    RateOptions().Hide();
    dismissSound();
    window.MoveAndResize({left,top,width,height});
    layoutTransport();
    renderTransport();
    Root().UpdateLayout();
    queueGlass();
    animateMini();
}

void MainWindow::layoutMiniKeys() {
    const bool line=compact_ && singleLine_;
    const bool lenses=compact_ && usesGlass();
    MiniMount().Visibility(lenses ? Visibility::Visible:Visibility::Collapsed);
    for (auto const& button:{NowSpeed(),NowSkip(),NowEffects(),NowTimer()}) {
        if (lenses) button.BorderThickness(Thickness{});
        else {
            button.ClearValue(Control::BorderThicknessProperty());
            button.ClearValue(Control::BackgroundProperty());
        }
    }
    if (!lenses && (sleep_.mode==1 || sleep_.mode==2))
        NowTimer().Background(desk::color(0x20BA9A,42));
    const auto full=line ? Visibility::Collapsed:Visibility::Visible;
    for (auto const& key : {NowPrevious(),NowNext()}) key.Visibility(full);
    DockTuning().Visibility(full);
    DockSound().Visibility(full);
    DockRate().Visibility(full);
    NowLike().Visibility(!line && activePlayer() && heart_.token ? Visibility::Visible:Visibility::Collapsed);
    FoldMini().Visibility(compact_ ? Visibility::Visible:Visibility::Collapsed);
    MiniSettings().Visibility(compact_ ? Visibility::Visible:Visibility::Collapsed);
    if (compact_) {
        const auto glyph=desk::symbol(line ? L"sliders":L"settings");
        if (MiniSettingsGlyph().UriSource().AbsoluteUri()!=glyph.AbsoluteUri()) MiniSettingsGlyph().UriSource(glyph);
        desk::tip(MiniSettings(),line ? L"播放工具":L"收听设置 (Ctrl+K)");
        miniVolumeHint();
    }
    if (compact_ && !line) NowDetails().Margin({0,0,240,0});
    desk::tip(FoldMini(),line ? L"展开小窗 (Ctrl+Alt+C)":L"收为单行 (Ctrl+Alt+C)");
    FoldGlyph().CenterPoint({9,9,0});
    if (glassMoves() && compact_) {
        Vector3Transition flip;
        flip.Duration(230ms);
        FoldGlyph().ScaleTransition(flip);
    } else FoldGlyph().ScaleTransition(nullptr);
    FoldGlyph().Scale({1,line ? -1.f:1.f,1});
    NowDetails().ColumnSpacing(line ? 10:14);
    NowTime().FontSize(line ? 12:13);
    NowChapter().FontSize(line ? 12:13);
    if (compact_) {
        for (auto key:{NowMark(),NowDirectoryButton(),MiniSettings(),FoldMini()}) key.Width(line ? 30:32);
        PinMini().Width(line ? 30:32);
    }
    if (!line) return;
    // One row of native controls and a full-width seek rail. Preserve the
    // span and the actual slider, including pointer capture and key steps.
    TransportTrailing().Width({1,GridUnitType::Auto});
    Grid::SetColumnSpan(NowDetails(),1);
    NowDetails().Margin({0,0,17,0});
    NowFrame().Width(48);
    NowFrame().Height(60);
    NowTitle().FontSize(15);
    NowSeekFrame().Margin({-4,2,-4,0});
    for (auto const& plate : {DockTransportLens(),DockKeyLight()}) Grid::SetRow(plate,0);
    Grid::SetRow(TransportActions(),0);
    Grid::SetColumn(DockTools(),2);
    Grid::SetColumnSpan(DockTools(),1);
    Grid::SetRowSpan(DockTools(),1);
    DockTools().HorizontalAlignment(HorizontalAlignment::Right);
    DockTools().VerticalAlignment(VerticalAlignment::Center);
    DockWindow().Margin({14,0,0,0});
    ExpandPlayer().Visibility(Visibility::Collapsed);
    TransportGrid().Padding({21,10,19,10});
}

// No timers are attached to playback. Use finite compositor transitions
// on the native elements and leave hit testing at the final geometry.
void MainWindow::animateMini() {
    const bool moving=compact_ && glassMoves();
    auto enter=[moving](FrameworkElement const& view,float dy,auto length) {
        view.TranslationTransition(nullptr);
        view.OpacityTransition(nullptr);
        const bool play=moving && view.Visibility()==Visibility::Visible;
        view.Translation({0,play ? dy:0.f,0});
        view.Opacity(play ? 0.42:1.);
        if (!play) return;
        Vector3Transition slide;
        slide.Duration(length);
        ScalarTransition light;
        light.Duration(length);
        view.TranslationTransition(slide);
        view.OpacityTransition(light);
        view.Translation({0,0,0});
        view.Opacity(1);
    };
    const float direction=singleLine_ ? -1.f:1.f;
    enter(NowDetails(),direction*9,260ms);
    enter(TransportActions(),direction*-8,290ms);
    enter(DockTransportLens(),direction*-8,290ms);
    enter(DockRate(),direction*6,310ms);
    enter(DockSound(),direction*6,310ms);
    enter(DockTuning(),direction*6,310ms);
}

// Settings are read once when a profile opens, and again after an edit
// in the settings pane. An older page response must not undo a recent tap.
void MainWindow::applyMiniOptions(uint32_t options) {
    miniLoaded_=true;
    pinned_=(options&AUD_MINI_PIN)!=0;
    singleLine_=(options&AUD_MINI_LINE)!=0;
    miniLights_=(options&AUD_MINI_LIGHT)!=0;
}

void MainWindow::refreshMiniLayouts() {
    if (miniLayouts_.size()!=2) return;
    bool dark=LibraryPlate().ActualTheme()==ElementTheme::Dark;
    for (size_t i=0;i<miniLayouts_.size();++i) {
        auto& card=miniLayouts_[i];
        const bool selected=(i==1)==singleLine_;
        const auto color=dark ? 0x5FD9BC:0x08786B;
        card.preview.RequestedTheme(timerOptions_.night ? ElementTheme::Dark:ElementTheme::Default);
        const bool wasSelected=!Automation::AutomationProperties::GetItemStatus(card.key).empty();
        if (selected) card.key.BorderBrush(desk::color(color));
        else card.key.ClearValue(Control::BorderBrushProperty());
        card.check.Glyph(selected ? L"\uE73E":L"\uEA3A");
        card.check.Foreground(desk::color(color,selected ? 255:100));
        Automation::AutomationProperties::SetItemStatus(card.key,selected ? L"已选中":L"");
        if (selected==wasSelected) continue;
        card.check.ScaleTransition(nullptr);
        card.check.CenterPoint({9,9,0});
        const bool pulse=selected && glassMoves() && card.check.IsLoaded();
        const auto size=pulse ? 0.55f:1.f;
        card.check.Scale({size,size,1});
        if (pulse) {
            Vector3Transition lift;
            lift.Duration(230ms);
            card.check.ScaleTransition(lift);
            card.check.Scale({1,1,1});
        }
    }
}
}
