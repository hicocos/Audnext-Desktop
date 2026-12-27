#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include "RoomMotion.h"
#include <winrt/Microsoft.UI.Input.h>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

// Text buttons retain native click and keyboard semantics. The stable
// canvas only takes capture after a vertical drag crosses the threshold.
// RoomFoot (the time slider) is a sibling, never a child of this canvas.
void MainWindow::setupRoomPull() {
    auto& settle=roomMotion_->settle;
    settle=Root().DispatcherQueue().CreateTimer();
    settle.IsRepeating(false);
    settle.Interval(std::chrono::milliseconds(105));
    settle.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get();self && self->roomMotion_->pull.wheel) self->finishRoomPull(true);
    });
    auto lines=RoomLines();
    auto watch=[lines](RoutedEvent const& event,Input::PointerEventHandler const& handler) {
        lines.AddHandler(event,box_value(handler),true);
    };
    watch(UIElement::PointerPressedEvent(),[this](auto&&,auto&& args) {
        auto& p=roomMotion_->pull;
        if (p.wheel) finishRoomPull(true);
        if (p.active || roomMotion_->held || !roomSourceMatches() || busy_ || roomCount_<2) return;
        auto point=args.GetCurrentPoint(RoomLines());
        if (!point.Properties().IsLeftButtonPressed()) return;
        p={};
        p.id=point.PointerId();
        p.from=point.Position().Y;
        p.anchor=roomMotion_->focus;
        p.before=roomManual_;
    });
    watch(UIElement::PointerMovedEvent(),[this](auto&&,auto&& args) {
        auto& p=roomMotion_->pull;
        if (p.wheel || p.anchor<0 || p.id!=args.Pointer().PointerId()) return;
        auto stage=RoomLines();
        auto point=args.GetCurrentPoint(stage);
        if (!args.Pointer().IsInContact() || busy_ || !roomSourceMatches()) {
            finishRoomPull(false);
            return;
        }
        const auto dy=point.Position().Y-p.from;
        if (!p.active) {
            if (std::abs(dy)<6) return;
            // Stop a recycled native button from receiving the release
            // after the sentence under the pointer has changed.
            p.claiming=true;
            for (auto& row:roomLines_) {
                if (!row.pressed) continue;
                ++row.revision;
                row.button.ReleasePointerCapture(args.Pointer());
            }
            p.active=stage.CapturePointer(args.Pointer());
            p.claiming=false;
            if (!p.active) { p={}; return; }
            clearReflection();
        }
        moveRoomPull(dy);
        args.Handled(true);
    });
    watch(UIElement::PointerReleasedEvent(),[this](auto&&,auto&& args) {
        auto const& p=roomMotion_->pull;
        if (p.wheel || p.anchor<0 || p.id!=args.Pointer().PointerId()) return;
        if (p.active) {
            moveRoomPull(args.GetCurrentPoint(RoomLines()).Position().Y-p.from);
            args.Handled(true);
        }
        finishRoomPull(true);
    });
    auto cancel=[this](auto&&,auto&& args) {
        auto const& p=roomMotion_->pull;
        if (!p.wheel && !p.claiming && p.anchor>=0 && p.id==args.Pointer().PointerId()) finishRoomPull(false);
    };
    watch(UIElement::PointerCanceledEvent(),cancel);
    watch(UIElement::PointerCaptureLostEvent(),cancel);
}

// Precision wheels can deliver several small deltas per detent.
// Keep the fractional pose alive only until that burst of input stops.
void MainWindow::wheelRoom(int delta) {
    auto& m=*roomMotion_;
    auto& p=m.pull;
    if (!delta || m.held || m.keyed || m.focus<0 || !roomSourceMatches() ||
        (p.active && !p.wheel)) return;
    if (!p.active) p={};
    if (!p.wheel && delta%WHEEL_DELTA==0) {
        browseRoom(-std::clamp(delta/WHEEL_DELTA,-3,3));
        if (roomManual_>=0) RoomHeading().Focus(FocusState::Programmatic);
        return;
    }
    if (!p.wheel) {
        p.anchor=m.focus;
        p.before=roomManual_;
        p.active=p.wheel=true;
    }
    const auto low=-(roomCount_-1-p.anchor)*m.plan.stride-18.;
    const auto high=p.anchor*m.plan.stride+18.;
    p.from=static_cast<float>(std::clamp(p.from+delta*m.plan.stride/WHEEL_DELTA,low,high));
    moveRoomPull(p.from);
    if (p.wheel) {
        m.settle.Stop();
        m.settle.Start();
    }
}

void MainWindow::moveRoomPull(double dy) {
    auto& m=*roomMotion_;
    auto& p=m.pull;
    if (!p.active) return;
    p.pose=aud_glass_pull(m.plan,roomCount_,p.anchor,dy,glassMoves());
    if (p.pose.index<0) { finishRoomPull(false); return; }
    if (p.pose.index!=roomManual_) {
        roomManual_=p.pose.index;
        renderRoom(true);
    } else {
        m.arrange=true;
        stepRoom();
    }
}

