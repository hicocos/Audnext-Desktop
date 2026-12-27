#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include "GlassMotion.h"
#include <winrt/Microsoft.UI.Input.h>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
constexpr int lineCount=7; // five visible, plus one on either side
hstring cueTime(int64_t ms,bool hours) {
    auto seconds=std::max(int64_t{0},ms)/1000;
    wchar_t label[42]{};
    if (hours) swprintf_s(label,L"%02lld:%02lld:%02lld",seconds/3600,seconds/60%60,seconds%60);
    else swprintf_s(label,L"%02lld:%02lld",seconds/60,seconds%60);
    if (ms>0 && ms%1000!=0) {
        wchar_t fraction[8]{};
        swprintf_s(fraction,L".%03lld",ms%1000);
        return hstring(label)+fraction;
    }
    return hstring(label);
}
}

struct RoomMotion {
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
    motion::Spring origin,emphasis,progress;
    motion::Clock::time_point last{};
    AudGlassLines plan{};
    int focus{-1};
    bool preview{},active{},hasText{},arrange{};
    double width{},goal{};
    std::string token;
    int64_t shift{};
};

void MainWindow::setupRoom() {
    setupCoverMove();
    roomMotion_=std::make_shared<RoomMotion>();
    roomMotion_->timer=Root().DispatcherQueue().CreateTimer();
    roomMotion_->timer.Interval(std::chrono::milliseconds(16));
    roomMotion_->timer.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) self->stepRoom();
    });
    RoomViewport().SizeChanged([this](auto&&,auto&&) {
        if (!room_) return;
        sizeRoom();
        queueGlass();
    });
    RoomProgressRail().SizeChanged([this](auto&&,auto&&){ if (room_) roomProgress(); });
    FocusButton().Click([this](auto&&,auto&&){ toggleRoom(); });
    RoomEdit().Click([this](auto&&,auto&&){ if (!busy_ && activePlayer() && follows_) exitRoom(true); });
    RoomHeading().Click([this](auto&&,auto&&){ followRoom(); });
    RoomLocate().Click([this](auto&&,auto&&){ followRoom(); });
    RoomJump().Click([this](auto&&,auto&&){ if (room_) shortcut(Windows::System::VirtualKey::J); });
    RoomPrevious().Click([this](auto&&,auto&&){ browseRoom(-1); });
    RoomNext().Click([this](auto&&,auto&&){ browseRoom(1); });
    RoomBody().SizeChanged([this](auto&&,auto&&){ sizeRoom(); });
    RoomBody().PointerWheelChanged([this](auto&&,auto&& args){
        if (!room_ || busy_ || roomCount_<2) return;
        auto properties=args.GetCurrentPoint(RoomBody()).Properties();
        if (properties.IsHorizontalMouseWheel()) return;
        args.Handled(true);
        wheel_+=properties.MouseWheelDelta();
        const auto steps=std::clamp(wheel_/WHEEL_DELTA,-3,3);
        wheel_%=WHEEL_DELTA;
        if (steps) browseRoom(-steps);
    });
    Root().PreviewKeyDown([this](auto&&,auto&& args) {
        if (!room_ || compact_ || busy_ || composing_ || LibraryOverlay().Visibility()==Visibility::Visible ||
            ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
        auto source=args.OriginalSource().template try_as<DependencyObject>();
        DependencyObject node=source;
        while (node && node!=RoomBody() && node!=FocusButton() && node!=AlbumView() && node!=Root()) {
            if (node.try_as<Slider>() || node.try_as<TextBox>() || node.try_as<ComboBox>()) return;
            node=Media::VisualTreeHelper::GetParent(node);
        }
        if (!node || node==Root()) return;
        using Key=Windows::System::VirtualKey;
        switch (args.Key()) {
        case Key::Space:
            // A programmatic focus on the exit button must not turn
            // the first space press into an accidental exit.
            if ((source!=FocusButton() && source!=RoomHeading() && source!=AlbumView() && source!=RoomBody()) ||
                (source==FocusButton() && FocusButton().FocusState()==FocusState::Keyboard) ||
                (source==RoomHeading() && RoomHeading().FocusState()==FocusState::Keyboard)) return;
            if (!args.KeyStatus().WasKeyDown) toggleAlbumAudio();
            args.Handled(true);
            return;
        case Key::Up: browseRoom(-1); break;
        case Key::Down: browseRoom(1); break;
        case Key::PageUp: browseRoom(-4); break;
        case Key::PageDown: browseRoom(4); break;
        case Key::Home: browseRoom(-roomCount_); break;
        case Key::End: browseRoom(roomCount_); break;
        case Key::Enter:
            if (roomManual_<0 || (source!=FocusButton() && source!=RoomHeading() &&
                source!=AlbumView() && source!=RoomBody())) return;
            if (!args.KeyStatus().WasKeyDown) chooseRoom(roomManual_);
            break;
        default: return;
        }
        args.Handled(true);
        if (args.Key()!=Key::Enter && roomManual_>=0) RoomHeading().Focus(FocusState::Programmatic);
    });
    for (size_t i=0;i<lineCount;++i) {
        auto& row=roomLines_.emplace_back();
        row.button.Style(desk::style(L"Quiet"));
        row.button.HorizontalAlignment(HorizontalAlignment::Stretch);
        row.button.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        row.button.CornerRadius({17,17,17,17});
        row.button.MinHeight(0);
        row.button.BorderThickness({});
        row.button.Visibility(Visibility::Collapsed);
        row.button.Padding({12,2,12,2});
        row.text.MaxLines(2);
        row.text.TextWrapping(TextWrapping::Wrap);
        row.text.TextTrimming(TextTrimming::CharacterEllipsis);
        row.button.Content(row.text);
        row.button.AddHandler(UIElement::PointerPressedEvent(),box_value(Input::PointerEventHandler(
            [this,i](auto&&,auto&&){ roomLines_[i].pressed=roomLines_[i].revision; })),true);
        row.button.AddHandler(UIElement::PointerCaptureLostEvent(),box_value(Input::PointerEventHandler(
            [this,i](auto&&,auto&&){
                auto pressed=roomLines_[i].pressed;
                Root().DispatcherQueue().TryEnqueue([weak=get_weak(),i,pressed] {
                    if (auto self=weak.get(); self && self->roomLines_[i].pressed==pressed)
                        self->roomLines_[i].pressed=0;
                });
            })),true);
        row.button.Click([weak=get_weak(),i](auto&&,auto&&) { if (auto self=weak.get()) self->hearLine(i); });
        RoomLines().Children().Append(row.button);
    }
}

