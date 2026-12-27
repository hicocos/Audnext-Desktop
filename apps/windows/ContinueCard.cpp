#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Input.h>
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace std::chrono_literals;

namespace {
// Motion is attached to the visible content only. The pager and playback
// controls remain in place, including while an image is still decoding.
void enter(FrameworkElement const& view, double distance) {
    using namespace Media::Animation;
    Storyboard animation;
    auto curve=[&](DependencyObject const& target, wchar_t const* path,double from,double to,
                   std::chrono::milliseconds duration) {
        DoubleAnimation a;
        a.From(from);
        a.To(to);
        a.Duration(DurationHelper::FromTimeSpan(duration));
        a.FillBehavior(FillBehavior::Stop);
        CubicEase ease;
        ease.EasingMode(EasingMode::EaseOut);
        a.EasingFunction(ease);
        Storyboard::SetTarget(a,target);
        Storyboard::SetTargetProperty(a,path);
        animation.Children().Append(a);
    };
    if (distance) {
        Media::TranslateTransform shift;
        view.RenderTransform(shift);
        curve(shift,L"X",distance,0.,270ms);
    }
    curve(view,L"Opacity",0.32,1.,190ms);
    animation.Begin();
}
}

void MainWindow::setupFeature() {
    featureDelay_=Root().DispatcherQueue().CreateTimer();
    featureDelay_.IsRepeating(false);
    featureDelay_.Interval(65ms);
    featureDelay_.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get();self && self->currentSection()==AUD_HOME && self->featured_)
            self->loadFeatured();
    });
    ContinueCover().ImageOpened([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get(); self && self->featured_ && self->ContinueCover().Source()) {
            self->ContinuePlaceholder().Visibility(Visibility::Collapsed);
            if (self->glassMoves()) enter(self->ContinueCover(),0);
        }
    });
    ContinueCoverFrame().Tapped([this](auto&&,auto&&) {
        if (featured_ && !busy_ && ReloadButton().IsEnabled()) openBook(featured_->id,false,true);
    });
    ContinuePanel().PointerWheelChanged([this](auto&&,auto&& args) {
        if (busy_ || !ReloadButton().IsEnabled() || listening_.size()<2) return;
        auto props=args.GetCurrentPoint(ContinuePanel()).Properties();
        const bool horizontal=props.IsHorizontalMouseWheel();
        if (!horizontal && ::GetKeyState(VK_SHIFT)>=0) return;
        args.Handled(true);
        const auto now=GetTickCount64();
        if (now-featureWheelAt_>400) featureWheel_=0;
        const auto delta=props.MouseWheelDelta()*(horizontal ? 1:-1);
        if (featureWheel_*delta<0) featureWheel_=0;
        featureWheel_+=delta;
        if (std::abs(featureWheel_)<WHEEL_DELTA) return;
        // Coalesce the smaller samples of a precision touchpad.
        if (std::abs(delta)>=WHEEL_DELTA || now-featureWheelAt_>=220)
            changeFeature(featureWheel_>0 ? 1:-1);
        featureWheelAt_=now;
        featureWheel_=0;
    });
    for (auto const& b:{PreviousFeature(),NextFeature(),ContinueDetail(),ContinuePlay()}) {
        b.KeyDown([this](auto&&,auto&& args) {
            using Key=Windows::System::VirtualKey;
            if (busy_ || !ReloadButton().IsEnabled() || listening_.size()<2 ||
                ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0) return;
            if (args.Key()==Key::Left || args.Key()==Key::Right) {
                args.Handled(true);
                changeFeature(args.Key()==Key::Left ? -1:1);
            }
        });
    }
}

void MainWindow::featureMotion(int step) {
    featureDelay_.Stop();
    ++featureVersion_;
    ContinueBevel().Background(nullptr);
    ContinueCover().Source(nullptr);
    showBookplate();
    ToolTipService::SetToolTip(ContinueCoverFrame(),box_value(hstring(L"查看专辑 · ")+ContinueTitle().Text()));
    auto cached=std::find_if(featureImages_.begin(),featureImages_.end(),
        [this](auto const& entry) { return entry.id==featured_->id; });
    if (cached!=featureImages_.end()) {
        ContinueCover().Source(cached->image);
        ContinuePlaceholder().Visibility(Visibility::Collapsed);
    } else if (step) featureDelay_.Start();
    else loadFeatured();
    queueGlass();
    if (step && glassMoves()) {
        enter(ContinueCoverFrame(),step*24.);
        enter(ContinueTitle(),step*17.);
        enter(ContinueSubtitle(),step*12.);
        enter(ContinueProgress(),step*9.);
        enter(FeatureCounter(),step*6.);
    }
}

void MainWindow::showFeatureImage(std::vector<uint8_t> const& png) {
    if (!featured_ || png.empty()) return;
    showImage(ContinueCover(),png);
    auto source=ContinueCover().Source();
    if (source) {
        std::erase_if(featureImages_,[this](auto const& entry) { return entry.id==featured_->id; });
        if (featureImages_.size()>=4) featureImages_.pop_front();
        featureImages_.push_back({featured_->id,png,source});
    }
    ++featureVersion_;
    queueGlass();
}

void MainWindow::discardFeature() {
    if (featureDelay_) featureDelay_.Stop();
    ++featureVersion_;
    featureImages_.clear();
    BannerGlass().Background(nullptr);
    ContinueBevel().Background(nullptr);
    ContinuePlaceholder().Child(nullptr);
    ToolTipService::SetToolTip(ContinueCoverFrame(),nullptr);
    ContinueCover().Source(nullptr);
    featureWheel_=0;
    featureWheelAt_=0;
}
}
