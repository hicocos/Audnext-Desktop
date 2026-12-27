#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Input.h>
#include <cmath>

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

void MainWindow::showRateEstimate(uint32_t value) {
    if (value<50 || rateBasis_<=0) { RateEstimate().Text(L""); return; }
    const auto seconds=static_cast<int64_t>(std::ceil(static_cast<double>(rateBasis_)/(10.*value)));
    const auto part=[](int64_t n) {return (n<10 ? L"0":L"")+std::to_wstring(n);};
    const auto clock=(seconds>=3600 ? part(seconds/3600)+L":":std::wstring{})+
        part(seconds/60%60)+L":"+part(seconds%60);
    RateEstimate().Text(rateScope_+hstring(clock));
}

void MainWindow::ratePreview(uint32_t value) {
    showRateEstimate(value);
    updateCounter(true,value,RateOptions().IsOpen() && !settingRate_);
    RateDown().IsEnabled(value>50);
    RateUp().IsEnabled(value<300);
    int selected=-1;
    for (size_t i=0;i<rateButtons_.size();++i) {
        rateButtons_[i].IsChecked(presets[i]==value);
        if (presets[i]==value) selected=static_cast<int>(i);
    }
    if (rateChoice_!=selected || !RateOptions().IsOpen()) {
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

void MainWindow::renderRate(AudRate rate,bool transport) {
    auto button=transport ? NowSpeed():PlaybackSpeed();
    const auto value=rateName(rate.percent ? rate.percent:100);
    button.Content(box_value(value));
    desk::tip(button,hstring(rate.independent ? L"本书独立倍速 ":L"默认倍速 ")+value+L" · 滚轮微调");
    styleListening();
    button.IsEnabled(rate.token!=0);
}

void MainWindow::showRates(AudRate selected, AudRate playing) {
    const bool pending=rateTask_.IsRunning();
    if (!sameRate(selected,selectionRate_)) {
        selectionRate_=selected;
        if (!(pending && !rateTransport_ && editingRate_.token==selected.token)) renderRate(selected,false);
    }
    if (!sameRate(playing,transportRate_)) {
        transportRate_=playing;
        if (!(pending && rateTransport_ && editingRate_.token==playing.token)) renderRate(playing,true);
    }
    const auto target=rateTransport_ ? playing : selected;
    if (target.token!=editingRate_.token) {
        rateTask_.Stop();
        if (showingRate_) hideReadout();
    }
    if (RateOptions().IsOpen()) {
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
    rateWriting_=true;
    busy_=true;
    enqueue(std::move(job));
}

void MainWindow::confirmRate(AudRate value,bool transport,bool failed) {
    if (!value.token || RateOptions().IsOpen() || previewAlbum_ || previewBar_ ||
        scrub_.IsRunning() || seekPressed_ || LibraryOverlay().Visibility()==Visibility::Visible) return;
    const auto button=transport ? toolAnchor(NowSpeed()):PlaybackSpeed();
    if (!button.IsLoaded() || button.ActualWidth()<1 || (transport ?
        (!activePlayer() || TransportBar().Visibility()!=Visibility::Visible) :
        (compact_ || AlbumView().Visibility()!=Visibility::Visible))) return;
    const auto point=button.TransformToVisual(Root()).TransformPoint({static_cast<float>(button.ActualWidth()/2),0});
    wchar_t text[16]{};
    swprintf_s(text,L"%u.%02u×",value.percent/100,value.percent%100);
    RateAmount().Text(text);
    RateScope().Text(failed ? L"未保存":value.independent ? L"本书倍速":L"默认倍速");
    RateScope().Foreground(desk::color(failed ? 0xFFB3AD:0x97EBD7));
    placeReadout(transport,point.X,point.Y,0,true);
}

// Wheel and keyboard advances accumulate against the same pending value.
// RateSlider owns quantization and coalesces the final command, even while
// an earlier write is finishing on the serial playback queue.
void MainWindow::stepRate(int step,bool transport) {
    if ((busy_ && !rateWriting_) || demo_) return;
    const auto target=transport ? transportRate_:selectionRate_;
    if (!target.token || (transport && !activePlayer())) return;
    if (rateTask_.IsRunning() && editingRate_.token!=target.token) {
        if (busy_) return;
        rateTask_.Stop();
        applyRate(editingRate_,rateTransport_,static_cast<uint32_t>(RateSlider().Value()),editingRate_.independent);
    }
    if ((!rateTask_.IsRunning() && !rateWriting_) || editingRate_.token!=target.token) fillRates(target);
    rateTransport_=transport;
    const auto next=std::clamp(static_cast<int>(RateSlider().Value())+step,50,300);
    if (next==static_cast<int>(RateSlider().Value())) {
        if (!rateWriting_ && !rateTask_.IsRunning()) confirmRate(target,transport);
        return;
    }
    RateSlider().Value(next);
    (transport ? NowSpeed():PlaybackSpeed()).Content(box_value(rateName(static_cast<uint32_t>(next))));
}

// A different album can be open over the playing book. The sender,
// never the visibility of the detail page, determines which rate to edit.
void MainWindow::openRates(bool transport) {
    if (showingRate_) hideReadout();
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
    const bool playing=activePlayer() && (transport || rate.token==transportRate_.token);
    const auto at=std::clamp(audio_.position,transportStart(),std::max(transportStart(),transportEnd()-1));
    rateBasis_=playing ? transportEnd()-at:album_.duration;
    rateScope_=playing ? (queue_.track ? L"本集约余 ":L"约剩 "):L"全书约 ";
    if (!rateTask_.IsRunning()) fillRates(rate);
    else showRateEstimate(static_cast<uint32_t>(RateSlider().Value()));
    RateOptions().ShowAt(transport ? toolAnchor(NowSpeed()) : PlaybackSpeed());
}

void MainWindow::chooseRate(size_t index) {
    if (index>=std::size(presets)) return;
    RateSlider().Value(presets[index]);
    ratePreview(presets[index]);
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
            const auto token=dock ? transportRate_.token:selectionRate_.token;
            if (wheelToken_!=token) { wheelToken_=token; rateWheel_=0; }
            rateWheel_+=point.MouseWheelDelta();
            const auto steps=rateWheel_/WHEEL_DELTA;
            rateWheel_%=WHEEL_DELTA;
            if (steps) stepRate(steps*5,dock);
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
        bindPresetKeys(b,true,i);
        b.Click([weak=get_weak(),i](auto&&,auto&&) {
            if (auto self=weak.get()) self->chooseRate(i);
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
    RateOptions().Opened([this](auto&&,auto&&) {
        updateCounter(true,static_cast<uint32_t>(RateSlider().Value()),false);
    });
    RateOptions().Closed([this](auto&&,auto&&) {
        rateBasis_=0;
        RateEstimate().Text(L"");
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
