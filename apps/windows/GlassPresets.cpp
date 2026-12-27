#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include "Interface.h"
#include <array>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
struct Marker {
    weak_ref<Border> target;
    motion::Spring left,top;
    motion::Clock::time_point tick{};
    int columns{},previous{-1},selected{-1},wait{};
    double gap{};
    bool live{};

    void reset() {
        if (auto ring=target.get()) {
            ring.Translation({0,0,0});
            ring.Scale({1,1,1});
        }
        *this={};
    }

    void step(bool moves) {
        auto ring=target.get();
        if (!moves || !ring || ring.Visibility()!=Visibility::Visible) { reset(); return; }
        const auto w=ring.ActualWidth(),h=ring.ActualHeight();
        if (!ring.IsLoaded() || w<1 || h<1) {
            // Settings rebuilds its grid on selection. Wait for its first
            // layout without leaving handlers on reused popup elements.
            if (++wait>5) reset();
            return;
        }
        if (previous>=0) {
            // Grid already placed the marker at its new destination.
            // Rebase the displacement, preserving its current velocity.
            left.value+=(previous%columns-selected%columns)*(w+gap);
            top.value+=(previous/columns-selected/columns)*(h+gap);
            previous=-1;
        }
        const auto dt=motion::elapsed(tick);
        live=left.step(0,dt,true,AUD_SPRING_NAV);
        live|=top.step(0,dt,true,AUD_SPRING_NAV);
        if (!live) { reset(); return; }
        const auto x=std::min(5.,std::abs(left.speed)*0.004);
        const auto y=std::min(3.,std::abs(top.speed)*0.004);
        ring.CenterPoint({static_cast<float>(w/2),static_cast<float>(h/2),0});
        ring.Translation({static_cast<float>(left.value),static_cast<float>(top.value),0});
        ring.Scale({static_cast<float>(1+2*x/w),static_cast<float>(1+2*y/h),1});
    }
};
}

struct GlassPresets {
    std::array<Marker,8> markers;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
};

void MainWindow::setupPresets() {
    presets_=std::make_shared<GlassPresets>();
    auto& timer=presets_->timer;
    timer=Root().DispatcherQueue().CreateTimer();
    timer.Interval(std::chrono::milliseconds(16));
    timer.Tick([weak=get_weak()](auto&& sender,auto&&) {
        bool moving=false;
        if (auto self=weak.get(); self && self->presets_) {
            for (auto& marker:self->presets_->markers) {
                if (marker.live) marker.step(self->glassMoves());
                moving|=marker.live;
            }
        }
        if (!moving) sender.Stop();
    });
}

void MainWindow::bindPresetKeys(Primitives::ToggleButton const& choice,bool rate,size_t index) {
    choice.KeyDown([weak=get_weak(),rate,index](auto&&,auto&& event) {
        if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
        if (auto self=weak.get(); self && self->stepPreset(rate,index,event.Key())) event.Handled(true);
    });
}

bool MainWindow::stepPreset(bool rate,size_t index,Windows::System::VirtualKey key) {
    using Key=Windows::System::VirtualKey;
    const auto& buttons=rate ? rateButtons_:sound_.buttons;
    if (index>=buttons.size()) return false;
    const size_t columns=rate ? 4:2;
    auto next=index;
    switch (key) {
    case Key::Left: if (index%columns) --next; break;
    case Key::Right: if ((index+1)%columns) ++next; break;
    case Key::Up: if (index>=columns) next-=columns; break;
    case Key::Down: next+=columns; break;
    case Key::Home: next=0; break;
    case Key::End: next=buttons.size()-1; break;
    default: return false;
    }
    if (next>=buttons.size() || index==next || !buttons[next].IsEnabled()) return true;
    buttons[next].Focus(FocusState::Keyboard);
    if (rate) chooseRate(next);
    else chooseSound(static_cast<int>(next));
    return true;
}

void MainWindow::movePreset(Border const& ring,int columns,int previous,int selected,double gap) {
    if (!presets_) return;
    auto& marker=presets_->markers[ring==RateHighlight() ? 0:ring==SoundRing() ? 1:
        ring==JumpModeRing() ? 3:ring==JumpPointRing() ? 4:ring==IntroRing() ? 6:ring==OutroRing() ? 7:gap==0 ? 5:2];
    if (!glassLayout() || selected<0) {
        marker.reset();
        ring.Visibility(Visibility::Collapsed);
        return;
    }
    ring.Visibility(Visibility::Visible);
    ring.CornerRadius({16,16,16,16});
    ring.BorderThickness({1.25,1.25,1.25,1.25});
    ring.BorderBrush(desk::color(0x159982,156));
    ring.Background(desk::color(0x3AD8AD,16));
    Grid::SetColumn(ring,selected%columns);
    Grid::SetRow(ring,selected/columns);
    if (ring==RateHighlight() || ring==SoundRing() || ring==JumpModeRing() || ring==JumpPointRing() ||
        ring==SleepModeRing() || ring==IntroRing() || ring==OutroRing()) paintPreset(ring);
    if (previous<0 || previous==selected || !glassMoves()) { marker.reset(); return; }
    if (marker.target.get()!=ring || marker.columns!=columns) marker.reset();
    marker.target=winrt::make_weak(ring);
    marker.previous=previous;
    marker.selected=selected;
    marker.columns=columns;
    marker.gap=gap;
    marker.wait=0;
    marker.live=true;
    marker.step(true);
    if (marker.live && !presets_->timer.IsRunning()) presets_->timer.Start();
}
}
