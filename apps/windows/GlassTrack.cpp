#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include <array>
#include <cmath>
#include <winrt/Microsoft.UI.Input.h>
#include <cstring>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace std::chrono_literals;
namespace {
struct Track {
    Slider slider{nullptr};
    Border image{nullptr};
    FrameworkElement rail{nullptr};
    Media::Imaging::WriteableBitmap bitmap{nullptr};
    motion::Spring hover, press, lag, zoom;
    double shown{},beforeZoom{};
    float keptFrom{},keptUntil{1};
    bool local{};
    motion::Clock::time_point last{};
    bool pointed{}, held{}, ticking{};
    float preview{-1};
    uint32_t steps{};
    std::string book;
    int64_t first{}, limit{};
    std::vector<float> marks, pins;
    uint64_t revision{};
    AudGlassTrack painted{};

    void restore() {
        if (rail) rail.ClearValue(UIElement::OpacityProperty());
        image.Visibility(Visibility::Collapsed);
        image.Background(nullptr);
        bitmap=nullptr;
        rail=nullptr;
        ticking=false;
        pins.clear();
        revision=0;
        zoom={};
        last={};
    }
};

// The focus visual sits outside HorizontalTemplate. Hide only this part
// once the new bitmap is ready. The native thumb still receives input.
FrameworkElement railOf(DependencyObject const& node) {
    for (int i=0,count=Media::VisualTreeHelper::GetChildrenCount(node);i<count;++i) {
        auto child=Media::VisualTreeHelper::GetChild(node,i);
        auto part=child.try_as<FrameworkElement>();
        if (part && part.Name()==L"HorizontalTemplate") return part;
        if (auto found=railOf(child)) return found;
    }
    return nullptr;
}
}

struct TrimControl {
    AudSkipWindow span{0,0,-1};
    Media::Imaging::WriteableBitmap bitmap{nullptr};
    motion::Spring a,b,left,right;
    motion::Clock::time_point last{};
    int held{},over{};
    uint32_t pointer{};
    double grab{},prior{};
    bool ticking{},ready{};
    bool enabled(int64_t duration) const {
        return duration>1000 && (span.state==0 || span.state==1);
    }
};

struct GlassTracks {
    TrimControl trim;
    std::array<Track,9> items;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
};

