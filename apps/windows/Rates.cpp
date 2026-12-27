#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Input.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
constexpr uint32_t presets[]{75,100,110,120,125,130,140,150,175,200,250,300};
hstring rateName(uint32_t value) {
    wchar_t text[24]{};
    swprintf_s(text,L"%g×",value/100.0);
    return hstring(text);
}
bool sameRate(AudRate a, AudRate b) {
    return a.token==b.token && a.percent==b.percent && a.standard==b.standard && a.independent==b.independent;
}
}

void MainWindow::ratePreview(uint32_t value) {
    RateText().Text(rateName(value));
    RateDown().IsEnabled(value>50);
    RateUp().IsEnabled(value<300);
    int selected=-1;
    for (size_t i=0;i<rateButtons_.size();++i) {
        rateButtons_[i].IsChecked(presets[i]==value);
        if (presets[i]==value) selected=static_cast<int>(i);
    }
    if (rateChoice_!=selected || settingRate_) {
        movePreset(RateHighlight(),4,RateOptions().IsOpen() && !settingRate_ ? rateChoice_:-1,selected);
        rateChoice_=selected;
    }
}

void MainWindow::fillRates(AudRate rate) {
    editingRate_=rate;
    settingRate_=true;
    RateSlider().Value(rate.percent);
    RateSeparate().IsOn(rate.independent!=0);
    ratePreview(rate.percent);
    RateHint().Text(rate.independent ?
        hstring(L"仅调整本书。关闭后恢复默认倍速 ")+rateName(rate.standard) :
        hstring(L"调整后会更新此账号的默认倍速。已单独设置的书不受影响。"));
    settingRate_=false;
}

void MainWindow::showRates(AudRate selected, AudRate playing) {
    if (!sameRate(selected,selectionRate_)) {
        selectionRate_=selected;
        PlaybackSpeed().Content(box_value(rateName(selected.percent ? selected.percent : 100)));
        ToolTipService::SetToolTip(PlaybackSpeed(),box_value(hstring(selected.independent ? L"本书独立倍速 · 滚轮微调" : L"默认倍速 · 滚轮微调")));
        PlaybackSpeed().IsEnabled(selected.token!=0);
    }
    if (!sameRate(playing,transportRate_)) {
        transportRate_=playing;
        NowSpeed().Content(box_value(rateName(playing.percent ? playing.percent : 100)));
        ToolTipService::SetToolTip(NowSpeed(),box_value(hstring(playing.independent ? L"本书独立倍速 · 滚轮微调" : L"默认倍速 · 滚轮微调")));
    }
    if (RateOptions().IsOpen()) {
        const auto target=rateTransport_ ? playing : selected;
        if (!target.token || target.token!=editingRate_.token) {
            rateTask_.Stop();
            RateOptions().Hide();
        } else if (!rateTask_.IsRunning() && !sameRate(target,editingRate_)) fillRates(target);
    }
}

void MainWindow::applyRate(AudRate current,bool transport,uint32_t value,int mode) {
    if (busy_ || !current.token || LoginView().Visibility()==Visibility::Visible) return;
    Request job;
    job.action=Action::Speed;
    job.proof=current.token;
    job.command=static_cast<int32_t>(value);
    job.save=transport;
    job.at=mode;
    busy_=true;
    enqueue(std::move(job));
}

void MainWindow::stepRate(int step) {
    if (busy_ || demo_) return;
    const bool transport=compact_ || AlbumView().Visibility()!=Visibility::Visible;
    auto rate=transport ? transportRate_ : selectionRate_;
    if (!rate.token) return;
    auto next=std::clamp(static_cast<int>(rate.percent)+step,50,300);
    applyRate(rate,transport,static_cast<uint32_t>(next),rate.independent);
}