void MainWindow::toggleRoom() {
    if (busy_ || compact_ || AlbumView().Visibility()!=Visibility::Visible) return;
    if (room_) { exitRoom(roomEditor_); return; }
    if (!playable()) return;
    beginCoverMove();
    roomEditor_=CaptionPanel().Visibility()==Visibility::Visible;
    roomRequested_=roomEditor_;
    room_=true;
    CaptionPanel().Visibility(Visibility::Collapsed);
    AlbumBody().Visibility(Visibility::Collapsed);
    RoomBody().Visibility(Visibility::Visible);
    RoomField().Visibility(Visibility::Visible);
    RoomCover().Source(Artwork().Source());
    RoomFallback().Visibility(album_.artwork.empty() ? Visibility::Visible : Visibility::Collapsed);
    RoomTitle().Text(AlbumTitle().Text());
    RoomCredits().Text(Credits().Text());
    ToolTipService::SetToolTip(RoomTitle(),box_value(RoomTitle().Text()));
    ToolTipService::SetToolTip(RoomCredits(),box_value(RoomCredits().Text()));
    if (!album_.backdrop.empty()) showImage(RoomImage(),album_.backdrop);
    FocusTitle().Text(L"退出专注");
    desk::tip(FocusButton(),L"退出专注 (Esc)");
    FocusButton().Focus(FocusState::Programmatic);
    showTimerOptions(timerOptions_);
    prepareAlbumGlass();
    renderRoom(true);
    showCoverMove();
}

