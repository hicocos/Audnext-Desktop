#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
constexpr uint32_t presets[]{75,100,125,150,200,300};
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
    for (size_t i=0;i<rateButtons_.size();++i) rateButtons_[i].IsChecked(presets[i]==value);
}

void MainWindow::fillRates(AudRate rate) {
    editingRate_=rate;
    settingRate_=true;
    RateSlider().Value(rate.percent);
    RateSeparate().IsChecked(rate.independent!=0);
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
        ToolTipService::SetToolTip(PlaybackSpeed(),box_value(hstring(selected.independent ? L"本书独立倍速" : L"默认倍速")));
        PlaybackSpeed().IsEnabled(selected.token!=0);
    }
    if (!sameRate(playing,transportRate_)) {
        transportRate_=playing;
        NowSpeed().Content(box_value(rateName(playing.percent ? playing.percent : 100)));
        ToolTipService::SetToolTip(NowSpeed(),box_value(hstring(playing.independent ? L"本书独立倍速" : L"默认倍速")));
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

void MainWindow::setupRates() {
    rateTask_=Root().DispatcherQueue().CreateTimer();
    rateTask_.Interval(std::chrono::milliseconds(135));
    rateTask_.IsRepeating(false);
    rateTask_.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) {
            if (self->busy_) {self->rateTask_.Start();return;}
            const auto value=static_cast<uint32_t>(self->RateSlider().Value());
            self->applyRate(self->editingRate_,self->rateTransport_,value,self->editingRate_.independent);
        }
    });
    StackPanel line{nullptr};
    for (size_t i=0;i<std::size(presets);++i) {
        if (i%3==0) {
            line=StackPanel();
            line.Orientation(Orientation::Horizontal);
            line.Spacing(6);
            RatePresets().Children().Append(line);
        }
        Primitives::ToggleButton b;
        b.Style(desk::style(L"ShelfChoice"));
        b.Width(94);
        b.Content(box_value(rateName(presets[i])));
        b.Click([weak=get_weak(),i](auto&&,auto&&) {
            if (auto self=weak.get()) {
                self->RateSlider().Value(presets[i]);
                self->ratePreview(presets[i]);
            }
        });
        rateButtons_.push_back(b);
        line.Children().Append(b);
    }
    NowSpeed().Click([this](auto&&,auto&&){if (activePlayer()) RateOptions().ShowAt(NowSpeed());});
    RateOptions().Opening([this](auto&&,auto&&) {
        rateTransport_=compact_ || AlbumView().Visibility()!=Visibility::Visible;
        fillRates(rateTransport_ ? transportRate_ : selectionRate_);
    });
    RateDown().Click([this](auto&&,auto&&) { RateSlider().Value(RateSlider().Value()-5); });
    RateUp().Click([this](auto&&,auto&&) { RateSlider().Value(RateSlider().Value()+5); });
    RateSlider().ValueChanged([this](auto&&,auto&&) {
        if (settingRate_) return;
        ratePreview(static_cast<uint32_t>(RateSlider().Value()));
        rateTask_.Stop();
        rateTask_.Start();
    });
    RateSeparate().Click([this](auto&&,auto&&) {
        if (busy_) {fillRates(editingRate_);return;}
        rateTask_.Stop();
        bool separate=RateSeparate().IsChecked().Value();
        applyRate(editingRate_,rateTransport_,static_cast<uint32_t>(RateSlider().Value()),separate ? 1 : 2);
    });
}
}