// A different album can be open over the playing book. The sender,
// never the visibility of the detail page, determines which rate to edit.
void MainWindow::openRates(bool transport) {
    auto rate=transport ? transportRate_ : selectionRate_;
    if (!rate.token || (transport && !activePlayer())) return;
    if (rateTask_.IsRunning() && editingRate_.token!=rate.token) {
        if (busy_) return;
        rateTask_.Stop();
        applyRate(editingRate_,rateTransport_,static_cast<uint32_t>(RateSlider().Value()),editingRate_.independent);
    }
    rateTransport_=transport;
    const bool different=activePlayer() && selectionRate_.token && selectionRate_.token!=transportRate_.token;
    RateContext().Visibility(different ? Visibility::Visible:Visibility::Collapsed);
    const auto context=different ? hstring(transport ? L"正在播放 · ":L"当前专辑 · ")+
        winrt::to_hstring(transport ? playing_.title:album_.title):hstring{};
    RateContext().Text(context);
    ToolTipService::SetToolTip(RateContext(),different ? box_value(context):nullptr);
    if (!rateTask_.IsRunning()) fillRates(rate);
    RateOptions().ShowAt(transport ? NowSpeed() : PlaybackSpeed());
}

void MainWindow::setupRates() {
    rateTask_=Root().DispatcherQueue().CreateTimer();
    rateTask_.Interval(std::chrono::milliseconds(135));
    rateTask_.IsRepeating(false);
    rateTask_.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) {
            if (self->busy_ || ::GetKeyState(VK_LBUTTON)<0) {self->rateTask_.Start();return;}
            const auto value=static_cast<uint32_t>(self->RateSlider().Value());
            self->applyRate(self->editingRate_,self->rateTransport_,value,self->editingRate_.independent);
        }
    });
    for (auto const& button : {PlaybackSpeed(),NowSpeed()}) {
        button.PointerWheelChanged([this,dock=button==NowSpeed()](auto&&,auto&& args) {
            const auto point=args.GetCurrentPoint(Root()).Properties();
            if (point.IsHorizontalMouseWheel()) return;
            args.Handled(true);
            rateWheel_+=point.MouseWheelDelta();
            const auto steps=rateWheel_/WHEEL_DELTA;
            rateWheel_%=WHEEL_DELTA;
            if (!steps) return;
            const auto target=dock ? transportRate_ : selectionRate_;
            if (!target.token) return;
            if (!rateTask_.IsRunning() || rateTransport_!=dock || editingRate_.token!=target.token) {
                rateTransport_=dock;
                fillRates(target);
            }
            auto value=(std::clamp)(static_cast<int>(RateSlider().Value())+steps*5,50,300);
            RateSlider().Value(value);
        });
    }
    for (size_t i=0;i<std::size(presets);++i) {
        Primitives::ToggleButton b;
        b.Style(desk::style(L"ShelfChoice"));
        b.HorizontalAlignment(HorizontalAlignment::Stretch);
        b.Padding({4,5,4,5});
        Grid::SetColumn(b,static_cast<int>(i%4));
        Grid::SetRow(b,static_cast<int>(i/4));
        b.Content(box_value(rateName(presets[i])));
        b.Click([weak=get_weak(),i](auto&&,auto&&) {
            if (auto self=weak.get()) {
                self->RateSlider().Value(presets[i]);
                self->ratePreview(presets[i]);
            }
        });
        rateButtons_.push_back(b);
        RatePresets().Children().Append(b);
    }
    NowSpeed().Click([this](auto&&,auto&&) { openRates(true); });
    PlaybackSpeed().Click([this](auto&&,auto&&) { openRates(false); });
    RateDown().Click([this](auto&&,auto&&) { RateSlider().Value(RateSlider().Value()-5); });
    RateUp().Click([this](auto&&,auto&&) { RateSlider().Value(RateSlider().Value()+5); });
    RateSlider().ValueChanged([this](auto&&,auto&&) {
        if (settingRate_) return;
        ratePreview(static_cast<uint32_t>(RateSlider().Value()));
        rateTask_.Stop();
        rateTask_.Start();
    });
    RateOptions().Closed([this](auto&&,auto&&) {
        RateContext().Text(L"");
        ToolTipService::SetToolTip(RateContext(),nullptr);
    });
    RateSeparate().Toggled([this](auto&&,auto&&) {
        if (settingRate_) return;
        if (busy_) {fillRates(editingRate_);return;}
        rateTask_.Stop();
        bool separate=RateSeparate().IsOn();
        applyRate(editingRate_,rateTransport_,static_cast<uint32_t>(RateSlider().Value()),separate ? 1 : 2);
    });
}
}