void MainWindow::hideRoom() {
    if (JumpOptions().IsOpen()) JumpOptions().Hide();
    room_=roomRequested_=roomEditor_=false;
    resetRoomMotion();
    roomManual_=roomCurrent_=-1;
    roomCount_=roomAnchor_=wheel_=0;
    roomReading_=false;
    RoomHeadingIcon().UriSource(desk::symbol(L"audio-lines"));
    for (auto const& label:{RoomStart(),RoomEnd(),RoomLabel(),RoomHintLabel()}) label.Text(L"");
    RoomBody().Visibility(Visibility::Collapsed);
    RoomField().Visibility(Visibility::Collapsed);
    RoomCover().Source(nullptr);
    RoomImage().Source(nullptr);
    RoomTitle().Text(L"");
    RoomCredits().Text(L"");
    ToolTipService::SetToolTip(RoomTitle(),nullptr);
    ToolTipService::SetToolTip(RoomCredits(),nullptr);
    for (auto& row : roomLines_) {
        ++row.revision;
        row.time=row.index=-1;
        row.button.Visibility(Visibility::Collapsed);
        row.text.Text(L"");
        ToolTipService::SetToolTip(row.button,nullptr);
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(row.button,L"");
    }
    FocusTitle().Text(L"专注收听");
    desk::tip(FocusButton(),L"专注收听 (Ctrl+I)");
    AlbumBody().Visibility(Visibility::Visible);
    showTimerOptions(timerOptions_);
    prepareAlbumGlass();
}

void MainWindow::exitRoom(bool editor) {
    if (!room_) return;
    beginCoverMove();
    hideRoom();
    if (editor && follows_ && activePlayer()) {
        CaptionPanel().Visibility(Visibility::Visible);
        AlbumDirectory().Visibility(Visibility::Collapsed);
        AlbumHeader().Opacity(0);
        AlbumHeader().IsHitTestVisible(false);
        if (!captions_) loadCaptions(0,-1);
        else filterCaptions();
        CloseCaptions().Focus(FocusState::Programmatic);
    } else {
        closeCaptions();
        FocusButton().Focus(FocusState::Programmatic);
        showCoverMove();
    }
}

void MainWindow::hearLine(size_t slot) {
    if (slot>=roomLines_.size()) return;
    auto& row=roomLines_[slot];
    const auto pressed=row.pressed;
    row.pressed=0;
    if (!pressed || pressed==row.revision) chooseRoom(row.index);
}

void MainWindow::chooseRoom(int index) {
    if (busy_ || loadingCues_ || !room_ || !playable() || index<0 || index>=roomCount_) return;
    int64_t at{};
    if (roomReading_) {
        if (!captions_ || captions_->preview || !follows_ || !activePlayer() ||
            captions_->token!=roomMotion_->token || static_cast<size_t>(index)>=captions_->lines.size()) return;
        at=captions_->lines[index].start;
    } else {
        if (static_cast<size_t>(index)>=album_.chapters.size()) return;
        at=album_.chapters[index].offset;
    }
    roomManual_=-1;
    wheel_=0;
    if (roomReading_) audio(Action::Control,6,at);
    else audio(Action::Chapter,0,at);
}

void MainWindow::browseRoom(int steps) {
    if (!room_ || roomCount_<2) return;
    const auto start=roomManual_>=0 ? roomManual_:roomAnchor_;
    const auto index=std::clamp(start+steps,0,roomCount_-1);
    if (index==start) return;
    roomManual_=index;
    renderRoom(true);
}

void MainWindow::followRoom() {
    roomManual_=-1;
    wheel_=0;
    renderRoom(true);
}