void MainWindow::setupTracks() {
    tracks_=std::make_shared<GlassTracks>();
    auto weak=get_weak();
    auto& tracks=*tracks_;
    tracks.timer=Root().DispatcherQueue().CreateTimer();
    tracks.timer.Interval(16ms);
    tracks.timer.Tick([weak](auto&&,auto&&) {
        auto self=weak.get();
        if (!self || !self->tracks_) return;
        auto& all=*self->tracks_;
        bool again=false;
        for (size_t i=0;i<all.items.size();++i) {
            if (all.items[i].ticking) self->drawTrack(i);
            again|=all.items[i].ticking;
        }
        if (all.trim.ticking) self->drawTrim();
        if (!again && !all.trim.ticking) all.timer.Stop();
    });
    auto setup=[&](size_t i,Slider const& slider,Border const& image,uint32_t steps) {
        auto& track=tracks.items[i];
        track.slider=slider;
        track.image=image;
        track.steps=steps;
        auto refresh=[weak,i](auto&&,auto&&) {
            if (auto self=weak.get()) self->drawTrack(i);
        };
        slider.Loaded(refresh);
        slider.IsEnabledChanged(refresh);
        slider.SizeChanged(refresh);
        slider.ActualThemeChanged(refresh);
        slider.ValueChanged(refresh);
        slider.GotFocus(refresh);
        slider.LostFocus(refresh);
        slider.Unloaded([weak,i](auto&&,auto&&) {
            if (auto self=weak.get();self && self->tracks_) {
                auto& view=self->tracks_->items[i];
                view.pointed=view.held=false;
                view.preview=-1;
                view.restore();
            }
        });
        auto change=[weak,i](bool contact,bool active) {
            return [weak,i,contact,active](auto&&,auto&&) {
                if (auto self=weak.get();self && self->tracks_) {
                    auto& view=self->tracks_->items[i];
                    if (contact) view.held=active;
                    else view.pointed=active;
                    self->drawTrack(i);
                }
            };
        };
        slider.PointerEntered(change(false,true));
        slider.PointerExited(change(false,false));
        for (auto event:{UIElement::PointerPressedEvent(),UIElement::PointerReleasedEvent(),
                         UIElement::PointerCanceledEvent(),UIElement::PointerCaptureLostEvent()}) {
            slider.AddHandler(event,box_value<Input::PointerEventHandler>(
                change(true,event==UIElement::PointerPressedEvent())),true);
        }
    };
    setup(0,SeekBar(),SeekBarTrack(),0);
    setup(1,NowSeek(),NowSeekTrack(),0);
    setup(2,RateSlider(),RateSliderTrack(),50);
    setup(3,VolumeLevel(),VolumeLevelTrack(),20);
    setup(4,IntroSlider(),IntroSliderTrack(),36);
    setup(5,OutroSlider(),OutroSliderTrack(),36);
    setup(6,JumpSlider(),JumpSliderTrack(),4);
    setup(7,RoomScrub(),RoomScrubTrack(),0);
    setup(8,readingScale_.slider,readingScale_.track,14);
    auto rail=SkipRail();
    ToolTipService::SetToolTip(rail,box_value(hstring(L"拖动左端调片头，右端调片尾。竖线是打开面板时的位置。")));
    rail.Loaded([weak](auto&&,auto&&) { if (auto self=weak.get()) self->guideSkip(); });
    rail.SizeChanged([weak](auto&&,auto&&) { if (auto self=weak.get()) self->drawTrim(); });
    rail.PointerPressed([weak](auto&& sender,auto&& args) {
        auto self=weak.get();
        if (!self || !self->tracks_ || self->busy_ || !self->SkipOptions().IsOpen()) return;
        auto& trim=self->tracks_->trim;
        auto rail=sender.template as<Grid>();
        auto p=args.GetCurrentPoint(rail);
        if (!p.Properties().IsLeftButtonPressed() || trim.held || !trim.enabled(self->sampleDuration_) ||
            rail.ActualWidth()<=40 || !rail.CapturePointer(args.Pointer())) return;
        trim.pointer=p.PointerId();
        self->beginTrim(p.Position().X);
        args.Handled(true);
    });
    rail.PointerMoved([weak](auto&& sender,auto&& args) {
        if (auto self=weak.get();self && self->tracks_) {
            auto& trim=self->tracks_->trim;
            auto rail=sender.template as<Grid>();
            const auto x=args.GetCurrentPoint(rail).Position().X;
            if (trim.held && trim.pointer==args.Pointer().PointerId()) {
                self->moveTrim(x);
                args.Handled(true);
            } else if (!trim.held && trim.enabled(self->sampleDuration_)) {
                const int side=x<20+(trim.a.value+trim.b.value)*0.5*(rail.ActualWidth()-40) ? 1:-1;
                if (trim.over!=side) {
                    trim.over=side;
                    self->drawTrim();
                }
            }
        }
    });
    rail.PointerExited([weak](auto&&,auto&&) {
        if (auto self=weak.get();self && self->tracks_) {
            self->tracks_->trim.over=0;
            self->drawTrim();
        }
    });
    rail.PointerReleased([weak](auto&& sender,auto&& args) {
        if (auto self=weak.get();self && self->tracks_) {
            auto& trim=self->tracks_->trim;
            if (!trim.held || trim.pointer!=args.Pointer().PointerId()) return;
            auto rail=sender.template as<Grid>();
            self->moveTrim(args.GetCurrentPoint(rail).Position().X);
            trim.held=0;
            rail.ReleasePointerCapture(args.Pointer());
            self->drawTrim();
            args.Handled(true);
        }
    });
    auto cancel=[weak](auto&&,auto&& args) {
        if (auto self=weak.get();self && self->tracks_) {
            auto& trim=self->tracks_->trim;
            if (!trim.held || trim.pointer!=args.Pointer().PointerId()) return;
            const auto field=trim.held>0 ? self->IntroSeconds():self->OutroSeconds();
            trim.held=trim.over=0;
            if (self->SkipOptions().IsOpen()) field.Value(trim.prior);
            self->drawTrim();
        }
    };
    rail.PointerCanceled(cancel);
    rail.PointerCaptureLost(cancel);
    SkipOptions().Closed([weak](auto&&,auto&&) {
        if (auto self=weak.get();self && self->tracks_) {
            self->tracks_->trim=TrimControl{};
            self->TrimGlass().Background(nullptr);
        }
    });
}

void MainWindow::beginTrim(double x) {
    auto& trim=tracks_->trim;
    const auto width=SkipRail().ActualWidth()-40;
    if (width<=0 || !trim.enabled(sampleDuration_)) return;
    const auto a=20+std::clamp(trim.a.value,0.,1.)*width;
    const auto b=std::max(a,20+std::clamp(trim.b.value,0.,1.)*width);
    const bool first=x<(a+b)*0.5;
    const auto extra=std::max(0.,10-(b-a)*0.5);
    const auto centre=first ? a-extra:b+extra;
    const auto at=first ? trim.span.start:trim.span.end;
    const bool onHandle=std::abs(x-centre)<=13;
    trim.grab=onHandle ? x-(20.+width*at/sampleDuration_):0.;
    trim.held=first ? 1:-1;
    trim.prior=(first ? IntroSeconds():OutroSeconds()).Value();
    drawTrim();
    if (!onHandle) moveTrim(x);
}