bool MainWindow::finishRoomPull(bool accept,bool restore) {
    if (!roomMotion_) return false;
    auto& m=*roomMotion_;
    const auto p=m.pull;
    m.pull={};
    if (!p.active) return false;
    if (p.wheel) m.settle.Stop();
    else RoomLines().ReleasePointerCaptures();
    if (restore && roomSourceMatches()) {
        roomManual_=accept && p.pose.index!=p.anchor ? p.pose.index:p.before;
        renderRoom(true);
        if (accept && roomManual_>=0) RoomHeading().Focus(FocusState::Programmatic);
    }
    return true;
}


bool MainWindow::roomScrubValid() const {
    if (!room_ || compact_ || !follows_ || !activePlayer() || !playable() || !roomMotion_) return false;
    auto const& m=*roomMotion_;
    if (m.pull.active || m.plan.foot<=0 || m.width<=235 || m.preview || roomManual_>=0 || m.focus<0 || roomCurrent_!=m.focus || m.end<=m.start) return false;
    const auto row=static_cast<size_t>(m.focus);
    if (roomReading_) {
        if (loadingCues_ || !captions_ || captions_->preview || captions_->token!=m.token ||
            captions_->shift!=m.shift || row>=captions_->lines.size()) return false;
        return captions_->lines[row].start==m.start && captions_->lines[row].end==m.end;
    }
    return row<album_.chapters.size() && album_.chapters[row].offset==m.start && album_.chapters[row].end==m.end;
}

void MainWindow::configureRoomScrub(int64_t start,int64_t end) {
    auto& m=*roomMotion_;
    const auto size=end>=3600000 ? 84.:64.;
    RoomStart().Width(size);
    RoomEnd().Width(size);
    if (m.start==start && m.end==end) return;
    finishRoomScrub(false);
    m.start=start;
    m.end=end;
    m.moving=true;
    auto rail=RoomScrub();
    rail.Maximum(static_cast<double>(std::max(int64_t{1},end-start-1)));
    rail.SmallChange(end-start<60000 ? 1000.:5000.);
    rail.LargeChange(std::max(1.,(end-start)*0.1));
    rail.IsEnabled(end-start>1);
    m.moving=false;
    RoomStart().Text(cueTime(start,end>=3600000));
}

void MainWindow::previewRoomScrub(int64_t at) {
    auto& m=*roomMotion_;
    if (!roomScrubValid()) return;
    const auto next=std::clamp(at,m.start,m.end-1);
    if (next==m.scrubAt) return;
    m.scrubAt=next;
    RoomStart().Text(cueTime(next,m.end>=3600000));
    roomTrackPreview(static_cast<float>(next-m.start)/std::max(1.f,static_cast<float>(m.end-m.start-1)));
}

bool MainWindow::finishRoomScrub(bool commit) {
    if (!roomMotion_) return false;
    auto& m=*roomMotion_;
    const bool active=m.held || m.keyed;
    const auto target=m.scrubAt;
    const bool accept=commit && active && !busy_ && roomScrubValid() && target>=m.start && target<m.end;
    if (m.seek) m.seek.Stop();
    if (m.held && !commit) m.suppress=true;
    m.held=m.keyed=false;
    ++m.gesture;
    if (target>=0) {
        m.scrubAt=-1;
        roomTrackPreview(-1);
        if (room_ && !m.preview) {
            RoomStart().Text(cueTime(m.start,m.end>=3600000));
            if (!accept) roomProgress();
        }
    }
    if (accept) jump(target);
    return active;
}

