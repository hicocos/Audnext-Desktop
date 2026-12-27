#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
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
    settingTimer_=true;
    PlayerNight().IsOn(options.night==1);
    settingTimer_=false;
}

void MainWindow::showSleep(AudSleep s) {
    sleep_ = s;
    auto label = sleepLabel();
    SleepLabel().Text(label.empty() ? hstring(L"定时关闭") : label);
    auto hint = hstring(L"按实际时间倒计时，暂停时也计时。");
    if (s.mode == 1) hint = L"剩余 " + label + (s.finish_chapter ? (queue_.track ? L" · 到时播完本集":L" · 到时播完本章") : L"");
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
    AfterCurrent().Content(box_value(hstring(queue_.track ? L"本集结束" : L"本章结束")));
    ExtendSleep().Content(winrt::box_value(s.mode==1 ? hstring(L"+5 分") : extra));
    const auto extended=s.mode==1 ? Visibility::Visible : Visibility::Collapsed;
    ExtendTen().Visibility(extended);
    ExtendFifteen().Visibility(extended);
    ExtendSleep().IsEnabled(canExtend);
    CancelSleep().IsEnabled(s.mode == 1 || s.mode == 2);
}

void MainWindow::schedule(int32_t mode, uint32_t value, bool quick) {
    if (busy_ || !activePlayer()) return;
    Request job;
    job.action = Action::SleepTimer;
    job.command = mode;
    job.index = value;
    job.save = quick ? sleep_.finish_chapter == 1 : FinishChapter().IsOn();
    int index = FadeAudio().SelectedIndex();
    job.at = (quick || index < 0 || static_cast<size_t>(index) >= std::size(fades)) ? sleep_.fade_seconds : fades[index];
    busy_ = true;
    enqueue(std::move(job));
}

// Use the same state for the controls on the album, shelf and mini player.
// SkipButton on the album has its own value for the browsed book.
void MainWindow::styleListening() {
    const bool glass=usesGlass();
    const auto off=desk::style(glass ? L"GlassChoice":L"SoftAction");
    const auto on=desk::style(glass ? L"GlassActiveTool":L"PanelSelected");
    auto speed=[](AudRate rate) { return rate.token && (rate.percent!=100 || rate.independent); };
    PlaybackSpeed().Style(speed(selectionRate_) ? on:off);
    NowSpeed().Style(speed(transportRate_) ? on:off);
    NowSkip().Style(toolIndicators_.intro || toolIndicators_.outro ? on:off);
    const bool sound=toolIndicators_.fast || !toolIndicators_.effect.empty();
    ChooseSound().Style(sound ? on:off);
    NowEffects().Style(sound ? on:off);
}