void MainWindow::moveTrim(double x) {
    auto& trim=tracks_->trim;
    const auto width=SkipRail().ActualWidth()-40;
    if (width<=0 || !trim.held || !trim.enabled(sampleDuration_)) return;
    const bool first=trim.held>0;
    const auto other=static_cast<uint32_t>((first ? sampleDuration_-trim.span.end:trim.span.start)/1000);
    const auto fraction=(x-20-trim.grab)/width;
    const auto value=aud_skip_drag(sampleDuration_,other,first ? fraction:1-fraction);
    auto field=first ? IntroSeconds():OutroSeconds();
    if (value>=0 && field.Value()!=value) field.Value(value);
}

void MainWindow::updateTrim(AudSkipWindow span) {
    if (!tracks_) return;
    auto& trim=tracks_->trim;
    trim.span=span;
    if (!trim.enabled(sampleDuration_)) trim.held=trim.over=0;
    drawTrim();
}

void MainWindow::drawTrim() {
    if (!tracks_) return;
    auto& trim=tracks_->trim;
    auto rail=SkipRail();
    const auto w=rail.ActualWidth();
    if (!rail.IsLoaded() || w<96 || !rail.XamlRoot() || sampleDuration_<=0) {
        trim.ticking=false;
        trim.ready=false;
        return;
    }
    try {
        const auto enabled=trim.enabled(sampleDuration_);
        const bool animate=trim.ready && glassMoves() && SkipOptions().IsOpen();
        if (!trim.ticking) trim.last={};
        const auto dt=motion::elapsed(trim.last);
        trim.ticking=trim.a.step(static_cast<double>(trim.span.start)/sampleDuration_,dt,animate && !trim.held);
        trim.ticking|=trim.b.step(static_cast<double>(trim.span.end)/sampleDuration_,dt,animate && !trim.held);
        const auto side=trim.held ? trim.held:trim.over;
        const auto pressure=trim.held ? 1.:0.55;
        trim.ticking|=trim.left.step(side>0 ? pressure:0,dt,animate,AUD_SPRING_PRESS);
        trim.ticking|=trim.right.step(side<0 ? pressure:0,dt,animate,AUD_SPRING_PRESS);
        if (trim.ticking && !tracks_->timer.IsRunning()) tracks_->timer.Start();
        trim.ready=true;
        const auto a=std::clamp(trim.a.value,0.,1.);
        const auto b=std::clamp(trim.b.value,a,1.);
        const auto pin=samplePosition_<0 ? -1. : static_cast<double>(samplePosition_)/sampleDuration_;
        if (usesGlass() && enabled) {
            const auto scale=std::min(2.,rail.XamlRoot().RasterizationScale());
            const AudGlassTrim spec{static_cast<uint32_t>(std::round(w*scale)),
                static_cast<uint32_t>(std::round(32*scale)),static_cast<float>(scale),
                static_cast<float>(a),static_cast<float>(b),static_cast<float>(pin),
                static_cast<float>(trim.left.value),static_cast<float>(trim.right.value),
                rail.ActualTheme()==ElementTheme::Dark ? 1u:0u,trim.span.state};
            std::unique_ptr<AudImage,decltype(&aud_image_free)> image(aud_glass_trim(spec),aud_image_free);
            if (image) {
                if (!trim.bitmap || trim.bitmap.PixelWidth()!=static_cast<int>(spec.width) ||
                    trim.bitmap.PixelHeight()!=static_cast<int>(spec.height)) {
                    trim.bitmap=Media::Imaging::WriteableBitmap(spec.width,spec.height);
                    Media::ImageBrush brush;
                    brush.ImageSource(trim.bitmap);
                    brush.Stretch(Media::Stretch::Fill);
                    TrimGlass().Background(brush);
                }
                auto buffer=trim.bitmap.PixelBuffer();
                if (buffer.Length()==aud_image_size(image.get())) {
                    std::memcpy(buffer.data(),aud_image_bytes(image.get()),buffer.Length());
                    trim.bitmap.Invalidate();
                    TrimGlass().Visibility(Visibility::Visible);
                    SkipFlat().Visibility(Visibility::Collapsed);
                    return;
                }
            }
        }
        TrimGlass().Visibility(Visibility::Collapsed);
        SkipFlat().Visibility(Visibility::Visible);
        const auto width=w-40;
        SkipRegion().Scale({static_cast<float>(b-a),1,1});
        SkipRegion().Translation({static_cast<float>(width*a),0,0});
        if (pin>=0) SkipPin().Margin({20+width*pin-2.5,0,0,0});
        const auto extra=std::max(0.,10-(b-a)*width*0.5);
        TrimLeft().Visibility(enabled ? Visibility::Visible:Visibility::Collapsed);
        TrimRight().Visibility(TrimLeft().Visibility());
        TrimLeft().Translation({static_cast<float>(13.+width*a-extra),0,0});
        TrimRight().Translation({static_cast<float>(13.+width*b+extra),0,0});
    } catch (hresult_error const&) {
        trim.ticking=false;
        TrimGlass().Visibility(Visibility::Collapsed);
        SkipFlat().Visibility(Visibility::Visible);
    }
}

