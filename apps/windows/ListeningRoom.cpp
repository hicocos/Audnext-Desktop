#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include "RoomMotion.h"
#include <winrt/Microsoft.UI.Input.h>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
constexpr int lineCount=7; // five visible, plus one on either side
}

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

// De-emphasize secondary tools after sustained playback. This runs on
// regular status updates. The transport, timer and exit remain untouched.
void MainWindow::restRoom(bool dim,bool immediate) {
    auto& m=*roomMotion_;
    if (dim==m.resting) return;
    m.resting=dim;
    ScalarTransition fade{nullptr};
    if (!immediate && glassMoves() && usesGlass()) {
        fade=ScalarTransition();
        fade.Duration(std::chrono::milliseconds(dim ? 460:120));
    }
    auto apply=[&](auto const& control,double opacity) {
        control.OpacityTransition(fade);
        control.Opacity(dim ? opacity:1.);
    };
    for (auto const& button:{BackToShelf(),SkipButton(),ChooseSound(),LikeTrack(),MoreTools(),Bookmarks()})
        apply(button,0.72);
    apply(RoomArrows(),0.64);
    apply(RoomEdit(),0.64);
    apply(RoomSource(),0.64);
    apply(RoomKey(),0.44);
}

void MainWindow::wakeRoom() {
    if (!room_ || !roomMotion_) return;
    roomMotion_->lastInput=motion::Clock::now();
    restRoom(false);
}

void MainWindow::updateRoomActivity(bool playing) {
    auto& m=*roomMotion_;
    if (!playing || compact_ || !glassMoves() || !usesGlass() || m.held || m.pull.active || m.keyed ||
        roomManual_>=0 || LibraryOverlay().Visibility()==Visibility::Visible || JumpOptions().IsOpen()) {
        wakeRoom();
        return;
    }
    if (m.resting || motion::Clock::now()-m.lastInput < std::chrono::seconds(6)) return;
    BOOL reader{};
    ::SystemParametersInfoW(SPI_GETSCREENREADER,0,&reader,0);
    auto focused=Input::FocusManager::GetFocusedElement(Root().XamlRoot()).try_as<Control>();
    if (reader || (focused && focused.FocusState()==FocusState::Keyboard)) wakeRoom();
    else restRoom(true);
}

