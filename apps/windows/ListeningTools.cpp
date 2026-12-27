#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <cmath>

namespace winrt::Audnext::implementation {
using Microsoft::UI::Xaml::Visibility;
namespace {
constexpr uint32_t fades[] = {0,5,10,30,60,120};
bool whole(double x, int low, int high) {
    return std::isfinite(x) && x >= low && x <= high && std::floor(x) == x;
}
hstring clockLabel(int64_t seconds) {
    auto part = [](int64_t n) { return (n < 10 ? L"0" : L"") + std::to_wstring(n); };
    return hstring((seconds >= 3600 ? part(seconds / 3600) + L":" : std::wstring{}) +
        part(seconds / 60 % 60) + L":" + part(seconds % 60));
}
}

hstring MainWindow::sleepLabel() const {
    if (sleep_.mode == 1) return clockLabel(sleep_.seconds);
    if (sleep_.mode == 2) {
        if (sleep_.chapters <= 1) return queue_.track ? L"本集结束" : L"本章结束";
        return hstring(L"剩 " + std::to_wstring(sleep_.chapters) + (queue_.track ? L" 集" : L" 章"));
    }
    if (sleep_.mode == 3) return L"定时结束";
    return {};
}

void MainWindow::showTimerOptions(AudTimerOptions options) {
    using Microsoft::UI::Xaml::ElementTheme;
    timerOptions_=options;
    queueGlass();
    const auto tone=room_ || options.night ? ElementTheme::Dark : ElementTheme::Default;
    AlbumView().RequestedTheme(tone);
    SleepContent().RequestedTheme(tone);
    Root().RequestedTheme(compact_ && options.night ? ElementTheme::Dark :
        style_.theme==2 ? ElementTheme::Dark : style_.theme==1 ? ElementTheme::Light : ElementTheme::Default);
    PlayerNight().IsChecked(options.night==1);
    const auto n=options.minutes;
    QuickLast().Visibility(n==15 || n==30 || n==60 ? Visibility::Collapsed : Visibility::Visible);
    QuickLast().Text(hstring(L"沿用上次 " + std::to_wstring(n) + L" 分钟"));
}

void MainWindow::showSleep(AudSleep s) {
    sleep_ = s;
    auto label = sleepLabel();
    SleepLabel().Text(label.empty() ? hstring(L"定时关闭") : label);
    auto hint = hstring(L"按实际时间倒计时，暂停时也计时。");
    if (s.mode == 1) hint = L"剩余 " + label + (s.finish_chapter ? L" · 到时播完本章" : L"");
    else if (s.mode == 2 && s.end_ms < 0) hint = label + L" · 按队列顺序播放后暂停";
    else if (s.mode == 2) hint = label + L" · 在 " + clockLabel(s.end_ms / 1000) + L" 暂停";
    else if (s.mode == 3) hint = L"定时结束，已暂停";
    if (repeat_.current) hint = hint + L"  设置按章定时将结束复听。";
    SleepHint().Text(hint);
    desk::tip(SleepButton(),s.mode ? hint : hstring(L"定时关闭"));
    desk::tip(NowTimer(),s.mode ? hint : hstring(L"定时关闭"));
    auto indicator=desk::color(0x20BA9A,s.mode==1 || s.mode==2 ? 42:0);
    NowTimer().Background(indicator);
    SleepButton().Background(indicator);
    auto extra = hstring(s.mode == 2 ? (queue_.track ? L"再听一集" : L"再听一章") : L"延长 5 分钟");
    auto canExtend = s.mode == 1 || (s.mode == 2 && (queue_.track ? queue_.can_extend != 0 : s.end_ms < audio_.duration));
    QuickChapter().Text(queue_.track ? L"本集结束" : L"本章结束");
    ExtendSleep().Content(winrt::box_value(s.mode==1 ? hstring(L"+5 分") : extra));
    const auto extended=s.mode==1 ? Visibility::Visible : Visibility::Collapsed;
    ExtendTen().Visibility(extended);
    ExtendFifteen().Visibility(extended);
    QuickExtraTen().Visibility(extended);
    QuickExtraFifteen().Visibility(extended);
    ExtendSleep().IsEnabled(canExtend);
    QuickExtend().Text(extra);
    QuickExtend().IsEnabled(canExtend);
    CancelSleep().IsEnabled(s.mode == 1 || s.mode == 2);
    QuickCancel().IsEnabled(CancelSleep().IsEnabled());
}

void MainWindow::schedule(int32_t mode, uint32_t value, bool quick) {
    if (busy_ || !activePlayer()) return;
    Request job;
    job.action = Action::SleepTimer;
    job.command = mode;
    job.index = value;
    job.save = quick ? sleep_.finish_chapter == 1 : FinishChapter().IsChecked().Value();
    int index = FadeAudio().SelectedIndex();
    job.at = (quick || index < 0 || static_cast<size_t>(index) >= std::size(fades)) ? sleep_.fade_seconds : fades[index];
    busy_ = true;
    enqueue(std::move(job));
}

void MainWindow::showRule(AudSkip rule) {
    rule_=rule;
    SkipButton().Visibility(rule.state<0 ? Visibility::Collapsed : Visibility::Visible);
    renderSkipLabel();
}

void MainWindow::renderSkipLabel() {
    const auto& rule=rule_;
    const bool active=rule.intro || rule.outro;
    std::wstring title=L"片头片尾";
    if (active) title=L"片头 " + std::to_wstring(rule.intro) + L"s · 片尾 " + std::to_wstring(rule.outro) + L"s";
    if (rule.state==2) title=L"片头片尾 · 待确认";
    const bool compact=SkipLabel().MaxWidth()<100;
    SkipLabel().Text(compact ? hstring(L"片头片尾"):hstring(title));
    if (compact && (active || rule.state==2)) SkipButton().Background(desk::color(0x20BA9A,43));
    else SkipButton().ClearValue(Microsoft::UI::Xaml::Controls::Control::BackgroundProperty());
    if (rule.state==1) title+=L" · 待同步";
    if (rule.state==3) title+=L" · 本机";
    desk::tip(SkipButton(),hstring(title));
}

void MainWindow::readPlayingSkip() {
    if (busy_ || !activePlayer() || !transportRate_.token) return;
    Request job;
    job.action=Action::ReadSkip;
    job.proof=transportRate_.token;
    busy_=true;
    enqueue(std::move(job));
}

void MainWindow::presentRule(AudSkip rule, uint64_t transportToken) {
    if (rule.state<0 || (transportToken && (transportToken!=transportRate_.token || !activePlayer()))) return;
    draftRule_=rule;
    skipToken_=transportToken;
    SkipContext().Visibility(transportToken ? Visibility::Visible:Visibility::Collapsed);
    SkipContext().Text(transportToken ? hstring(L"正在播放 · ")+winrt::to_hstring(playing_.title):hstring{});
    std::wstring text=offline_ ? L"离线修改会在登录原账号后同步。":L"仅作用于此专辑，随账号同步。";
    if (rule.state==1) text=L"已保存到本机，联网后自动同步。";
    if (rule.state==2) text=L"其他设备已修改，已载入站点设置。请核对后重新保存。";
    if (rule.state==3) text=L"站点暂不支持同步，此设置仅在本机生效。";
    SkipHint().Text(text);
    IntroSeconds().Value(rule.intro);
    OutroSeconds().Value(rule.outro);
    if (!SkipOptions().IsOpen()) {
        sampleSkip();
        SkipOptions().ShowAt(transportToken ? NowSkip():SkipButton());
    }
}

void MainWindow::sampleSkip() {
    sampleDuration_=sampleIntro_=sampleOutro_=0;
    if (activePlayer() && (skipToken_ || (follows_ && playing_.key==album_.key))) {
        const auto& chapters=skipToken_ ? playing_.chapters:album_.chapters;
        auto at=(std::min)(audio_.position,transportEnd()-1);
        auto next=std::upper_bound(chapters.begin(),chapters.end(),at,
            [](int64_t pos,Chapter const& chapter){ return pos<chapter.offset; });
        if (next!=chapters.begin() && at<(next-1)->end) {
            auto const& chapter=*(next-1);
            sampleDuration_=chapter.end-chapter.offset;
            sampleIntro_=(at-chapter.offset)/1000;
            sampleOutro_=(chapter.end-at+999)/1000;
            SkipSample().Text(L"打开时的章节进度   "+clockLabel(sampleIntro_)+L" / "+clockLabel(sampleDuration_/1000));
        }
    }
    SkipSample().Visibility(sampleDuration_>0 ? Visibility::Visible : Visibility::Collapsed);
    const auto fill=[](auto const& button, int64_t value, std::wstring prefix) {
        const bool show=value>=1 && value<=180;
        button.Visibility(show ? Visibility::Visible : Visibility::Collapsed);
        if (show) button.Content(box_value(hstring(prefix+std::to_wstring(value)+L" 秒")));
        return show;
    };
    fill(UseIntro(),sampleIntro_,L"用当前进度设片头 · ");
    fill(UseOutro(),sampleOutro_,L"用剩余时间设片尾 · ");
    guideSkip();
}

void MainWindow::guideSkip() {
    auto a=IntroSeconds().Value(), b=OutroSeconds().Value();
    if (!whole(a,0,180) || !whole(b,0,180)) SkipGuide().Text(L"请输入 0 至 180 的整数秒。");
    else if (sampleDuration_>0 && (a+b)*1000>=sampleDuration_)
        SkipGuide().Text(L"片头片尾合计不短于本章，本章将完整播放。");
    else SkipGuide().Text(L"每项可设 0–180 秒，0 为关闭。过短的章节会完整播放。");
}

void MainWindow::saveSkip() {
    if (busy_ || draftRule_.state<0) return;
    if (skipToken_ && (skipToken_!=transportRate_.token || !activePlayer())) { SkipOptions().Hide(); return; }
    double a = IntroSeconds().Value(), b = OutroSeconds().Value();
    if (!whole(a, 0, 180) || !whole(b, 0, 180)) {
        SkipHint().Text(L"请输入 0 至 180 的整数秒");
        return;
    }
    Request job;
    job.action = Action::Skip;
    job.at = draftRule_.revision;
    job.proof=skipToken_;
    job.index = static_cast<uint32_t>(a);
    job.command = static_cast<int32_t>(b);
    ApplySkip().IsEnabled(false);
    busy_ = true;
    enqueue(std::move(job));
}

void MainWindow::updateHeart() {
    auto visible = activePlayer() && heart_.token;
    LikeTrack().Visibility(visible && follows_ ? Visibility::Visible : Visibility::Collapsed);
    NowLike().Visibility(visible ? Visibility::Visible : Visibility::Collapsed);
    LikeIcon().UriSource(desk::symbol(heart_.state == 1 ? L"heart-fill" : L"heart"));
    NowLikeIcon().UriSource(desk::symbol(heart_.state == 1 ? L"heart-fill" : L"heart"));
    auto label = box_value(hstring(heart_.state == 1 ? L"取消音频收藏" : L"收藏当前音频"));
    Microsoft::UI::Xaml::Controls::ToolTipService::SetToolTip(LikeTrack(), label);
    Microsoft::UI::Xaml::Controls::ToolTipService::SetToolTip(NowLike(), label);
}
void MainWindow::openSound() {
    if (busy_ || (compact_ && !activePlayer())) return;
    resumeMiniAfterSound_=compact_;
    if (compact_) setCompact(false);
    requestPanel("sound");
}

void MainWindow::setupListeningTools() {
    // Flyouts live in their own popup trees. Let the native sliders, toggles
    // and check boxes see the same palette as the rest of the window.
    auto prepare=[this](auto const& popup,auto const& content) {
        for (auto const& brush : Root().Resources())
            content.Resources().Insert(brush.Key(),brush.Value());
        popup.Opening([weak=get_weak(),panel=content](auto&&,auto&&) {
            if (auto self=weak.get()) {
                const bool dock=(panel==self->RateContent() && self->rateTransport_) ||
                                (panel==self->SkipContent() && self->skipToken_);
                const auto inAlbum=!dock && !self->compact_ && self->AlbumView().Visibility()==Visibility::Visible;
                panel.RequestedTheme(inAlbum ? self->AlbumView().ActualTheme() : self->Root().ActualTheme());
            }
        });
    };
    prepare(SleepOptions(),SleepContent());
    prepare(VolumeOptions(),VolumeContent());
    prepare(RateOptions(),RateContent());
    prepare(SkipOptions(),SkipContent());
    prepare(RepeatOptions(),RepeatContent());
    prepare(NowDirectory(),DirectoryPanel());
    ChooseSound().Click([this](auto&&,auto&&) { openSound(); });
    NowEffects().Click([this](auto&&,auto&&) { openSound(); });
    auto like = [this](auto&&,auto&&) {
        if (busy_ || !heart_.token) return;
        Request job;
        job.action = Action::Like;
        job.proof = heart_.token;
        job.save = heart_.state != 1;
        busy_ = true;
        enqueue(std::move(job));
    };
    LikeTrack().Click(like);
    NowLike().Click(like);
    SkipButton().Click([this](auto&&,auto&&) { if (!busy_) presentRule(rule_,0); });
    NowSkip().Click([this](auto&&,auto&&) { readPlayingSkip(); });
    SkipOptions().Closed([this](auto&&,auto&&) {
        skipToken_=0;
        SkipContext().Text(L"");
    });
    UseIntro().Click([this](auto&&,auto&&) { IntroSeconds().Value(static_cast<double>(sampleIntro_)); });
    UseOutro().Click([this](auto&&,auto&&) { OutroSeconds().Value(static_cast<double>(sampleOutro_)); });
    auto bindSkip=[this](auto const& input,auto const& slider,auto const& minus,auto const& plus,bool intro) {
        input.ValueChanged([this,intro](auto&&,auto&&){
            auto value=(intro?IntroSeconds():OutroSeconds()).Value();
            if (whole(value,0,180)) {
                auto bar=intro?IntroSlider():OutroSlider();
                if (bar.Value()!=value) bar.Value(value);
                (intro?IntroLess():OutroLess()).IsEnabled(value>0);
                (intro?IntroMore():OutroMore()).IsEnabled(value<180);
            }
            guideSkip();
        });
        slider.ValueChanged([this,intro](auto&&,auto&& event){
            auto field=intro?IntroSeconds():OutroSeconds();
            if (field.Value()!=event.NewValue()) field.Value(event.NewValue());
        });
        minus.IsEnabled(false);
        minus.Click([slider](auto&&,auto&&){ slider.Value((std::max)(0.0,slider.Value()-1)); });
        plus.Click([slider](auto&&,auto&&){ slider.Value((std::min)(180.0,slider.Value()+1)); });
    };
    bindSkip(IntroSeconds(),IntroSlider(),IntroLess(),IntroMore(),true);
    bindSkip(OutroSeconds(),OutroSlider(),OutroLess(),OutroMore(),false);
    ClearSkip().Click([this](auto&&,auto&&) { IntroSeconds().Value(0); OutroSeconds().Value(0); });
    ApplySkip().Click([this](auto&&,auto&&) { saveSkip(); });
    PlayerNight().Click([this](auto&&,auto&&) {
        rememberDisplay(2,PlayerNight().IsChecked().Value() ? 1u : 0u);
    });
    SleepOptions().Opening([this](auto&&,auto&&) {
        SleepMinutes().Value(timerOptions_.minutes);
        CountInput().Value(timerOptions_.chapters);
        PlayerNight().IsChecked(timerOptions_.night==1);
        auto unit = queue_.track ? L"集" : L"章";
        auto items = SleepChapters().Items();
        const uint32_t values[]{1,2,3,5,10};
        for (uint32_t i=0;i<std::size(values);++i) {
            auto text = i ? L"听完 " + std::to_wstring(values[i]) + L" " + unit : std::wstring(L"本")+unit+L"结束";
            items.GetAt(i).as<Microsoft::UI::Xaml::Controls::ComboBoxItem>().Content(winrt::box_value(hstring(text)));
        }
        FinishChapter().Content(winrt::box_value(hstring(queue_.track ? L"到时播完本集再停" : L"到时播完本章再停")));
        ApplyChapters().Content(winrt::box_value(hstring(queue_.track ? L"按集定时" : L"按章定时")));
        FinishChapter().IsChecked(sleep_.finish_chapter == 1);
        ApplyCount().Content(winrt::box_value(hstring(queue_.track ? L"自定义集数" : L"自定义章数")));
        settingTimer_ = true;
        auto at = std::find(std::begin(fades),std::end(fades),sleep_.fade_seconds);
        FadeAudio().SelectedIndex(at == std::end(fades) ? 0 : static_cast<int32_t>(at-std::begin(fades)));
        settingTimer_ = false;
        SleepError().Visibility(Visibility::Collapsed);
        showSleep(sleep_);
    });
    FinishChapter().Click([this](auto&&,auto&&) { schedule(5); });
    FadeAudio().SelectionChanged([this](auto&&,auto&&) {
        if (!settingTimer_ && SleepOptions().IsOpen()) schedule(5);
    });
    ApplyCount().Click([this](auto&&,auto&&) {
        auto count = CountInput().Value();
        if (whole(count,1,999)) schedule(2,static_cast<uint32_t>(count));
        else {
            SleepError().Text(L"请输入 1 至 999 的整数");
            SleepError().Visibility(Visibility::Visible);
        }
    });
    After15().Click([this](auto&&,auto&&) { schedule(1, 900); });
    After30().Click([this](auto&&,auto&&) { schedule(1, 1800); });
    After60().Click([this](auto&&,auto&&) { schedule(1, 3600); });
    ApplyMinutes().Click([this](auto&&,auto&&) {
        auto minutes = SleepMinutes().Value();
        if (whole(minutes, 1, 360)) schedule(1, static_cast<uint32_t>(minutes) * 60);
        else {
            SleepError().Text(L"请输入 1 至 360 的整数分钟");
            SleepError().Visibility(Visibility::Visible);
        }
    });
    ApplyChapters().Click([this](auto&&,auto&&) {
        const uint32_t choices[] = {1,2,3,5,10};
        int index = SleepChapters().SelectedIndex();
        if (index >= 0 && index < 5) schedule(2, choices[index]);
    });
    auto extend = [this](auto&&,auto&&) { schedule(sleep_.mode == 2 ? 4 : 3, 300,true); };
    auto cancel = [this](auto&&,auto&&) { schedule(0); };
    ExtendSleep().Click(extend);
    auto ten=[this](auto&&,auto&&) { schedule(3,600,true); };
    auto fifteen=[this](auto&&,auto&&) { schedule(3,900,true); };
    ExtendTen().Click(ten);
    ExtendFifteen().Click(fifteen);
    QuickExtraTen().Click(ten);
    QuickExtraFifteen().Click(fifteen);
    QuickLast().Click([this](auto&&,auto&&) { schedule(1,timerOptions_.minutes*60,true); });
    CancelSleep().Click(cancel);
    Quick15().Click([this](auto&&,auto&&) { schedule(1, 900, true); });
    Quick30().Click([this](auto&&,auto&&) { schedule(1, 1800, true); });
    Quick60().Click([this](auto&&,auto&&) { schedule(1, 3600, true); });
    QuickChapter().Click([this](auto&&,auto&&) { schedule(2, 1, true); });
    QuickExtend().Click(extend);
    QuickCancel().Click(cancel);
}
}
