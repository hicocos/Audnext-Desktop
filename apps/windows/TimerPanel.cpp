#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <ctime>
#include <cstring>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace std::chrono_literals;

// The target clock is advisory. The audio worker owns the deadline, even
// across a wall clock adjustment, a paused player or a change of album.
void MainWindow::updateAlarm() {
    const auto unit=queue_.track ? L"集":L"章";
    auto main=sleepLabel();
    hstring detail;
    int minute=-1;
    if (sleep_.mode==1) {
        main=L"剩余 "+main;
        const auto end=std::time(nullptr)+sleep_.seconds;
        std::tm local{};
        if (localtime_s(&local,&end)==0) {
            minute=local.tm_hour*60+local.tm_min;
            wchar_t target[8]{};
            swprintf_s(target,L"%02d:%02d",local.tm_hour,local.tm_min);
            detail=sleep_.finish_chapter ? hstring(target)+L" 后播完本"+hstring(unit)+L"再停" :
                L"预计 "+hstring(target)+L" 暂停";
        } else detail=L"选择下方的时间或章数";
    } else if (sleep_.mode==2) {
        if (sleep_.end_ms<0) detail=L"按队列顺序播放后暂停";
        else {
            auto at=sleep_.end_ms/1000;
            wchar_t text[48]{};
            swprintf_s(text,L"在全书 %02lld:%02lld:%02lld 暂停",at/3600,at/60%60,at%60);
            detail=text;
        }
    } else if (sleep_.mode==3) detail=L"已暂停播放";
    else {
        main=L"未开启定时";
        detail=L"选择下方的时间或章数";
    }
    if (TimerHeadline().Text()!=main) TimerHeadline().Text(main);
    if (TimerDetail().Text()!=detail) TimerDetail().Text(detail);
    const bool enabled=sleep_.mode==1 || sleep_.mode==2;
    SleepExtend().Visibility(enabled ? Visibility::Visible:Visibility::Collapsed);
    SleepHint().Text(repeat_.current ? hstring(L"按")+unit+L"定时会结束片段复听":hstring(L"暂停时也会计时，最多 6 小时"));
    if ((!usesGlass() ? -2:minute)==alarmMinute_) return;
    alarmMinute_=-2;
    TimerDial().Visibility(Visibility::Collapsed);
    TimerSymbol().Visibility(Visibility::Visible);
    if (!usesGlass()) return;
    std::unique_ptr<AudImage,decltype(&aud_image_free)> raw(aud_glass_alarm(minute),aud_image_free);
    if (!raw) return;
    Media::Imaging::WriteableBitmap picture(144,144);
    auto buffer=picture.PixelBuffer();
    if (buffer.Length()!=aud_image_size(raw.get())) return;
    std::memcpy(buffer.data(),aud_image_bytes(raw.get()),buffer.Length());
    picture.Invalidate();
    TimerDial().Source(picture);
    TimerDial().Visibility(Visibility::Visible);
    TimerSymbol().Visibility(Visibility::Collapsed);
    alarmMinute_=minute;
}

void MainWindow::timerTab(bool chapters,bool animate) {
    const int next=chapters ? 1:0;
    const int from=animate ? timerTab_:-1;
    timerTab_=next;
    SleepTimeTab().IsChecked(!chapters);
    SleepCountTab().IsChecked(chapters);
    TimeForm().Visibility(chapters ? Visibility::Collapsed:Visibility::Visible);
    CountForm().Visibility(chapters ? Visibility::Visible:Visibility::Collapsed);
    SleepError().Visibility(Visibility::Collapsed);
    movePreset(SleepModeRing(),2,from,next,0);
    auto form=chapters ? CountForm():TimeForm();
    if (from>=0 && from!=next && glassMoves()) {
        form.TranslationTransition(nullptr);
        form.OpacityTransition(nullptr);
        form.Translation({chapters ? 14.f:-14.f,0,0});
        form.Opacity(0.40);
        Vector3Transition slide;
        slide.Duration(245ms);
        ScalarTransition fade;
        fade.Duration(180ms);
        form.TranslationTransition(slide);
        form.OpacityTransition(fade);
        form.Translation({0,0,0});
        form.Opacity(1.);
    }
}

void MainWindow::setupTimerPanel() {
    SleepTimeTab().Click([this](auto&&,auto&&){ timerTab(false,true); });
    SleepCountTab().Click([this](auto&&,auto&&){ timerTab(true,true); });
    for (auto const& key:{SleepTimeTab(),SleepCountTab()}) {
        key.KeyDown([weak=get_weak()](auto&&,auto&& event) {
            using Key=Windows::System::VirtualKey;
            if (event.Key()!=Key::Left && event.Key()!=Key::Right) return;
            if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
            if (auto self=weak.get()) {
                event.Handled(true);
                const bool chapters=event.Key()==Key::Right;
                self->timerTab(chapters,true);
                (chapters ? self->SleepCountTab():self->SleepTimeTab()).Focus(FocusState::Keyboard);
            }
        });
    }
    size_t n=0;
    for (auto const& key:{CountOne(),CountTwo(),CountThree(),CountFive(),CountTen()}) {
        constexpr uint32_t choices[]{1,2,3,5,10};
        const auto number=choices[n++];
        key.Click([this,number](auto&&,auto&&) { schedule(2,number); });
    }
    SleepOptions().Opened([this](auto&&,auto&&) {
        updateAlarm();
        (timerTab_ ? SleepCountTab():SleepTimeTab()).Focus(FocusState::Programmatic);
    });
}
}
