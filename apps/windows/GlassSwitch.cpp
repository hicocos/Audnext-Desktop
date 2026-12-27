#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include "Interface.h"
#include <array>
#include <cmath>
#include <cstring>
#include <winrt/Microsoft.UI.Input.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

// The live ToggleSwitch owns the gesture, focus visuals and automation
// peer. The adjacent, non-hit-testable surface only replaces template ink.
struct GlassSwitch {
    weak_ref<ToggleSwitch> control;
    weak_ref<Border> view;
    weak_ref<FrameworkElement> ink;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
    Media::Imaging::WriteableBitmap bitmap{nullptr};
    motion::Spring position,press,hover;
    motion::Clock::time_point last{};
    bool held{},pointed{},dragging{};
    double start{},from{},drag{};
    std::array<float,4> drawn{};

    void restore() {
        timer.Stop();
        if (auto original=ink.get()) original.ClearValue(UIElement::OpacityProperty());
        ink=weak_ref<FrameworkElement>{};
        if (auto face=view.get()) {
            face.Visibility(Visibility::Collapsed);
            face.Background(nullptr);
        }
        bitmap=nullptr;
        held=pointed=dragging=false;
        last={};
    }
};

void MainWindow::bindSwitch(ToggleSwitch const& toggle,Border const& face) {
    auto state=std::make_shared<GlassSwitch>();
    state->control=winrt::make_weak(toggle);
    state->view=winrt::make_weak(face);
    state->timer=Root().DispatcherQueue().CreateTimer();
    state->timer.Interval(std::chrono::milliseconds(16));
    std::erase_if(switches_,[](auto const& item) { return item.expired(); });
    switches_.push_back(state);
    toggle.Width(52);
    toggle.VerticalAlignment(VerticalAlignment::Center);
    face.Width(52);
    face.Height(32);
    face.CornerRadius({16,16,16,16});
    auto weak=get_weak();
    state->timer.Tick([weak,info=std::weak_ptr<GlassSwitch>(state)](auto&& timer,auto&&) {
        auto data=info.lock();
        if (auto self=weak.get();self && data) self->drawSwitch(data);
        else timer.Stop();
    });
    auto update=[weak,state](auto&&,auto&&) {
        if (auto self=weak.get()) self->drawSwitch(state);
    };
    toggle.Loaded(update);
    toggle.Unloaded([state](auto&&,auto&&) { state->restore(); });
    toggle.Toggled(update);
    toggle.IsEnabledChanged(update);
    toggle.ActualThemeChanged(update);
    toggle.SizeChanged(update);
    toggle.GotFocus(update);
    toggle.LostFocus(update);
    auto observe=[toggle,weak,state](RoutedEvent const& event,int mode) {
        toggle.AddHandler(event,box_value<Input::PointerEventHandler>(
            [weak,state,mode](auto&& sender,auto&& args) {
                auto self=weak.get();
                if (!self || !self->usesGlass()) return;
                const auto input=sender.template as<ToggleSwitch>();
                if (mode==0 || mode==1) state->pointed=mode==1;
                else if (mode==2) {
                    state->held=true;
                    state->dragging=false;
                    state->start=args.GetCurrentPoint(input).Position().X;
                    state->from=input.IsOn() ? 1:0;
                } else if (mode==3) {
                    if (!state->held) return;
                    double dx=args.GetCurrentPoint(input).Position().X-state->start;
                    if (std::abs(dx)>2) state->dragging=true;
                    state->drag=std::clamp(state->from+dx/21.5,0.,1.);
                } else state->held=state->dragging=false;
                self->drawSwitch(state);
            }),true);
    };
    observe(UIElement::PointerExitedEvent(),0);
    observe(UIElement::PointerEnteredEvent(),1);
    observe(UIElement::PointerPressedEvent(),2);
    observe(UIElement::PointerMovedEvent(),3);
    observe(UIElement::PointerReleasedEvent(),4);
    observe(UIElement::PointerCaptureLostEvent(),4);
    observe(UIElement::PointerCanceledEvent(),4);
}

void MainWindow::refreshSwitches() {
    for (auto const& weak:switches_) if (auto face=weak.lock()) drawSwitch(face);
}

void MainWindow::drawSwitch(std::shared_ptr<GlassSwitch> const& data) {
    auto& state=*data;
    const auto input=state.control.get();
    const auto face=state.view.get();
    if (!face || !input || !usesGlass() || !input.IsEnabled() || !input.IsLoaded()) {
        state.restore();
        return;
    }
    try {
        auto original=state.ink.get();
        if (!original) {
            if (Media::VisualTreeHelper::GetChildrenCount(input)<1) return;
            original=Media::VisualTreeHelper::GetChild(input,0).try_as<FrameworkElement>();
            if (!original) return;
            state.ink=winrt::make_weak(original);
        }
        const bool animate=glassMoves() && state.bitmap;
        if (!state.timer.IsRunning()) state.last={};
        const auto dt=motion::elapsed(state.last);
        const auto target=state.dragging ? state.drag:(input.IsOn() ? 1.:0.);
        bool running=state.position.step(target,dt,animate && !state.dragging);
        running|=state.press.step(state.held ? 1:0,dt,animate,state.held ? AUD_SPRING_PRESS:AUD_SPRING_CONTROL);
        running|=state.hover.step(state.pointed ? 1:0,dt,animate,AUD_SPRING_LIGHT);
        if (running && !state.timer.IsRunning()) state.timer.Start();
        if (!running) state.timer.Stop();
        const bool dark=input.ActualTheme()==ElementTheme::Dark;
        const bool focus=input.FocusState()==FocusState::Keyboard;
        face.BorderThickness(focus ? Thickness{1.5,1.5,1.5,1.5}:Thickness{});
        if (focus) face.BorderBrush(desk::color(dark ? 0x97EBD7:0x065B53));
        const std::array<float,4> stamp{static_cast<float>(state.position.value),static_cast<float>(state.press.value),
            static_cast<float>(state.hover.value),dark ? 1.f:0.f};
        if (state.bitmap && state.drawn==stamp) return;
        std::unique_ptr<AudImage,decltype(&aud_image_free)> pixels(
            aud_glass_switch(stamp[0],stamp[1],stamp[2],dark),aud_image_free);
        if (!pixels) { state.restore(); return; }
        if (!state.bitmap) {
            state.bitmap=Media::Imaging::WriteableBitmap(156,96);
            Media::ImageBrush brush;
            brush.ImageSource(state.bitmap);
            brush.Stretch(Media::Stretch::Fill);
            face.Background(brush);
        }
        auto buffer=state.bitmap.PixelBuffer();
        if (buffer.Length()!=aud_image_size(pixels.get())) { state.restore(); return; }
        std::memcpy(buffer.data(),aud_image_bytes(pixels.get()),buffer.Length());
        state.bitmap.Invalidate();
        state.drawn=stamp;
        original.Opacity(0);
        face.Visibility(Visibility::Visible);
    } catch (hresult_error const&) {
        state.restore();
    }
}
}
