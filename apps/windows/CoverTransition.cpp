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
    bool valid() const { return width>=8 && height>=8 && std::isfinite(x) && std::isfinite(y); }
    bool contains(CoverBounds const& other) const {
        return other.valid() && other.x>=x-0.12*other.width && other.x+0.88*other.width<=x+width &&
               other.y>=y-0.12*other.height && other.y+0.88*other.height<=y+height;
    }
    bool matches(CoverBounds const& other) const {
        return std::abs(other.x-x)<2 && std::abs(other.y-y)<2 &&
               std::abs(other.width-width)<2 && std::abs(other.height-height)<2;
    }
};
CoverBounds locate(FrameworkElement const& view, Canvas const& plane) {
    if (!view || !view.IsLoaded() || view.Visibility()!=Visibility::Visible) return {};
    try {
        auto point=view.TransformToVisual(plane).TransformPoint({});
        return {point.X,point.Y,view.ActualWidth(),view.ActualHeight()};
    } catch (hresult_error const&) { return {}; }
}
}

struct CoverTransition {
    CoverBounds from,to,visible;
    bool entering{},appearing{},fromShelf{},returning{};
    int swapRow{-1};
    std::shared_ptr<AudGlassScene> print;
    FrameworkElement byline{nullptr};
    Media::RectangleGeometry crop{nullptr};
    double width{},height{};
    double phase{},interrupted{-1},startPhase{},endPhase{1},duration{0.36};
    weak_ref<Image> shelf;
    weak_ref<Media::ImageSource> picture;
    weak_ref<FrameworkElement> destination;
    motion::Clock::time_point start;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
};

void MainWindow::setupCoverMove() {
    coverMove_=std::make_shared<CoverTransition>();
    Artwork().ImageOpened([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) {
            auto source=self->Artwork().Source().template try_as<Media::Imaging::BitmapSource>();
            if (source && source.PixelWidth()>0) self->EntryThumbnail().Source(nullptr);
        }
    });
    auto& move=*coverMove_;
    move.timer=Root().DispatcherQueue().CreateTimer();
    move.timer.Interval(std::chrono::milliseconds(16));
    move.timer.Tick([weak=get_weak()](auto&& sender,auto&&) {
        if (auto self=weak.get()) self->stepCoverMove();
        else sender.Stop();
    });
}

void MainWindow::unlinkShelfCover() {
    if (!coverMove_) return;
    auto& m=*coverMove_;
    if (m.returning || m.fromShelf) stopCoverMove();
    m.shelf=weak_ref<Image>{};
    m.picture=weak_ref<Media::ImageSource>{};
}

// The detail request has already succeeded. Resolve the visible thumbnail
// by book identity, never by a selected row carried across an async request.
void MainWindow::linkShelfCover(Request const* opening) {
    unlinkShelfCover();
    if (!opening || !glassMoves() || compact_ || album_.artwork.empty()) return;
    Image source{nullptr};
    auto clip=Root().as<FrameworkElement>();
    if (opening->operation=="cover.dock") {
        if (playing_.key!=album_.key || TransportBar().Visibility()!=Visibility::Visible) return;
        source=NowCover();
    } else {
        if (!album_.key.starts_with(opening->item+"/") || BrowserView().Visibility()!=Visibility::Visible) return;
        if (opening->operation=="cover.banner" && featured_ && featured_->id==opening->item) {
            source=ContinueCover();
        } else if (opening->operation=="cover.shelf" && !people_) {
            for (size_t i=0;i<rows_.size() && i<covers_.size();++i) {
                if (rows_[i].id!=opening->item || !covers_[i].IsLoaded()) continue;
                source=covers_[i];
                break;
            }
            clip=grid_ ? BookGrid().as<FrameworkElement>():BookList().as<FrameworkElement>();
        }
    }
    if (!source || !source.Source()) return;
    const auto bitmap=source.Source().try_as<Media::Imaging::BitmapSource>();
    if (!bitmap || bitmap.PixelWidth()<1) return;
    const auto from=locate(source,CoverPlane());
    if (!locate(clip,CoverPlane()).contains(from)) return;
    auto& m=*coverMove_;
    m.from=from;
    m.shelf=winrt::make_weak(source);
    m.picture=winrt::make_weak(source.Source());
    m.fromShelf=true;
    EntryThumbnail().Source(source.Source());
}