void MainWindow::sizeRoom(bool animate) {
    if (!room_) return;
    const double w=RoomBody().ActualWidth(),h=RoomBody().ActualHeight();
    if (w<1 || h<1) return;
    const bool tight=w<815 || h<401;
    const auto cover=std::round((std::clamp)((std::min)(h-103,w*0.357),80.0,455.0));
    RoomBook().Width((std::max)(cover*0.8, w*0.284));
    RoomFrame().Height(cover);
    RoomFrame().Width(std::round(cover*0.8));
    const auto key=std::clamp(std::round(cover*0.2),32.,48.);
    const auto inset=std::round(key*0.24);
    RoomKey().Width(key);
    RoomKey().Height(key);
    RoomKey().Margin(Thickness{0,0,inset,inset});
    RoomTitle().FontSize(tight?20:24);
    auto& m=*roomMotion_;
    const double width=RoomViewport().ActualWidth(),height=RoomViewport().ActualHeight();
    if (width<1 || height<1 || (roomReading_ && (!captions_ || captions_->token!=m.token))) return;
    const auto focus=roomManual_>=0 ? roomManual_:roomAnchor_;
    const auto plan=aud_glass_lines(width,height,style_.percent,roomCount_,focus);
    if (!plan.visible) return;
    const bool glide=animate && glassMoves() && m.focus>=0 && plan.visible==m.plan.visible &&
        plan.stride==m.plan.stride && std::abs(focus-m.emphasis.value)<=2.1 &&
        std::abs(plan.first-m.origin.value)<=1.2;
    const bool preview=roomManual_>=0 || roomCurrent_<0;
    const auto goal=(focus-plan.first)*plan.stride+2;
    const bool geometry=m.width!=width || plan.stride!=m.plan.stride || plan.extra!=m.plan.extra ||
        plan.visible!=m.plan.visible;
    const bool newPlate=m.preview!=preview || m.focus<0;
    const bool redraw=geometry || roomMarkerGoal_!=goal || newPlate;
    m.arrange=true;
    m.width=width;
    m.plan=plan;
    m.focus=focus;
    m.preview=preview;
    roomMarkerGoal_=goal;
    if (!glide) {
        m.origin={static_cast<double>(plan.first),0};
        m.emphasis={static_cast<double>(focus),0};
    }
    if (geometry) {
        const auto length=plan.visible*plan.stride+plan.extra;
        RoomClip().Height(length);
        Media::RectangleGeometry clip;
        clip.Rect({0,0,static_cast<float>(width),static_cast<float>(length)});
        RoomClip().Clip(clip);
        RoomMarker().Height(std::max(1.,plan.stride+plan.extra-4));
    }
    RoomMarker().Visibility(roomCount_>0 ? Visibility::Visible:Visibility::Collapsed);
    RoomFoot().Visibility(plan.foot>0 ? Visibility::Visible:Visibility::Collapsed);
    RoomHint().Visibility(preview ? Visibility::Visible:Visibility::Collapsed);
    RoomMeter().Visibility(preview ? Visibility::Collapsed:Visibility::Visible);
    RoomEditLabel().Visibility(width<343 && roomManual_>=0 ? Visibility::Collapsed:Visibility::Visible);
    if (redraw) {
        if (!usesGlass() || newPlate)
            RoomMarker().Background(desk::color(preview ? 0x233852:0x143D45));
        queueGlass();
    }

    const int lower=std::max(0,plan.first-1);
    const int upper=std::min(std::max(1,roomCount_),plan.first+plan.visible+1);
    for (auto& row:roomLines_) {
        if (row.index<0 || (row.index>=lower && row.index<upper)) continue;
        ++row.revision;
        row.index=-1;
        row.button.Visibility(Visibility::Collapsed);
    }
    for (int i=lower;i<upper;++i) {
        auto& row=roomLines_[i%lineCount];
        const int64_t at=!roomCount_ ? -1 : roomReading_ ? captions_->lines[i].start:album_.chapters[i].offset;
        const int64_t end=!roomCount_ ? -1 : roomReading_ ? captions_->lines[i].end:album_.chapters[i].end;
        const auto title=!roomCount_ ? AlbumTitle().Text() :
            winrt::to_hstring(roomReading_ ? captions_->lines[i].text:album_.chapters[i].name);
        if (row.index!=i || row.time!=at || row.text.Text()!=title) {
            ++row.revision;
            row.index=i;
            row.time=at;
            row.text.Text(title);
            // Measure once when the slot is rebound, including mixed scripts.
            row.text.FontSize(20);
            row.text.Measure({100000.f,1000.f});
            row.advance=row.text.DesiredSize().Width/20.;
            desk::tip(row.button,roomCount_ ? L"从 "+cueTime(at,true)+L" 听 · "+title:title);
        }
        row.button.Width(width);
        row.button.IsTabStop(roomCount_ && i>=plan.first && i<plan.first+plan.visible);
        row.button.TabIndex(i+1);
        row.button.IsHitTestVisible(roomCount_>0);
        row.text.Foreground(desk::color(i==roomCurrent_ ? 0x97EBD7:0xFFFFFF));
        if (roomCount_ && i==focus) {
            const auto first=cueTime(at,end>=3600000);
            RoomStart().Text(first);
            RoomEnd().Text(cueTime(end,end>=3600000));
            RoomHintLabel().Text(L"从 "+first+L" 听");
        }
    }
    stepRoom();
}

void MainWindow::roomProgress() {
    const auto& m=*roomMotion_;
    if (m.preview || m.plan.foot<=0) return;
    const auto x=RoomProgressRail().ActualWidth()*std::clamp(m.progress.value,0.,1.);
    RoomProgress().Width(x);
    RoomBead().Translation({static_cast<float>(x),0,0});
}

