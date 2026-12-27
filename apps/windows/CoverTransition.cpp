#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
namespace {
struct CoverBounds {
    double x{}, y{}, width{}, height{};
};
CoverBounds locate(Border const& view, Canvas const& plane) {
    auto point=view.TransformToVisual(plane).TransformPoint({});
    return {point.X,point.Y,view.ActualWidth(),view.ActualHeight()};
}
}

struct CoverTransition {
    CoverBounds from,to,visible;
    bool entering{},appearing{};
    double width{},height{};
    motion::Clock::time_point start;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
};

void MainWindow::setupCoverMove() {
    coverMove_=std::make_shared<CoverTransition>();
    auto& move=*coverMove_;
    move.timer=Root().DispatcherQueue().CreateTimer();
    move.timer.Interval(std::chrono::milliseconds(16));
    move.timer.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) self->stepCoverMove();
    });
}

void MainWindow::beginCoverMove() {
    auto& m=*coverMove_;
    const bool reversing=m.timer.IsRunning();
    stopCoverMove();
    if (!glassMoves() || compact_ || !Artwork().Source()) return;
    if (reversing) m.from=m.visible;
    else if (room_) m.from=locate(RoomFrame(),CoverPlane());
    else if (AlbumHeader().Opacity()>0 && AlbumBody().Visibility()==Visibility::Visible)
        m.from=locate(CoverFrame(),CoverPlane());
}

void MainWindow::showCoverMove() {
    if (!glassMoves() || compact_ || !Artwork().Source() ||
        (!room_ && (AlbumHeader().Opacity()==0 || CaptionPanel().Visibility()==Visibility::Visible))) return;
    auto& m=*coverMove_;
    try {
        AlbumView().UpdateLayout();
        const auto target=room_ ? RoomFrame():CoverFrame();
        m.entering=room_;
        m.width=AlbumView().ActualWidth();
        m.height=AlbumView().ActualHeight();
        m.to=locate(target,CoverPlane());
        if (m.to.width<8 || m.to.height<8) return;
        m.appearing=m.from.width<8 || m.from.height<8;
        if (m.appearing) {
            m.from={m.to.x+m.to.width*0.035,m.to.y+m.to.height*0.035+7,
                    m.to.width*0.93,m.to.height*0.93};
        }
        // Use the already decoded current-book image. The cover cannot
        // intercept input, and the view switch never starts a new player.
        FlyingArt().Source(Artwork().Source());
        FlyingCover().Width(m.to.width);
        FlyingCover().Height(m.to.height);
        FlyingCover().Visibility(Visibility::Visible);
        target.Opacity(0);
        m.start=motion::Clock::now();
        m.timer.Start();
        stepCoverMove();
    } catch (hresult_error const&) { stopCoverMove(); }
}

void MainWindow::stepCoverMove() {
    auto& m=*coverMove_;
    const auto t=std::chrono::duration<double>(motion::Clock::now()-m.start).count()/0.34;
    if (t>=1 || !glassMoves() || compact_ || room_!=m.entering ||
        AlbumView().Visibility()!=Visibility::Visible || AlbumView().ActualWidth()!=m.width ||
        AlbumView().ActualHeight()!=m.height) {
        stopCoverMove();
        return;
    }
    const auto ease=1-std::pow(1-t,3)*(1+1.5*t);
    const auto mix=[ease](double a,double b) { return a+(b-a)*ease; };
    m.visible={mix(m.from.x,m.to.x),mix(m.from.y,m.to.y)-24*t*(1-t),
               mix(m.from.width,m.to.width),mix(m.from.height,m.to.height)};
    FlyingCover().Scale({static_cast<float>(m.visible.width/m.to.width),
                         static_cast<float>(m.visible.height/m.to.height),1});
    FlyingCover().Translation({static_cast<float>(m.visible.x),static_cast<float>(m.visible.y),0});
    const auto r=m.entering ? 10+6*ease:16-6*ease;
    FlyingCover().CornerRadius({r,r,r,r});
    const auto alpha=std::min(1.,ease*1.6);
    FlyingCover().Opacity(m.appearing ? alpha:1.);
    if (m.entering) RoomBody().Opacity(0.54+0.46*alpha);
    else AlbumBody().Opacity(0.54+0.46*alpha);
}

void MainWindow::stopCoverMove() {
    if (!coverMove_) return;
    auto& m=*coverMove_;
    m.from={};
    if (!m.timer.IsRunning() && !FlyingArt().Source()) return;
    m.timer.Stop();
    FlyingCover().Visibility(Visibility::Collapsed);
    FlyingArt().Source(nullptr);
    RoomFrame().Opacity(1);
    CoverFrame().Opacity(1);
    AlbumBody().Opacity(1);
    RoomBody().Opacity(1);
}
}