// Bridge only the selected book. Nothing else is captured, so a new
// search can clear the page (and stop this move) without exposing old rows.
void MainWindow::changeBookLayout(bool grid) {
    const int row=selectedBook();
    const auto before=originHere();
    const bool catalog=currentSection()==AUD_CATALOG;
    auto& m=*coverMove_;
    CoverBounds from;
    Media::ImageSource picture{nullptr};
    std::shared_ptr<AudGlassScene> surface;
    double progress=-1;
    if (catalog && glassMoves() && row>=0 && static_cast<size_t>(row)<covers_.size() &&
        static_cast<size_t>(row)<actions_.size() && covers_[row].Source()) {
        auto bounds=locate(covers_[row],CoverPlane());
        auto bitmap=covers_[row].Source().try_as<Media::Imaging::BitmapSource>();
        if (bitmap && bitmap.PixelWidth()>0 && locate(ResultsPort(),CoverPlane()).contains(bounds)) {
            picture=covers_[row].Source();
            surface=actions_[row].artwork;
            from=bounds;
            if (m.timer.IsRunning() && m.swapRow==row) {
                from=m.visible;
                progress=m.phase;
            }
        }
    }
    stopCoverMove();
    grid_=grid;
    addRows(row);
    if (row<0) restoreViewport(before);
    if (!catalog) return;
    if (picture && static_cast<size_t>(row)<covers_.size() && static_cast<size_t>(row)<actions_.size()) {
        Root().UpdateLayout();
        auto target=actions_[row].mount;
        if (covers_[row].Source()==picture && locate(ResultsPort(),CoverPlane()).contains(locate(target,CoverPlane()))) {
            m.swapRow=row;
            if (!grid_ && actions_[row].detail) {
                m.byline=actions_[row].detail.Parent().try_as<FrameworkElement>();
                if (m.byline) {
                    m.crop=Media::RectangleGeometry();
                    m.byline.Clip(m.crop);
                }
            }
            m.print=std::move(surface);
            m.from=from;
            m.interrupted=progress;
            m.returning=true;
            m.entering=false;
            launchCoverMove(target,picture);
            return;
        }
    }
    revealResults(0);
}

void MainWindow::beginCoverMove() {
    auto& m=*coverMove_;
    const bool reversing=m.timer.IsRunning();
    stopCoverMove();
    if (!glassMoves() || compact_ || !Artwork().Source()) return;
    if (reversing) {
        m.from=m.visible;
        m.interrupted=m.phase;
    }
    else if (room_) m.from=locate(RoomFrame(),CoverPlane());
    else if (AlbumHeader().Opacity()>0 && AlbumBody().Visibility()==Visibility::Visible)
        m.from=locate(CoverFrame(),CoverPlane());
}

void MainWindow::showCoverMove() {
    if (!glassMoves() || compact_ || !Artwork().Source() ||
        (!room_ && (AlbumHeader().Opacity()==0 || CaptionPanel().Visibility()==Visibility::Visible))) return;
    auto& m=*coverMove_;
    m.entering=room_;
    // The thumbnail is already decoded, while the full image may still
    // be filling its stream. Swap only when the real destination is ready.
    auto preview=m.fromShelf ? m.picture.get():nullptr;
    launchCoverMove(room_ ? RoomFrame():CoverFrame(),preview ? preview:Artwork().Source());
}

