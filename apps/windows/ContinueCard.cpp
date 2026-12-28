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
        // Use the same composition property as the live drag. Combining
        // RenderTransform with Translation/Scale on one element is illegal.
        view.TranslationTransition(nullptr);
        view.Translation({static_cast<float>(distance),0,0});
        Vector3Transition settle;
        settle.Duration(270ms);
        view.TranslationTransition(settle);
        view.Translation({0,0,0});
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
        if (auto self=weak.get();self && (self->currentSection()==AUD_HOME || self->currentSection()==AUD_DOWNLOADS) && self->featured_)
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
    auto weak=get_weak();
    auto panel=ContinuePanel();
    Automation::AutomationProperties::SetHelpText(panel,L"在横幅上左右拖动，或按方向键切换书目");
    panel.PointerPressed([weak](auto const& sender,auto const& args) {
        auto self=weak.get();
        if (!self || self->busy_ || !self->ReloadButton().IsEnabled() || self->listening_.size()<2 ||
            (self->currentSection()!=AUD_HOME && self->currentSection()!=AUD_DOWNLOADS) || self->turn_.held) return;
        auto host=sender.template as<Border>();
        auto node=args.OriginalSource().template try_as<DependencyObject>();
        while (node && node!=host) {
            if (node==self->ContinueCoverFrame() || node==self->FeatureSwitch() ||
                node.template try_as<Primitives::ButtonBase>()) return;
            node=Media::VisualTreeHelper::GetParent(node);
        }
        auto point=args.GetCurrentPoint(host);
        if (!point.Properties().IsLeftButtonPressed() || !host.CapturePointer(args.Pointer())) return;
        self->turn_={true,0,point.PointerId(),point.Position(),self->featureIndex_};
        args.Handled(true);
    });
    panel.PointerMoved([weak](auto const& sender,auto const& args) {
        if (auto self=weak.get(); self && self->turn_.held && args.Pointer().PointerId()==self->turn_.pointer) {
            self->moveTurn(args.GetCurrentPoint(sender.template as<Border>()).Position());
            args.Handled(true);
        }
    });
    panel.PointerReleased([weak](auto const& sender,auto const& args) {
        if (auto self=weak.get(); self && self->turn_.held && args.Pointer().PointerId()==self->turn_.pointer) {
            auto host=sender.template as<Border>();
            self->moveTurn(args.GetCurrentPoint(host).Position());
            self->finishTurn(true,true);
            host.ReleasePointerCapture(args.Pointer());
            args.Handled(true);
        }
    });
    auto cancel=[weak](auto&&,auto&&) {
        if (auto self=weak.get(); self && self->turn_.held) self->finishTurn(false,true);
    };
    panel.PointerCanceled(cancel);
    panel.PointerCaptureLost(cancel);
    panel.Unloaded(cancel);
    ContinuePanel().PointerWheelChanged([this](auto&&,auto&& args) {
        if (turn_.held || busy_ || !ReloadButton().IsEnabled() || listening_.size()<2) return;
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

void MainWindow::moveTurn(Windows::Foundation::Point point) {
    if (!turn_.held) return;
    if (busy_ || !ReloadButton().IsEnabled() || (currentSection()!=AUD_HOME && currentSection()!=AUD_DOWNLOADS) || listening_.size()<2 ||
        featureIndex_!=turn_.index) { finishTurn(); return; }
    const auto dx=point.X-turn_.start.X;
    const auto dy=std::abs(point.Y-turn_.start.Y);
    const int step=dx<0 ? 1:-1;
    const auto distance=std::abs(dx);
    if (distance<=5 || distance<=dy*1.15 || dy>=ContinuePanel().ActualHeight()) {
        turn_.step=0;
        shiftFeature(0,false);
        FeaturePeek().Opacity(0);
        return;
    }
    const auto fraction=std::min(1.f,(distance-5.f)/57.f);
    const auto count=listening_.size();
    const auto index=(turn_.index+(step>0 ? 1:count-1))%count;
    turn_.step=fraction>=1 ? step:0;
    if (PeekTitle().Text()!=winrt::to_hstring(listening_[index].title) || turn_.direction!=step) {
        PeekTitle().Text(winrt::to_hstring(listening_[index].title));
        PeekOrder().Text(step>0 ? L"下一本":L"上一本");
        PeekArrow().UriSource(desk::symbol(step>0 ? L"chevron-right":L"chevron-left"));
        PeekProgress().HorizontalAlignment(step>0 ? HorizontalAlignment::Right:HorizontalAlignment::Left);
        turn_.direction=step;
    }
    PeekHelp().Text(turn_.step ? L"松开切换":L"继续拖动");
    PeekProgress().Width(182.*fraction);
    auto card=FeaturePeek();
    if (glassMoves() && !card.OpacityTransition()) {
        ScalarTransition fade;
        fade.Duration(165ms);
        card.OpacityTransition(fade);
        Vector3Transition motion;
        motion.Duration(200ms);
        card.TranslationTransition(motion);
        Vector3Transition expand;
        expand.Duration(200ms);
        card.ScaleTransition(expand);
        card.CenterPoint({106,37,0});
    }
    card.Opacity(1);
    card.Translation({0,0,0});
    card.Scale({1,1,1});
    const auto travel=static_cast<float>(std::clamp(FeatureBody().Margin().Left-8.,0.,16.));
    shiftFeature(glassMoves() ? -step*fraction*travel:0,false);
}

void MainWindow::shiftFeature(float dx,bool animate) {
    auto move=[&](FrameworkElement const& view,float depth) {
        if (animate && glassMoves()) {
            Vector3Transition restore;
            restore.Duration(220ms);
            view.TranslationTransition(restore);
        } else view.TranslationTransition(nullptr);
        view.Translation({dx*depth,0,0});
    };
    move(ContinueCoverFrame(),1);
    move(ContinueTitle(),0.73f);
    move(ContinueSubtitle(),0.54f);
    move(ContinueProgress(),0.39f);
}

void MainWindow::finishTurn(bool commit,bool animate) {
    const auto turn=turn_;
    turn_={};
    const int step=commit && turn.held && turn.index==featureIndex_ && !busy_ &&
        ReloadButton().IsEnabled() && (currentSection()==AUD_HOME || currentSection()==AUD_DOWNLOADS) && listening_.size()>1 ? turn.step:0;
    auto card=FeaturePeek();
    if (!animate || !glassMoves()) {
        card.OpacityTransition(nullptr);
        card.TranslationTransition(nullptr);
        card.ScaleTransition(nullptr);
    }
    card.Opacity(0);
    card.Translation({12.f*turn.direction,0,0});
    card.Scale({0.93f,0.82f,1});
    shiftFeature(0,animate && !step);
    if (turn.held && !commit && turn.pointer && ContinuePanel().IsLoaded()) ContinuePanel().ReleasePointerCaptures();
    if (step) changeFeature(step);
}

void MainWindow::featureMotion(int step) {
    clearReflection(ContinueCoverFrame());
    if (turn_.held) finishTurn();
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
    clearReflection(ContinuePanel());
    finishTurn();
    PeekTitle().Text(L"");
    FeaturePeek().Background(desk::color(0x102F3B));
    BannerBevel().Background(nullptr);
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