void MainWindow::previewTrim() {
    if (!offlineSmoke_ || !tracks_ || sampleDuration_!=8000 || !SkipOptions().IsOpen()) return;
    auto& trim=tracks_->trim;
    const auto travel=SkipRail().ActualWidth()-40;
    if (travel<=0 || !trim.ready) ExitProcess(134);
    const auto x=20.+trim.a.value*travel;
    beginTrim(x);
    moveTrim(x+travel*0.125);
    trim.held=0;
    if (IntroSeconds().Value()!=2 || OutroSeconds().Value()!=1) ExitProcess(134);
    IntroSeconds().Value(1);
}

// Exercise the same ValueChanged and release paths on the isolated paused
// offline fixture. No global mouse input, window activation or screen access.
void MainWindow::previewDrag(bool down) {
    if (!offlineSmoke_ || !tracks_) return;
    seekPressed_=down;
    tracks_->items[0].held=down;
    drawTrack(0);
    if (down) SeekBar().Value(12000);
    else {
        scrub_.Stop();
        clearPreview(true);
        jump(static_cast<int64_t>(SeekBar().Value()));
    }
}

void MainWindow::trackPreview(bool dock,float fraction) {
    if (!tracks_) return;
    auto& view=tracks_->items[dock];
    if (view.preview==fraction) return;
    view.preview=fraction;
    drawTrack(dock);
}

void MainWindow::roomTrackPreview(float fraction) {
    if (!tracks_ || tracks_->items[7].preview==fraction) return;
    tracks_->items[7].preview=fraction;
    drawTrack(7);
}

void MainWindow::refreshTracks(bool reset) {
    if (!tracks_) return;
    if (reset) tracks_->timer.Stop();
    if (SkipOptions().IsOpen()) drawTrim();
    for (size_t i=0;i<tracks_->items.size();++i) {
        auto& view=tracks_->items[i];
        if (reset) view.restore();
        if (usesGlass() && view.slider.IsLoaded()) drawTrack(i);
    }
}