void MainWindow::leaveAlbum() {
    if (busy_) return;
    auto& m=*coverMove_;
    auto source=m.shelf.get();
    auto art=m.picture.get();
    const bool bridge=source && art && source.Source()==art && glassMoves() && !compact_ && !room_ &&
        AlbumHeader().Opacity()>0 && CaptionPanel().Visibility()!=Visibility::Visible;
    const auto from=bridge ? (m.timer.IsRunning() ? m.visible:locate(CoverFrame(),CoverPlane())):CoverBounds{};
    resetAlbum();
    unlinkShelfCover();
    BrowserView().Visibility(Visibility::Visible);
    renderTransport();
    if (bridge && from.valid() && source.Source()==art &&
        (source!=NowCover() || TransportBar().Visibility()==Visibility::Visible)) {
        m.from=from;
        m.returning=true;
        m.entering=false;
        launchCoverMove(source,art);
    }
    request(index_,false,false,32,true);
}

void MainWindow::launchCoverMove(FrameworkElement const& target,Media::ImageSource const& picture) {
    auto& m=*coverMove_;
    try {
        Root().UpdateLayout();
        m.width=Root().ActualWidth();
        m.height=Root().ActualHeight();
        m.to=locate(target,CoverPlane());
        if (!locate(Root(),CoverPlane()).contains(m.to)) { stopCoverMove(); return; }
        m.appearing=!m.from.valid();
        if (m.appearing) {
            m.from={m.to.x+m.to.width*0.035,m.to.y+m.to.height*0.035+7,
                    m.to.width*0.93,m.to.height*0.93};
        }
        m.endPhase=m.swapRow>=0 ? (grid_ ? 1.:0.):
            m.returning || (!m.entering && !m.fromShelf && m.from.width>m.to.width) ? 0.:1.;
        m.startPhase=m.interrupted<0 ? 1.-m.endPhase:m.interrupted;
        m.interrupted=-1;
        m.duration=std::max(0.14,(m.swapRow>=0 ? 0.30:0.36)*std::abs(m.endPhase-m.startPhase));
        if (!m.returning && !m.fromShelf && usesGlass())
            FlyingBevel().Background((m.entering ? CoverGlass():RoomGlass()).Background());
        if (usesGlass() && !FlyingCover().Shadow()) FlyingCover().Shadow(Media::ThemeShadow{});
        FlyingArt().Source(picture);
        FlyingCover().Width(m.to.width);
        FlyingCover().Height(m.to.height);
        FlyingCover().Visibility(Visibility::Visible);
        m.destination=winrt::make_weak(target);
        target.Opacity(0);
        m.start=motion::Clock::now();
        m.timer.Start();
        stepCoverMove();
    } catch (hresult_error const&) { stopCoverMove(); }
}