// The viewport and emphasis move independently. Keep the actual native
// hit targets on the text, including when a scroll reverses mid-flight.
void MainWindow::stepRoom() {
    auto& m=*roomMotion_;
    if (!room_ || m.focus<0) { m.timer.Stop(); return; }
    if (!m.timer.IsRunning()) m.last={};
    const auto dt=motion::elapsed(m.last);
    const bool animate=glassMoves() && !compact_;
    const bool arrange=m.arrange || m.origin.value!=m.plan.first || m.origin.speed!=0 ||
        m.emphasis.value!=m.focus || m.emphasis.speed!=0;
    bool running=m.origin.step(m.plan.first,dt,animate,AUD_SPRING_READING);
    running|=m.emphasis.step(m.focus,dt,animate,AUD_SPRING_READING);
    running|=m.progress.step(m.goal,dt,animate,AUD_SPRING_READING);
    if (running && !m.timer.IsRunning()) m.timer.Start();
    if (!running) m.timer.Stop();
    roomProgress();
    if (!arrange) return;
    m.arrange=false;
    const auto y=(m.emphasis.value-m.origin.value)*m.plan.stride+2;
    const auto speed=(m.emphasis.speed-m.origin.speed)*m.plan.stride;
    const auto stretch=static_cast<float>(std::min(4.,std::abs(speed)*0.003));
    const auto h=static_cast<float>(std::max(1.,RoomMarker().Height()));
    RoomMarker().CenterPoint({static_cast<float>(m.width/2),h/2,0});
    RoomMarker().Scale({1-stretch*0.003f,1+stretch/h,1});
    RoomMarker().Translation({0,static_cast<float>(y),0});
    // Even with the glass stationary the text can be scrolling through
    // the centre. Keep the destination clock out of its path.
    const auto remaining=std::max(std::abs(m.focus-m.emphasis.value),std::abs(m.plan.first-m.origin.value));
    RoomFoot().Opacity(std::max(0.,1-remaining*7));
    const auto pad=m.width<380 ? 15.:20.;
    for (auto const& row:roomLines_) {
        if (row.index<0) continue;
        const auto line=aud_glass_line(m.plan,row.index,m.origin.value,m.emphasis.value);
        const bool visible=line.opacity>=0.01;
        row.button.Visibility(visible ? Visibility::Visible:Visibility::Collapsed);
        if (!visible) continue;
        const auto foot=m.plan.foot*line.weight;
        const auto height=std::max(1.,line.height-2.);
        Canvas::SetTop(row.button,line.top+1);
        row.button.Height(height);
        row.button.Padding({pad,2,pad,2+foot});
        auto size=m.plan.body+(m.plan.headline-m.plan.body)*line.weight;
        const auto available=m.width-2*pad;
        const auto preferred=row.advance*size;
        if (row.index==m.focus && preferred>available && preferred<available*1.15)
            size=std::floor((available-2.)/row.advance);
        const bool longLine=row.index==m.focus && preferred>2*available;
        if (longLine && size>16.) size=std::max(16.,std::min(size,(height-foot-4)/3.85));
        row.text.MaxLines(longLine ? 3:2);
        row.text.FontSize(size);
        row.text.FontWeight({static_cast<uint16_t>(line.weight>0.5 ? 700:500)});
        row.text.Opacity(row.index==roomCurrent_ ? std::max(0.83,line.opacity):line.opacity);
    }
}

void MainWindow::resetRoomMotion() {
    if (!roomMotion_) return;
    auto& m=*roomMotion_;
    m.timer.Stop();
    m.focus=-1;
    m.width=m.goal=0;
    m.origin=m.emphasis=m.progress={};
    m.active=m.hasText=m.preview=false;
    m.token.clear();
    m.shift=0;
    m.plan={};
    roomMarkerGoal_=0;
    RoomMarker().Visibility(Visibility::Collapsed);
    RoomMarker().Background(desk::color(0x143D45));
}