void MainWindow::drawTrack(size_t index) {
    if (!tracks_) return;
    auto& item=tracks_->items[index];
    auto const& slider=item.slider;
    try {
        const double width=slider.ActualWidth();
        if (!usesGlass() || !slider.IsLoaded() || !slider.IsEnabled() || width<44 ||
            !slider.XamlRoot() || (index==0 && (compact_ || AlbumView().Visibility()!=Visibility::Visible)) ||
            (index==1 && TransportBar().Visibility()!=Visibility::Visible)) {
            if (item.rail) item.restore();
            return;
        }
        if (!item.rail) item.rail=railOf(slider);
        if (!item.rail) return;

        const auto scale=std::min({2.0,slider.XamlRoot().RasterizationScale(),8192/width});
        const double fraction=std::clamp((slider.Value()-slider.Minimum())/
            std::max(1.0,slider.Maximum()-slider.Minimum()),0.0,1.0);
        const bool pointed=item.held || item.pointed || slider.FocusState()==FocusState::Keyboard;
        const bool animate=glassMoves() && item.bitmap;
        if (!item.ticking) item.last={};
        const auto dt=motion::elapsed(item.last);
        item.ticking=item.hover.step(pointed ? 1:0,dt,animate,AUD_SPRING_LIGHT);
        item.ticking|=item.press.step(item.held ? 1:0,dt,animate,item.held ? AUD_SPRING_PRESS:AUD_SPRING_CONTROL);
        item.ticking|=item.lag.step(fraction,dt,animate && item.held);
        AudGlassTrack spec{};
        spec.width=static_cast<uint32_t>(std::round(width*scale));
        spec.height=static_cast<uint32_t>(std::round(item.image.Height()*scale));
        spec.scale=static_cast<float>(scale);
        spec.padding=9;
        spec.preview=item.held ? -1:item.preview;
        spec.hover=static_cast<float>(item.hover.value);
        spec.press=static_cast<float>(item.press.value);
        spec.velocity=static_cast<float>(std::clamp((fraction-item.lag.value)*width/62,-1.0,1.0));
        spec.dark=slider.ActualTheme()==ElementTheme::Dark;
        spec.steps=item.steps;
        bool changed=false;
        if (index<2) {
            auto const& book=index ? playing_:album_;
            const auto span=seekSpan(index!=0);
            const auto start=span.start,end=span.end;
            const bool local=span.scope!=SeekScope::Book;
            if (local!=item.local) {
                if (item.book==book.key && animate && !item.held) {
                    item.beforeZoom=item.shown;
                    item.zoom={1.,0.};
                }
                item.local=local;
                changed=true;
            }
            const auto cuts=aud_skip_window(end-start,toolIndicators_.intro,toolIndicators_.outro);
            const bool trim=local && cuts.state==1;
            const auto from=trim ? static_cast<float>(cuts.start)/(end-start):0.f;
            const auto until=trim ? static_cast<float>(cuts.end)/(end-start):1.f;
            changed|=item.keptFrom!=from || item.keptUntil!=until;
            item.keptFrom=from;
            item.keptUntil=until;
            const auto revision=(index || follows_) && activePlayer() ? bookmarkRevision_:0;
            if (item.book!=book.key || item.first!=start || item.limit!=end || item.revision!=revision ||
                (local && !item.marks.empty())) {
                if (item.book!=book.key) item.zoom={};
                changed=true;
                item.book=book.key;
                item.first=start;
                item.limit=end;
                item.marks.clear();
                item.revision=revision;
                item.pins.clear();
                if (revision) {
                    for (auto at:bookmarkTimes_) {
                        if (at>=end) break;
                        if (at>=start) item.pins.push_back(static_cast<float>(at-start)/static_cast<float>(end-start));
                    }
                }
                auto it=std::upper_bound(book.chapters.begin(),book.chapters.end(),start,
                    [](int64_t at,Chapter const& chapter) { return at<chapter.offset; });
                for (;!local && it!=book.chapters.end() && it->offset<end;++it) {
                    item.marks.push_back(static_cast<float>(it->offset-start)/static_cast<float>(end-start));
                    if (item.marks.size()>512) { item.marks.clear(); break; }
                }
            }
        }
        item.ticking|=item.zoom.step(0.,dt,animate && !item.held && item.preview<0,AUD_SPRING_NAV);
        const auto amount=std::clamp(item.zoom.value,0.,1.);
        item.shown=fraction+(item.beforeZoom-fraction)*amount;
        spec.value=static_cast<float>(item.shown);
        spec.press=std::max(spec.press,static_cast<float>(1.6*amount*(1.-amount)));
        if (item.ticking && !tracks_->timer.IsRunning()) tracks_->timer.Start();
        auto stamp=spec;
        stamp.value=std::round(spec.value*spec.width*8);
        if (item.bitmap && !changed && !std::memcmp(&stamp,&item.painted,sizeof(stamp))) return;

        std::unique_ptr<AudImage,decltype(&aud_image_free)> pixels(
            index==7 ? aud_glass_cue_track(spec):(item.local || !item.pins.empty()) ?
            aud_glass_timeline(spec,item.marks.data(),static_cast<uint32_t>(item.marks.size()),
                               item.pins.data(),static_cast<uint32_t>(item.pins.size()),item.keptFrom,item.keptUntil) :
            aud_glass_track(spec,item.marks.data(),static_cast<uint32_t>(item.marks.size())),aud_image_free);
        if (!pixels) { item.restore(); return; }
        if (!item.bitmap || spec.width!=item.painted.width || spec.height!=item.painted.height) {
            item.bitmap=Media::Imaging::WriteableBitmap(spec.width,spec.height);
            Media::ImageBrush brush;
            brush.ImageSource(item.bitmap);
            brush.Stretch(Media::Stretch::Fill);
            item.image.Background(brush);
        }
        auto buffer=item.bitmap.PixelBuffer();
        if (buffer.Length()!=aud_image_size(pixels.get())) { item.restore(); return; }
        std::memcpy(buffer.data(),aud_image_bytes(pixels.get()),buffer.Length());
        item.bitmap.Invalidate();
        item.painted=stamp;
        item.rail.Opacity(0);
        item.image.Visibility(Visibility::Visible);
    } catch (hresult_error const&) {
        item.restore();
    }
}
}