void MainWindow::previewIdleRoom() {
    if (!offlineSmoke_ || !room_) ExitProcess(144);
    roomMotion_->lastInput-=std::chrono::seconds(7);
    updateRoomActivity(audio_.state==2);
}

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
    setupRoomScrub();
    setupRoomPull();
    FocusButton().Click([this](auto&&,auto&&){ toggleRoom(); });
    RoomSource().Click([this](auto&&,auto&&) { if (!busy_ && room_ && download_.local) requestPanel("transfers"); });
    RoomEdit().Click([this](auto&&,auto&&){ if (!busy_ && activePlayer() && follows_) exitRoom(true); });
    RoomHeading().Click([this](auto&&,auto&&){ followRoom(); });
    RoomLocate().Click([this](auto&&,auto&&){ followRoom(); });
    RoomJump().Click([this](auto&&,auto&&){ if (room_) shortcut(Windows::System::VirtualKey::J); });
    RoomPrevious().Click([this](auto&&,auto&&){ browseRoom(-1); });
    RoomNext().Click([this](auto&&,auto&&){ browseRoom(1); });
    RoomBody().SizeChanged([this](auto&&,auto&&){ sizeRoom(); });
    RoomBody().PointerWheelChanged([this](auto&&,auto&& args){
        if (room_) wakeRoom();
        if (!room_ || busy_ || roomCount_<2) return;
        auto properties=args.GetCurrentPoint(RoomBody()).Properties();
        if (properties.IsHorizontalMouseWheel()) return;
        args.Handled(true);
        wheelRoom(properties.MouseWheelDelta());
    });
    Root().PreviewKeyDown([this](auto&&,auto&& args) {
        if (room_) wakeRoom();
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
    wakeRoom();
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
    restRoom(false,true);
    room_=roomRequested_=roomEditor_=false;
    resetRoomMotion();
    roomManual_=roomCurrent_=-1;
    roomCount_=roomAnchor_=0;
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
    if (slot>=roomLines_.size() || roomMotion_->pull.active) return;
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
    finishRoomPull(false,false);
    finishRoomScrub(false);
    roomManual_=-1;
    if (roomReading_) audio(Action::Control,6,at);
    else audio(Action::Chapter,0,at);
}

void MainWindow::browseRoom(int steps) {
    if (!room_ || roomCount_<2) return;
    finishRoomPull(true);
    const auto start=roomManual_>=0 ? roomManual_:roomAnchor_;
    const auto index=std::clamp(start+steps,0,roomCount_-1);
    if (index==start) return;
    roomManual_=index;
    renderRoom(true);
}

void MainWindow::followRoom() {
    finishRoomPull(false,false);
    roomManual_=-1;
    renderRoom(true);
}

bool MainWindow::roomSourceMatches() const {
    if (!room_ || !roomMotion_) return false;
    const auto count=static_cast<size_t>(roomCount_);
    if (!roomReading_) return count==album_.chapters.size();
    return captions_ && !captions_->preview && captions_->token==roomMotion_->token &&
        captions_->shift==roomMotion_->shift && captions_->lines.size()==count;
}

void MainWindow::sizeRoom(bool animate) {
    if (!roomSourceMatches()) return;
    const double w=RoomBody().ActualWidth(),h=RoomBody().ActualHeight();
    if (w<1 || h<1) return;
    const bool tight=w<815 || h<401;
    const auto cover=std::round((std::clamp)((std::min)(h-103,w*0.357),80.0,455.0));
    RoomBook().Width((std::max)(cover*0.8, w*0.284));
    RoomFrame().Height(cover);
    RoomFrame().Width(std::round(cover*0.8));
    RoomSourceLabel().Visibility(cover*0.8<126 ? Visibility::Collapsed:Visibility::Visible);
    const auto key=std::clamp(std::round(cover*0.2),32.,48.);
    const auto inset=std::round(key*0.24);
    RoomKey().Width(key);
    RoomKey().Height(key);
    RoomKey().Margin(Thickness{0,0,inset,inset});
    RoomTitle().FontSize(tight?20:24);
    auto& m=*roomMotion_;
    const double width=RoomViewport().ActualWidth(),height=RoomViewport().ActualHeight();
    if (width<1 || height<1) return;
    const auto focus=roomManual_>=0 ? roomManual_:roomAnchor_;
    const auto plan=aud_glass_lines(width,height,style_.percent,roomCount_,focus);
    if (!plan.visible) return;
    const bool glide=animate && glassMoves() && m.focus>=0 && plan.visible==m.plan.visible &&
        plan.stride==m.plan.stride && std::abs(focus-m.emphasis.value)<=5.25 &&
        std::abs(plan.first-m.origin.value)<=5.25;
    const bool preview=roomManual_>=0 || roomCurrent_<0;
    const auto goal=(focus-plan.first)*plan.stride+2;
    const bool geometry=m.width!=width || plan.stride!=m.plan.stride || plan.extra!=m.plan.extra ||
        plan.visible!=m.plan.visible;
    const bool newPlate=m.preview!=preview || m.focus<0;
    if (preview || focus!=m.focus || plan.foot<=0) finishRoomScrub(false);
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
    RoomFoot().Visibility(plan.foot>0 && roomCount_>0 && width>235 ? Visibility::Visible:Visibility::Collapsed);
    const auto margin=width<380 ? 15.:20.;
    RoomFoot().Margin({margin,0,margin,0});
    RoomHint().Visibility(preview ? Visibility::Visible:Visibility::Collapsed);
    RoomMeter().Visibility(preview ? Visibility::Collapsed:Visibility::Visible);
    RoomEditLabel().Visibility(width<343 && roomManual_>=0 ? Visibility::Collapsed:Visibility::Visible);
    if (redraw) {
        if (!usesGlass() || newPlate)
            RoomMarker().Background(desk::color(preview ? 0x233852:0x143D45));
        queueGlass();
    }

    if (roomCount_ && focus>=0 && focus<roomCount_) {
        const auto start=roomReading_ ? captions_->lines[focus].start:album_.chapters[focus].offset;
        const auto end=roomReading_ ? captions_->lines[focus].end:album_.chapters[focus].end;
        const auto first=cueTime(start,end>=3600000);
        if (m.scrubAt<0) RoomStart().Text(first);
        RoomEnd().Text(cueTime(end,end>=3600000));
        if (!preview) configureRoomScrub(start,end);
        RoomHintLabel().Text(L"从 "+first+L" 听");
    }
    m.boundOrigin=-1;
    stepRoom();
}

// Bind the seven buttons around the presented viewport. A four-line
// page gesture can reverse while the intermediate sentences are visible.
void MainWindow::bindRoomLines(int first) {
    auto& m=*roomMotion_;
    if (first==m.boundOrigin) return;
    m.boundOrigin=first;
    const int lower=std::max(0,first-1);
    const int upper=std::min(std::max(1,roomCount_),first+m.plan.visible+1);
    for (auto& row:roomLines_) {
        if (row.index<0 || (row.index>=lower && row.index<upper)) continue;
        ++row.revision;
        row.index=-1;
        row.button.Visibility(Visibility::Collapsed);
    }
    for (int i=lower;i<upper;++i) {
        auto& row=roomLines_[i%lineCount];
        const int64_t at=!roomCount_ ? -1 : roomReading_ ? captions_->lines[i].start:album_.chapters[i].offset;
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
        row.button.Width(m.width);
        row.button.IsTabStop(roomCount_ && i>=m.plan.first && i<m.plan.first+m.plan.visible);
        row.button.TabIndex(i+1);
        row.button.IsHitTestVisible(roomCount_>0);
        row.text.Foreground(desk::color(i==roomCurrent_ ? 0x97EBD7:0xFFFFFF));
    }
}

void MainWindow::roomProgress() {
    auto& m=*roomMotion_;
    if (m.preview || m.plan.foot<=0 || m.held || m.keyed || m.end<=m.start) return;
    m.moving=true;
    const auto value=std::clamp(m.progress.value,0.,1.)*(m.end-m.start);
    RoomScrub().Value(std::min(value,RoomScrub().Maximum()));
    m.moving=false;
}

// The viewport and emphasis move independently. Keep the actual native
// hit targets on the text, including when a scroll reverses mid-flight.
void MainWindow::stepRoom() {
    auto& m=*roomMotion_;
    if (m.focus<0 || !roomSourceMatches()) { m.timer.Stop(); return; }
    if (!m.timer.IsRunning()) m.last={};
    const auto dt=motion::elapsed(m.last);
    const bool animate=glassMoves() && !compact_;
    const bool arrange=m.arrange || m.origin.value!=m.plan.first || m.origin.speed!=0 ||
        m.emphasis.value!=m.focus || m.emphasis.speed!=0;
    bool running=m.progress.step(m.goal,dt,animate,AUD_SPRING_READING);
    if (m.pull.active) {
        m.origin={m.pull.pose.origin,0};
        m.emphasis={m.pull.pose.emphasis,0};
    } else {
        running|=m.origin.step(m.plan.first,dt,animate,AUD_SPRING_READING);
        running|=m.emphasis.step(m.focus,dt,animate,AUD_SPRING_READING);
    }
    if (running && !m.timer.IsRunning()) m.timer.Start();
    if (!running) m.timer.Stop();
    roomProgress();
    if (!arrange) return;
    m.arrange=false;
    bindRoomLines(std::max(0,static_cast<int>(std::round(m.origin.value))));
    const auto y=(m.emphasis.value-m.origin.value)*m.plan.stride+2;
    const auto speed=(m.emphasis.speed-m.origin.speed)*m.plan.stride;
    const auto stretch=static_cast<float>(std::min(4.,std::abs(speed)*0.003));
    const auto h=static_cast<float>(std::max(1.,RoomMarker().Height()));
    // Even with the glass stationary the text can be scrolling through
    // the centre. Keep the destination clock out of its path.
    const auto remaining=std::max(std::abs(m.focus-m.emphasis.value),std::abs(m.plan.first-m.origin.value));
    const auto rim=aud_glass_rim_pose(m.width,m.emphasis.speed,remaining,m.emphasis.value,m.plan.stride);
    const auto open=static_cast<float>(rim.above+rim.below);
    RoomMarker().CenterPoint({static_cast<float>(m.width/2),h/2,0});
    RoomMarker().Scale({1-stretch*0.003f,1+(stretch+open)/h,1});
    RoomMarker().Translation({0,static_cast<float>(y+(rim.below-rim.above)*0.5),0});
    lightRoomRim(rim,h);
    RoomFoot().Translation({0,static_cast<float>(y+h-29),0});
    RoomFoot().Opacity(m.pull.active ? 0.:std::max(0.,1-remaining*7));
    RoomFoot().IsHitTestVisible(!m.preview && remaining<0.1);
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
        const auto available=std::max(1.,m.width-2*pad);
        const bool chosen=row.index==m.focus;
        if (chosen && row.advance*size>2*available && size>16.)
            size=std::max(16.,std::min(size,(height-foot-4)/3.85));
        // Recheck after fitting the height. A 150% Chinese subtitle may
        // otherwise leave just one character and punctuation on line three.
        const auto lines=row.advance*size>2*available ? 2.:1.;
        if (row.advance*size>lines*available && row.advance>0.) {
            const auto fit=(available-2.)/std::ceil(row.advance/lines);
            if (fit>=std::max(14.,size*0.87)) size=std::min(size,fit);
        }
        row.text.MaxLines(chosen ? 3:2);
        row.text.FontSize(size);
        row.text.FontWeight({static_cast<uint16_t>(line.weight>0.5 ? 700:500)});
        row.text.Opacity(row.index==roomCurrent_ ? std::min(1.,line.opacity*1.46):line.opacity);
    }
}

void MainWindow::resetRoomMotion() {
    if (!roomMotion_) return;
    auto& m=*roomMotion_;
    m.timer.Stop();
    finishRoomPull(false,false);
    finishRoomScrub(false);
    m.start=m.end=0;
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
    updateRoomActivity(active && audio_.state==2);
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
    const auto following=text && low<count ? start(low):int64_t{-1};
    const auto elapsed=active && low>0 ?
        aud_glass_cue_fraction(at,start(anchor),end(anchor),following):-1.;
    const int current=elapsed<0 ? -1:anchor;
    auto& m=*roomMotion_;
    const bool same=m.focus>=0 && count==roomCount_ && text==roomReading_ &&
        (!text || (captions_->token==m.token && captions_->shift==m.shift));
    if (!same) {
        finishRoomPull(false,false);
        finishRoomScrub(false);
        for (auto& row:roomLines_) ++row.revision;
    }
    if (!same || roomManual_>=count) {
        roomManual_=-1;
    }
    const auto fraction=current<0 || roomManual_>=0 ? 0.:elapsed;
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
