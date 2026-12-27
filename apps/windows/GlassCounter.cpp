#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
#include <winrt/Microsoft.UI.Xaml.Automation.Peers.h>
#include <winrt/Windows.UI.Text.h>
#include <array>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
// Keep the complete, current number in the native TextBlock. The two
// rows of digit ink are excluded from the automation tree.
struct Column {
    TextBlock old{nullptr},live{nullptr};
    bool changed{};
};

struct Counter {
    Canvas face{nullptr};
    TextBlock label{nullptr};
    std::array<Column,5> columns;
    std::wstring text;
    int value{-1};
    int direction{};
    motion::Spring phase;
    motion::Clock::time_point tick{},change{};
    bool running{};

    void init(Canvas const& view, TextBlock const& number, bool rate) {
        face=view;
        label=number;
        const auto widths=rate ? std::array<double,5>{18,9,18,18,23} : std::array<double,5>{15,15,15,23,0};
        double x=0;
        for (size_t i=0;i<widths.size() && widths[i]>0;++i) {
            for (auto item : {&columns[i].old,&columns[i].live}) {
                TextBlock digit;
                digit.FontSize(number.FontSize());
                digit.FontWeight(number.FontWeight());
                digit.TextAlignment(TextAlignment::Center);
                digit.Width(widths[i]);
                digit.Height(face.Height());
                digit.IsHitTestVisible(false);
                Automation::AutomationProperties::SetAccessibilityView(digit,Automation::Peers::AccessibilityView::Raw);
                Canvas::SetLeft(digit,x);
                face.Children().Append(digit);
                *item=digit;
            }
            x+=widths[i];
        }
        face.Width(x);
        Media::RectangleGeometry clip;
        clip.Rect({0,0,static_cast<float>(x),static_cast<float>(face.Height())});
        face.Clip(clip);
    }

    void draw(bool animate,bool visible) {
        running=phase.step(1,motion::elapsed(tick),animate,AUD_SPRING_PRESS);
        const auto t=std::clamp(phase.value,0.,1.);
        const auto dy=static_cast<float>(direction*face.Height()*0.72);
        for (size_t i=0;i<text.size();++i) {
            auto& c=columns[i];
            if (!c.changed || !running || t>=1) {
                c.old.Opacity(0);
                c.live.Opacity(1);
                c.live.Translation({0,0,0});
                continue;
            }
            c.old.Translation({0,-dy*static_cast<float>(t),0});
            c.live.Translation({0,dy*static_cast<float>(1-t),0});
            c.old.Opacity(1-t);
            c.live.Opacity(t);
        }
        label.Opacity(visible ? 0:1);
        face.Visibility(visible ? Visibility::Visible:Visibility::Collapsed);
    }
};
}

struct GlassCounters {
    std::array<Counter,3> rows;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
};

void MainWindow::setupCounters() {
    counters_=std::make_shared<GlassCounters>();
    counters_->rows[0].init(RateDigits(),RateText(),true);
    counters_->rows[1].init(VolumeDigits(),VolumeText(),false);
    counters_->rows[2].init(readingScale_.digits,readingScale_.value,false);
    auto timer=Root().DispatcherQueue().CreateTimer();
    counters_->timer=timer;
    timer.Interval(std::chrono::milliseconds(16));
    timer.Tick([weak=get_weak()](auto&& sender,auto&&) {
        bool live=false;
        if (auto self=weak.get(); self && self->counters_) {
            for (auto& row:self->counters_->rows) {
                if (row.running) row.draw(self->glassMoves() && row.label.IsLoaded(),self->glassLayout());
                live|=row.running;
            }
        }
        if (!live) sender.Stop();
    });
}

void MainWindow::updateCounter(bool rate,uint32_t value,bool animate) {
    displayCounter(rate ? 0:1,value,animate);
}

void MainWindow::displayCounter(size_t index,uint32_t value,bool animate) {
    if (!counters_ || index>=counters_->rows.size()) return;
    const bool rate=index==0;
    auto& row=counters_->rows[index];
    if (row.value==static_cast<int>(value) && animate) return;
    value=std::min(value,rate ? 300u:index==2 ? 150u:100u);
    wchar_t number[12]{};
    if (rate) swprintf_s(number,L"%u.%02u×",value/100,value%100);
    else swprintf_s(number,L"%3u%%",value);
    const std::wstring next=number;
    row.label.Text(hstring(next));
    auto now=motion::Clock::now();
    const bool roll=animate && glassMoves() && row.label.IsLoaded() && row.text.size()==next.size() &&
        now-row.change>std::chrono::milliseconds(65);
    row.direction=static_cast<int>(value)>row.value ? 1:-1;
    row.value=static_cast<int>(value);
    row.change=now;
    row.phase={};
    row.tick={};
    for (size_t i=0;i<next.size() && i<row.columns.size();++i) {
        auto& c=row.columns[i];
        c.changed=roll && row.text[i]!=next[i];
        if (c.changed) c.old.Text(hstring(row.text.substr(i,1)));
        c.live.Text(hstring(next.substr(i,1)));
        c.old.Foreground(row.label.Foreground());
        c.live.Foreground(row.label.Foreground());
    }
    if (roll && !counters_->timer.IsRunning()) counters_->timer.Start();
    row.text=next;
    row.draw(roll,glassLayout());
}
}