void MainWindow::showListening(ListeningTools const& state) {
    toolIndicators_=state;
    const auto label=state.effect.empty() ? hstring(L"原声"):winrt::to_hstring(state.effect);
    const auto sound=hstring(L"音效 · ")+label+(state.fast ? L" · 快节奏":L"");
    desk::tip(ChooseSound(),sound);
    desk::tip(NowEffects(),sound);
    const auto skip=state.intro || state.outro ?
        hstring(L"片头 "+std::to_wstring(state.intro)+L" 秒 · 片尾 "+std::to_wstring(state.outro)+L" 秒"):
        hstring(L"片头片尾 · 未设置");
    desk::tip(NowSkip(),hstring(L"正在收听 · ")+skip);
    styleListening();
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
    samplePosition_=-1;
    sampleEpisode_=false;
    const auto& chapters=skipToken_ ? playing_.chapters:album_.chapters;
    if (activePlayer() && (skipToken_ || (follows_ && playing_.key==album_.key))) {
        auto at=std::clamp(audio_.position,transportStart(),std::max(transportStart(),transportEnd()-1));
        if (queue_.track && repeat_.upper>repeat_.lower) {
            // Selected audio files are complete episodes, even if a book
            // chapter crosses a file boundary.
            sampleEpisode_=true;
            sampleDuration_=repeat_.upper-repeat_.lower;
            samplePosition_=at-repeat_.lower;
        } else {
            auto next=std::upper_bound(chapters.begin(),chapters.end(),at,
                [](int64_t pos,Chapter const& chapter){ return pos<chapter.offset; });
            if (next!=chapters.begin() && at<(next-1)->end) {
                const auto& chapter=*(next-1);
                sampleDuration_=chapter.end-chapter.offset;
                samplePosition_=at-chapter.offset;
            }
        }
    }
    if (samplePosition_>=0) {
        sampleIntro_=samplePosition_/1000;
        sampleOutro_=(sampleDuration_-samplePosition_+999)/1000;
        SkipSample().Text(L"打开时 "+clockLabel(sampleIntro_)+L" / "+clockLabel(sampleDuration_/1000));
    } else if (!chapters.empty()) {
        sampleDuration_=chapters.front().end-chapters.front().offset;
        SkipSample().Text(L"原长 "+clockLabel(sampleDuration_/1000));
    }
    IntroTitle().Text(sampleEpisode_ ? L"每集片头":L"每章片头");
    OutroTitle().Text(sampleEpisode_ ? L"每集片尾":L"每章片尾");
    SkipPreview().Visibility(sampleDuration_>0 ? Visibility::Visible : Visibility::Collapsed);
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
    const auto a=IntroSeconds().Value(), b=OutroSeconds().Value();
    const bool valid=whole(a,0,180) && whole(b,0,180);
    const hstring unit(sampleEpisode_ ? L"本集":samplePosition_>=0 ? L"本章":L"首章");
    auto span=valid ? aud_skip_window(sampleDuration_,static_cast<uint32_t>(a),static_cast<uint32_t>(b)) :
                      AudSkipWindow{0,0,-1};
    if (sampleDuration_>0) {
        const auto width=SkipContent().Width()-SkipContent().Padding().Left-SkipContent().Padding().Right;
        SkipRegion().Visibility(span.state<0 ? Visibility::Collapsed:Visibility::Visible);
        SkipPin().Visibility(span.state>=0 && samplePosition_>=0 ? Visibility::Visible:Visibility::Collapsed);
        if (span.state<0) SkipLength().Text(L"等待输入");
        else {
            const auto amount=span.end-span.start;
            SkipLength().Text(unit+L"可听 "+(amount<1000 ? hstring(L"不足 1 秒"):clockLabel(amount/1000)));
            // The two ends move together. Keep the numerical values and the
            // opening-position pin exact while the coloured range settles.
            auto region=SkipRegion();
            if (glassMoves() && SkipOptions().IsOpen() && region.IsLoaded()) {
                if (!region.TranslationTransition()) {
                    Microsoft::UI::Xaml::Vector3Transition move;
                    move.Duration(std::chrono::milliseconds(145));
                    region.TranslationTransition(move);
                    Microsoft::UI::Xaml::Vector3Transition resize;
                    resize.Duration(std::chrono::milliseconds(145));
                    region.ScaleTransition(resize);
                }
            } else {
                region.TranslationTransition(nullptr);
                region.ScaleTransition(nullptr);
            }
            region.Scale({static_cast<float>(static_cast<double>(amount)/sampleDuration_),1,1});
            region.Translation({static_cast<float>(width*span.start/sampleDuration_),0,0});
            if (samplePosition_>=0) {
                const auto x=std::clamp(width*samplePosition_/sampleDuration_-2.5,0.,width-5);
                SkipPin().Margin({x,0,0,0});
            }
        }
    }
    if (!valid) SkipGuide().Text(L"请输入 0 至 180 的整数秒。");
    else if (span.state==2) SkipGuide().Text(L"片头片尾合计不短于"+unit+L"，将完整播放。");
    else if (span.state==1) SkipGuide().Text(unit+L"播放 "+clockLabel(span.start/1000)+L" – "+
        clockLabel(span.end/1000)+L"。0 秒表示关闭。");
    else SkipGuide().Text(L"每项可设 0–180 秒，0 为关闭。过短的章节会完整播放。");
    const bool warning=!valid || span.state==2;
    SkipGuide().Visibility(warning ? Visibility::Collapsed:Visibility::Visible);
    SkipWarning().Text(warning ? SkipGuide().Text():hstring{});
    SkipWarning().Visibility(warning ? Visibility::Visible:Visibility::Collapsed);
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
void MainWindow::setupListeningTools() {
    // Flyouts live in their own popup trees. Let the native sliders, toggles
    // and check boxes see the same palette as the rest of the window.
    auto prepare=[this](auto const& popup,auto const& content) {
        for (auto const& brush : Root().Resources())
            content.Resources().Insert(brush.Key(),brush.Value());
        popup.Opening([weak=get_weak(),panel=content](auto&&,auto&&) {
            if (auto self=weak.get()) {
                const bool dock=(panel==self->RateContent() && self->rateTransport_) ||
                                (panel==self->SkipContent() && self->skipToken_) ||
                                (panel==self->SoundContent() && self->sound_.dock);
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
    prepare(SoundOptions(),SoundContent());
    setupSound();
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
        SkipRegion().TranslationTransition(nullptr);
        SkipRegion().ScaleTransition(nullptr);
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
    NowTimer().Click([this](auto&&,auto&&) {
        if (!busy_ && activePlayer()) SleepOptions().ShowAt(NowTimer());
    });
    PlayerNight().Toggled([this](auto&&,auto&&) {
        if (!settingTimer_ && SleepOptions().IsOpen()) rememberDisplay(2,PlayerNight().IsOn() ? 1u : 0u);
    });
    SleepOptions().Opening([this](auto&&,auto&&) {
        SleepMinutes().Value(timerOptions_.minutes);
        CountInput().Value(timerOptions_.chapters);
        settingTimer_=true;
        PlayerNight().IsOn(timerOptions_.night==1);
        auto unit = queue_.track ? L"集" : L"章";
        auto items = SleepChapters().Items();
        const uint32_t values[]{1,2,3,5,10};
        for (uint32_t i=0;i<std::size(values);++i) {
            auto text = i ? L"听完 " + std::to_wstring(values[i]) + L" " + unit : std::wstring(L"本")+unit+L"结束";
            items.GetAt(i).as<Microsoft::UI::Xaml::Controls::ComboBoxItem>().Content(winrt::box_value(hstring(text)));
        }
        FinishLabel().Text(queue_.track ? L"到时播完本集再停" : L"到时播完本章再停");
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(FinishChapter(),FinishLabel().Text());
        ApplyChapters().Content(winrt::box_value(hstring(queue_.track ? L"按集定时" : L"按章定时")));
        FinishChapter().IsOn(sleep_.finish_chapter == 1);
        ApplyCount().Content(winrt::box_value(hstring(queue_.track ? L"自定义集数" : L"自定义章数")));
        auto at = std::find(std::begin(fades),std::end(fades),sleep_.fade_seconds);
        FadeAudio().SelectedIndex(at == std::end(fades) ? 0 : static_cast<int32_t>(at-std::begin(fades)));
        settingTimer_ = false;
        SleepError().Visibility(Visibility::Collapsed);
        showSleep(sleep_);
    });
    FinishChapter().Toggled([this](auto&&,auto&&) {
        if (!settingTimer_ && SleepOptions().IsOpen()) schedule(5);
    });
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
    AfterCurrent().Click([this](auto&&,auto&&) { schedule(2,1); });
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
    CancelSleep().Click(cancel);
}
}