void MainWindow::setupRoomScrub() {
    auto rail=RoomScrub();
    auto& m=*roomMotion_;
    m.seek=Root().DispatcherQueue().CreateTimer();
    m.seek.IsRepeating(false);
    m.seek.Interval(std::chrono::milliseconds(150));
    m.seek.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) {
            auto& s=*self->roomMotion_;
            if (!s.held && s.keyed) self->finishRoomScrub(true);
        }
    });
    auto watch=[rail](RoutedEvent const& event,Input::PointerEventHandler const& handler) {
        rail.AddHandler(event,box_value(handler),true);
    };
    watch(UIElement::PointerPressedEvent(),[this](auto&&,auto&&) {
        auto& s=*roomMotion_;
        s.seek.Stop();
        s.keyed=false;
        ++s.gesture;
        s.held=roomScrubValid() && !busy_;
        s.suppress=!s.held;
        if (s.held) previewRoomScrub(s.start+static_cast<int64_t>(RoomScrub().Value()));
    });
    watch(UIElement::PointerMovedEvent(),[this](auto&&,auto&& args) {
        auto& s=*roomMotion_;
        if (s.suppress && !args.Pointer().IsInContact()) s.suppress=false;
        if (s.held || s.seek.IsRunning() || s.suppress || !roomScrubValid()) return;
        const auto slider=RoomScrub();
        const auto x=args.GetCurrentPoint(slider).Position().X-9.;
        const auto ratio=std::clamp(x/std::max(1.,slider.ActualWidth()-18),0.,1.);
        previewRoomScrub(s.start+static_cast<int64_t>(std::round(ratio*slider.Maximum())));
    });
    watch(UIElement::PointerExitedEvent(),[this](auto&&,auto&&) {
        const auto& s=*roomMotion_;
        if (!s.held && !s.seek.IsRunning()) finishRoomScrub(false);
    });
    watch(UIElement::PointerReleasedEvent(),[this](auto&&,auto&& args) {
        auto& s=*roomMotion_;
        const auto slider=RoomScrub();
        const auto y=args.GetCurrentPoint(slider).Position().Y;
        if (s.held && !s.suppress) {
            previewRoomScrub(s.start+static_cast<int64_t>(slider.Value()));
            finishRoomScrub(y>=-32 && y<=slider.ActualHeight()+32);
        }
        s.suppress=false;
    });
    watch(UIElement::PointerCanceledEvent(),[this](auto&&,auto&&) { finishRoomScrub(false); });
    watch(UIElement::PointerCaptureLostEvent(),[this](auto&&,auto&& args) {
        if (args.Pointer().IsInContact()) { finishRoomScrub(false); return; }
        // A WinUI Thumb may drop capture just before PointerReleased.
        Root().DispatcherQueue().TryEnqueue([weak=get_weak(),id=roomMotion_->gesture] {
            if (auto self=weak.get();self && id==self->roomMotion_->gesture && self->roomMotion_->held)
                self->finishRoomScrub(false);
        });
    });
    rail.PreviewKeyDown([this](auto&&,auto&& args) {
        using Key=Windows::System::VirtualKey;
        if (args.Key()==Key::Escape && finishRoomScrub(false)) { args.Handled(true); return; }
        auto& s=*roomMotion_;
        if (s.held || ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0) return;
        s.suppress=false;
        if (args.Key()!=Key::Left && args.Key()!=Key::Right) return;
        auto slider=RoomScrub();
        const auto step=::GetKeyState(VK_SHIFT)<0 ? 100.:slider.SmallChange();
        slider.Value(std::clamp(slider.Value()+(args.Key()==Key::Left ? -step:step),0.,slider.Maximum()));
        args.Handled(true);
    });
    rail.ValueChanged([this](auto&&,auto&& args) {
        auto& s=*roomMotion_;
        if (s.moving || s.suppress || busy_ || !roomScrubValid()) return;
        previewRoomScrub(s.start+static_cast<int64_t>(args.NewValue()));
        if (!s.held) {
            s.keyed=true;
            s.seek.Stop();
            s.seek.Start();
        }
    });
    Activated([weak=get_weak()](auto&&,auto&& args) {
        if (args.WindowActivationState()==WindowActivationState::Deactivated)
            if (auto self=weak.get();self && self->room_) {
                self->finishRoomScrub(false);
                self->finishRoomPull(false);
            }
    });
}

void MainWindow::checkRoomPull(bool begin) {
    if (!offlineSmoke_ || !roomSourceMatches()) ExitProcess(143);
    auto& m=*roomMotion_;
    if (!begin && (!finishRoomPull(false) || roomManual_!=3)) ExitProcess(143);
    if (roomManual_!=3) ExitProcess(143);
    m.pull.anchor=m.pull.before=roomManual_;
    m.pull.active=true;
    moveRoomPull((begin ? -1.52:-2.16)*m.plan.stride);
    if (roomManual_!=5 || audio_.audible!=frames_) ExitProcess(143);
    if (!begin && (!finishRoomPull(true) || roomManual_!=5)) ExitProcess(143);
}

void MainWindow::checkRoomScrub(bool begin) {
    if (!offlineSmoke_ || !roomScrubValid()) ExitProcess(140);
    auto& m=*roomMotion_;
    if (begin) {
        m.beforeDrag=audio_.position;
        m.held=true;
        m.suppress=false;
        RoomScrub().Focus(FocusState::Keyboard);
        RoomScrub().Value(std::round(RoomScrub().Maximum()*0.75));
        previewRoomScrub(m.start+static_cast<int64_t>(RoomScrub().Value()));
        return;
    }
    if (!m.held || m.scrubAt<0 || audio_.position!=m.beforeDrag || audio_.audible!=frames_ ||
        !finishRoomScrub(false)) ExitProcess(140);
    m.suppress=false;
    RoomHeading().Focus(FocusState::Programmatic);
}
}