void MainWindow::stepCoverMove() {
    auto& m=*coverMove_;
    const auto t=std::chrono::duration<double>(motion::Clock::now()-m.start).count()/m.duration;
    auto target=m.destination.get();
    if (t>=1 || !glassMoves() || compact_ || !target || room_!=m.entering ||
        Root().ActualWidth()!=m.width || Root().ActualHeight()!=m.height ||
        (m.returning ? BrowserView():AlbumView()).Visibility()!=Visibility::Visible) {
        stopCoverMove();
        return;
    }
    if (!m.to.matches(locate(target,CoverPlane()))) {
        stopCoverMove();
        return;
    }
    if (m.swapRow>=0) {
        if (m.swapRow!=selectedBook() || static_cast<size_t>(m.swapRow)>=actions_.size() ||
            actions_[m.swapRow].mount!=target || LibraryOverlay().Visibility()==Visibility::Visible) {
            stopCoverMove();
            return;
        }
    } else if (m.returning) {
        const auto image=target.try_as<Image>();
        if (!image || image.Source()!=FlyingArt().Source()) {
            stopCoverMove();
            return;
        }
    }
    const auto ease=1-std::pow(1-t,3)*(1+1.5*t);
    const auto mix=[ease](double a,double b) { return a+(b-a)*ease; };
    const auto arc=4*t*(1-t)*std::min(1.,m.duration/0.34);
    m.phase=m.startPhase+(m.endPhase-m.startPhase)*t;
    m.visible={mix(m.from.x,m.to.x),mix(m.from.y,m.to.y)-6*arc,
               mix(m.from.width,m.to.width),mix(m.from.height,m.to.height)};
    FlyingCover().Scale({static_cast<float>(m.visible.width/m.to.width),
                         static_cast<float>(m.visible.height/m.to.height),1});
    const float lift=usesGlass() ? static_cast<float>(9+18*arc):0;
    FlyingCover().Translation({static_cast<float>(m.visible.x),static_cast<float>(m.visible.y),lift});
    const auto r=m.returning ? mix(11,8):m.fromShelf ? mix(8,11):m.entering ? mix(11,16):mix(16,11);
    FlyingCover().CornerRadius({r,r,r,r});
    const auto alpha=std::min(1.,ease*1.6);
    const auto handoff=m.returning && m.swapRow<0 ? 0.:std::clamp((t-0.81)/0.19,0.,1.);
    FlyingCover().Opacity((m.appearing ? alpha:1.)*(1-handoff));
    if (m.swapRow>=0) {
        // Slide the labels in with the jacket. The clip keeps the text
        // clear of the duration, favorite key and overflow menu.
        if (m.byline && m.crop) {
            const double overhang=m.visible.x+m.visible.width-m.to.x-m.to.width;
            const double limit=std::clamp(m.byline.ActualWidth()-130.,0.,162.);
            const auto inset=std::clamp(overhang,0.,limit);
            m.crop.Rect({0,0,static_cast<float>(std::max(0.,m.byline.ActualWidth()-inset)),
                         static_cast<float>(m.byline.ActualHeight())});
            m.byline.Translation({static_cast<float>(inset),0,0});
            m.byline.Opacity(alpha*std::clamp(1.-(overhang-limit)/30.,0.,1.));
        }
        if (m.print) showCoverBand(m.phase,m.print.get());
        target.Opacity(std::min(1.,handoff*2.5));
    } else if (!m.returning) {
        auto label=m.entering ? RoomByline():AlbumByline();
        const auto overhang=m.visible.y+m.visible.height-m.to.y-m.to.height;
        const auto reveal=std::clamp(1.34*ease-0.18,0.,1.);
        const auto shift=std::min(16.,std::max(0.,overhang)+6*(1-reveal));
        label.Translation({0,static_cast<float>(shift),0});
        label.Opacity(reveal*std::clamp(1.-overhang/16.,0.,1.));
        showCoverBand(m.phase);
        target.Opacity(std::min(1.,handoff*2.5));
        (m.entering ? RoomBody():AlbumBody()).Opacity(0.54+0.46*alpha);
        const auto landed=std::clamp((t-0.66)/0.34,0.,1.);
        (m.entering ? RoomMount():AlbumMount()).Opacity(landed*landed*(3-2*landed));
    }
}

void MainWindow::stopCoverMove() {
    if (!coverMove_) return;
    auto& m=*coverMove_;
    m.from={};
    m.interrupted=-1;
    m.returning=m.fromShelf=false;
    m.swapRow=-1;
    m.print.reset();
    if (m.byline) {
        m.byline.Translation({0,0,0});
        m.byline.Opacity(1);
        m.byline.Clip(nullptr);
        m.byline=nullptr;
        m.crop=nullptr;
    }
    if (!m.timer.IsRunning() && !FlyingArt().Source()) return;
    m.timer.Stop();
    FlyingCover().Visibility(Visibility::Collapsed);
    FlyingArt().Source(nullptr);
    FlyingBevel().Background(nullptr);
    showCoverBand(-1);
    if (auto target=m.destination.get()) target.Opacity(1);
    m.destination=weak_ref<FrameworkElement>{};
    for (auto const& label:{AlbumByline(),RoomByline()}) {
        label.Translation({0,0,0});
        label.Opacity(1);
    }
    AlbumMount().Opacity(AlbumHeader().Opacity());
    RoomMount().Opacity(1);
    AlbumBody().Opacity(1);
    RoomBody().Opacity(1);
}
}
