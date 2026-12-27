#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include <array>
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
    motion::Spring hover, press, lag;
    motion::Clock::time_point last{};
    bool pointed{}, held{}, ticking{};
    float preview{-1};
    uint32_t steps{};
    std::string book;
    int64_t first{}, limit{};
    std::vector<float> marks;
    AudGlassTrack painted{};

    void restore() {
        if (rail) rail.ClearValue(UIElement::OpacityProperty());
        image.Visibility(Visibility::Collapsed);
        image.Background(nullptr);
        bitmap=nullptr;
        rail=nullptr;
        ticking=false;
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

struct GlassTracks {
    std::array<Track,6> items;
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
        if (!again) all.timer.Stop();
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

void MainWindow::refreshTracks(bool reset) {
    if (!tracks_) return;
    if (reset) tracks_->timer.Stop();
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
        if (item.ticking && !tracks_->timer.IsRunning()) tracks_->timer.Start();

        AudGlassTrack spec{};
        spec.width=static_cast<uint32_t>(std::round(width*scale));
        spec.height=static_cast<uint32_t>(std::round(item.image.Height()*scale));
        spec.scale=static_cast<float>(scale);
        spec.padding=9;
        spec.value=static_cast<float>(fraction);
        spec.preview=item.held ? -1:item.preview;
        spec.hover=static_cast<float>(item.hover.value);
        spec.press=static_cast<float>(item.press.value);
        spec.velocity=static_cast<float>(std::clamp((fraction-item.lag.value)*width/62,-1.0,1.0));
        spec.dark=slider.ActualTheme()==ElementTheme::Dark;
        spec.steps=item.steps;
        bool changed=false;
        if (index<2) {
            auto const& book=index ? playing_:album_;
            const auto start=index ? transportStart():int64_t{};
            const auto end=index ? transportEnd():book.duration;
            if (item.book!=book.key || item.first!=start || item.limit!=end) {
                changed=true;
                item.book=book.key;
                item.first=start;
                item.limit=end;
                item.marks.clear();
                auto it=std::upper_bound(book.chapters.begin(),book.chapters.end(),start,
                    [](int64_t at,Chapter const& chapter) { return at<chapter.offset; });
                for (;it!=book.chapters.end() && it->offset<end;++it) {
                    item.marks.push_back(static_cast<float>(it->offset-start)/static_cast<float>(end-start));
                    if (item.marks.size()>512) { item.marks.clear(); break; }
                }
            }
        }
        auto stamp=spec;
        stamp.value=std::round(spec.value*spec.width*8);
        if (item.bitmap && !changed && !std::memcmp(&stamp,&item.painted,sizeof(stamp))) return;

        std::unique_ptr<AudImage,decltype(&aud_image_free)> pixels(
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