void MainWindow::renderRoom(bool force) {
    if (!room_) return;
    const bool active=follows_ && activePlayer();
    RoomEdit().IsEnabled(active);
    if (active && !roomRequested_ && !album_.key.empty() && !busy_) {
        roomRequested_=true;
        loadCaptions(0,-1);
    }
    const bool hasText=active && captions_ && !captions_->preview && !captions_->lines.empty();
    const bool text=hasText && roomText_;
    const int count=static_cast<int>(text ? captions_->lines.size():album_.chapters.size());
    const auto start=[&](int i){ return text ? captions_->lines[i].start:album_.chapters[i].offset; };
    const auto end=[&](int i){ return text ? captions_->lines[i].end:album_.chapters[i].end; };
    // The end of a book has no active line. Leave the last chapter in
    // view without making its progress look like a new play at time zero.
    const auto at=active ? std::min(audio_.position,std::max(int64_t{0},transportEnd()-1)) :
        follows_ && audio_.state==4 ? audio_.position:int64_t{0};
    int low=0,high=count;
    while (low<high) {
        const auto i=low+(high-low)/2;
        if (start(i)<=at) low=i+1;
        else high=i;
    }
    const int anchor=std::max(0,low-1);
    const int current=!active || low==0 || at>=end(anchor) ? -1:anchor;
    auto& m=*roomMotion_;
    const bool same=m.focus>=0 && count==roomCount_ && text==roomReading_ &&
        (!text || (captions_->token==m.token && captions_->shift==m.shift));
    if (!same) for (auto& row:roomLines_) ++row.revision;
    if (!same || roomManual_>=count) {
        roomManual_=-1;
        wheel_=0;
    }
    const auto fraction=current<0 || roomManual_>=0 ? 0.:std::clamp(
        static_cast<double>(at-start(current))/std::max(int64_t{1},end(current)-start(current)),0.,1.);
    const bool glide=same && current==roomCurrent_ && audio_.state==2 &&
        fraction>=m.goal && fraction-m.goal<0.32 && glassMoves();
    const bool moved=m.goal!=fraction || (!glide && m.progress.value!=fraction);
    m.goal=fraction;
    if (!glide) m.progress={fraction,0};
    if (!force && same && current==roomCurrent_ && anchor==roomAnchor_ && hasText==m.hasText && m.active==active &&
        m.focus==(roomManual_>=0 ? roomManual_:anchor) && m.preview==(roomManual_>=0 || current<0)) {
        if (moved) {
            if (glide) stepRoom();
            else roomProgress();
        }
        return;
    }
    const bool hadTabs=m.hasText;
    const bool switched=m.focus>=0 && roomReading_!=text;
    m.active=active;
    m.hasText=hasText;
    m.token=text ? captions_->token:std::string{};
    m.shift=text ? captions_->shift:0;
    roomReading_=text;
    roomCurrent_=current;
    roomAnchor_=anchor;
    roomCount_=count;
    const int focus=roomManual_>=0 ? roomManual_:anchor;
    const std::wstring source=roomManual_>=0 ? L"浏览   ":hasText ? L"":L"章节   ";
    RoomLabel().Text(count ? hstring(source+std::to_wstring(focus+1)+L" / "+std::to_wstring(count)):hstring(L"专注收听"));
    RoomHeadingIcon().UriSource(desk::symbol(roomManual_>=0 ? L"clock":L"audio-lines"));
    RoomTabs().Visibility(hasText ? Visibility::Visible:Visibility::Collapsed);
    selectTab(4,text ? 0:1,switched && hadTabs);
    RoomEditLabel().Text(hasText || (captions_ && captions_->preview) ? L"管理字幕":L"导入字幕");
    desk::tip(RoomEdit(),RoomEditLabel().Text());
    RoomLocate().Visibility(roomManual_>=0 ? Visibility::Visible:Visibility::Collapsed);
    RoomPrevious().Visibility(count>1 ? Visibility::Visible:Visibility::Collapsed);
    RoomNext().Visibility(count>1 ? Visibility::Visible:Visibility::Collapsed);
    RoomPrevious().IsEnabled(focus>0);
    RoomNext().IsEnabled(focus+1<count);
    desk::tip(RoomPrevious(),text ? L"浏览上一句 (↑)":L"浏览上一章 (↑)");
    desk::tip(RoomNext(),text ? L"浏览下一句 (↓)":L"浏览下一章 (↓)");
    sizeRoom(same);
    if (switched && glassMoves()) {
        RoomLines().TranslationTransition(nullptr);
        RoomLines().OpacityTransition(nullptr);
        RoomLines().Translation({text ? -20.f:20.f,0,0});
        RoomLines().Opacity(0.34);
        ScalarTransition fade;
        fade.Duration(std::chrono::milliseconds(190));
        Vector3Transition slide;
        slide.Duration(std::chrono::milliseconds(280));
        RoomLines().OpacityTransition(fade);
        RoomLines().TranslationTransition(slide);
        RoomLines().Translation({0,0,0});
        RoomLines().Opacity(1);
    }
    queueGlass();
}
}
