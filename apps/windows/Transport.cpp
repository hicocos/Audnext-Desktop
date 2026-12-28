#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <cmath>
#include <winrt/Microsoft.UI.Input.h>
#include <winrt/Windows.UI.Core.h>
#include <microsoft.ui.xaml.window.h>
#include <SystemMediaTransportControlsInterop.h>
#include <winrt/Microsoft.UI.Xaml.Automation.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace Microsoft::UI::Windowing;

namespace {
std::wstring displayTime(int64_t ms) {
    auto s = (std::max)(int64_t{0}, ms) / 1000;
    auto part = [](int64_t v) { return (v < 10 ? L"0" : L"") + std::to_wstring(v); };
    return part(s / 3600) + L":" + part(s / 60 % 60) + L":" + part(s % 60);
}
std::wstring miniTime(int64_t at,int64_t total) {
    const auto elapsed=displayTime(at);
    if (total<3600000) return elapsed.substr(3)+L" / "+displayTime(total).substr(3);
    const auto percent=static_cast<int>(100.*static_cast<double>(at)/static_cast<double>(total));
    return elapsed+L" · "+std::to_wstring(std::clamp(percent,0,100))+L"%";
}
constexpr auto clockTip=L"切换全书、本章和预计剩余时间。本章模式只在章内拖动，条纹表示自动跳过的部分。";
}

bool MainWindow::activePlayer() const {
    return audio_.state >= 1 && audio_.state <= 3;
}

void MainWindow::setupShortcuts() {
    using Key = Windows::System::VirtualKey;
    using Mod = Windows::System::VirtualKeyModifiers;
    Microsoft::UI::Xaml::Input::KeyboardAccelerator mark;
    mark.Key(Key::B);
    mark.Modifiers(Mod::Control | Mod::Menu);
    mark.Invoked([weak=get_weak()](auto&&,auto&& args) {
        if (auto self=weak.get(); self && self->addInstant()) args.Handled(true);
    });
    Root().KeyboardAccelerators().Append(mark);
    AddInstant().Click([this](auto&&,auto&&) { addInstant(); });
    NowMark().Click([this](auto&&,auto&&) { addInstant(); });
    for (const auto key:{Key::Number1,Key::Number2,Key::Number3,Key::Number4}) {
        Input::KeyboardAccelerator scope;
        scope.Key(key);
        scope.Modifiers(Mod::Control);
        scope.Invoked([weak=get_weak(),key](auto&&,auto&& args) {
            auto self=weak.get();
            if (!self || self->busy_ || self->compact_ || self->demo_ || self->composing_ ||
                self->BrowserView().Visibility()!=Visibility::Visible || self->contributor_ ||
                self->LibraryOverlay().Visibility()==Visibility::Visible ||
                winrt::to_string(self->SearchBox().Text()).find("://")!=std::string::npos) return;
            constexpr uint32_t modes[]{0,256,512,3};
            const auto mode=modes[static_cast<int>(key)-static_cast<int>(Key::Number1)];
            if (self->offline_ && mode!=3) return;
            self->hideHistory();
            if (self->currentSection()!=(mode==3 ? AUD_DOWNLOADS:AUD_CATALOG) ||
                (mode!=3 && mode!=self->searchMode_)) self->changeSearch(mode,self->SearchBox().Text(),false);
            self->SearchBox().Focus(FocusState::Keyboard);
            self->SearchBox().SelectAll();
            self->refreshFinder(true);
            args.Handled(true);
        });
        Root().KeyboardAccelerators().Append(scope);
    }
    Input::KeyboardAccelerator back;
    back.Key(Key::Left);
    back.Modifiers(Mod::Menu);
    back.Invoked([weak=get_weak()](auto&&,auto&& args) {
        if (auto self=weak.get(); self && !self->busy_ && !self->compact_ &&
            self->LibraryOverlay().Visibility()!=Visibility::Visible && self->LoginView().Visibility()!=Visibility::Visible) {
            if (self->room_) self->exitRoom(self->roomEditor_);
            else if (self->CaptionPanel().Visibility()==Visibility::Visible) self->closeCaptions();
            else if (self->AlbumView().Visibility()==Visibility::Visible && self->readingNotes_) self->albumPage(false);
            else if (self->AlbumView().Visibility()==Visibility::Visible) self->leaveAlbum();
            else if (!self->leaveSearchLayer()) return;
            args.Handled(true);
        }
    });
    Root().KeyboardAccelerators().Append(back);
    Root().KeyDown([this](auto&&,auto&& args) {
        if (args.Key()!=Key::Space || args.KeyStatus().WasKeyDown || busy_ || demo_ ||
            LibraryOverlay().Visibility()==Visibility::Visible || LoginView().Visibility()==Visibility::Visible ||
            ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
        DependencyObject node=args.OriginalSource().template try_as<DependencyObject>();
        while (node && node!=Root()) {
            if (node.try_as<TextBox>() || node.try_as<PasswordBox>() || node.try_as<ComboBox>() ||
                node.try_as<Slider>() || node.try_as<NumberBox>() || node.try_as<Primitives::ButtonBase>()) return;
            node=Microsoft::UI::Xaml::Media::VisualTreeHelper::GetParent(node);
        }
        if (node && shortcut(Key::P)) args.Handled(true);
    });
    ShelfMaterial().Click([this](auto&&,auto&&) { shortcut(static_cast<Key>(VK_OEM_COMMA)); });
    for (Key key : {static_cast<Key>(VK_OEM_COMMA),Key::Escape,Key::F1,Key::F,Key::K,Key::J,Key::L,Key::B,Key::P,Key::I,Key::V,Key::R,Key::M,Key::C,
                    Key::Left,Key::Right,Key::Up,Key::Down,Key::Number1,Key::Number2,
                    Key::Number0,Key::S,Key::E,Key::T}) {
        Microsoft::UI::Xaml::Input::KeyboardAccelerator binding;
        binding.Key(key);
        auto simple = key==static_cast<Key>(VK_OEM_COMMA) || key==Key::F || key==Key::K || key==Key::J || key==Key::L || key==Key::B || key==Key::P || key==Key::I;
        if (key!=Key::F1 && key!=Key::Escape) binding.Modifiers(simple ? Mod::Control : (Mod::Control | Mod::Menu));
        binding.Invoked([weak=get_weak(), key](auto&&,auto&& args){
            if (auto self = weak.get(); self && self->shortcut(key)) args.Handled(true);
        });
        Root().KeyboardAccelerators().Append(binding);
    }
}

bool MainWindow::addInstant() {
    if (busy_ || demo_ || !activePlayer() || playing_.key.empty() ||
        LibraryOverlay().Visibility()==Visibility::Visible) return false;
    requestPanel("instant.add",playing_.key,{},audio_.position);
    return true;
}

bool MainWindow::shortcut(Windows::System::VirtualKey key) {
    using Key = Windows::System::VirtualKey;
    if (UpdateOverlay().Visibility()==Visibility::Visible) {
        if (key==Key::Escape) hideUpdates(false);
        return true;
    }
    if (key==Key::Escape && room_ && (finishRoomScrub(false) || finishRoomPull(false))) return true;
    if (key==Key::Escape && JumpOptions().IsOpen()) { JumpOptions().Hide(); return true; }
    if (key==Key::Escape && turn_.held) { finishTurn(false,true); return true; }
    if (key==Key::Escape && fine_.held) { finishFine(false); return true; }
    const bool nudging=key==Key::Number1 || key==Key::Number2;
    if ((busy_ && !(nudging && rateWriting_)) || composing_) return false;
    if (key==Key::F && transferSearch_ && TransferSearchWell().Visibility()==Visibility::Visible) {
        TransferQuery().Focus(FocusState::Keyboard); TransferQuery().SelectAll(); return true;
    }
    if (key==Key::K && ToolSearchWell().Visibility()==Visibility::Visible) {
        ToolFilter().Focus(FocusState::Keyboard); ToolFilter().SelectAll(); return true;
    }
    if (LibraryOverlay().Visibility()==Visibility::Visible) return false;
    const bool login = LoginView().Visibility()==Visibility::Visible;
    if (key==static_cast<Key>(VK_OEM_COMMA)) {
        if (login || demo_) MaterialMenu().as<Primitives::FlyoutBase>().ShowAt(login ? MaterialButton():ShelfMaterial());
        else openSettings("appearance");
        return true;
    }
    if (key==Key::F1 && !compact_) {
        requestPanel(login || demo_ ? "about.start" : "about.help");
        return true;
    }
    if (login) return false;
    if (NowDirectory().IsOpen()) {
        if (key==Key::Escape || key==Key::L) { NowDirectory().Hide(); return true; }
        if (key==Key::F) { DirectorySearch().Focus(FocusState::Keyboard); DirectorySearch().SelectAll(); return true; }
    }
    const bool album = !compact_ && AlbumView().Visibility()==Visibility::Visible;
    if (MiniTools().IsOpen()) {
        dismissMiniTools();
        if (key==Key::Escape) return true;
    }
    switch (key) {
    case Key::C:
        if (!compact_) return false;
        toggleMiniLine();
        return true;
    case Key::I:
        if (!album) return false;
        toggleRoom();
        return true;
    case Key::Escape:
        if (!compact_ && !album && leaveSearchLayer()) return true;
        if (!album) return false;
        if (room_) exitRoom(roomEditor_);
        else if (CaptionPanel().Visibility()==Visibility::Visible) closeCaptions();
        else if (readingNotes_) albumPage(false);
        else if (!ChapterQuery().Text().empty()) ChapterQuery().Text(L"");
        else leaveAlbum();
        return true;
    case Key::F:
        if (compact_) return false;
        if (room_) exitRoom(roomReading_ || roomEditor_);
        if (CaptionPanel().Visibility() == Visibility::Visible) { CaptionSearch().Focus(FocusState::Keyboard); CaptionSearch().SelectAll(); }
        else if (album) { if (readingNotes_) albumPage(false); ChapterQuery().Focus(FocusState::Keyboard); ChapterQuery().SelectAll(); }
        else { SearchBox().Focus(FocusState::Keyboard); SearchBox().SelectAll(); showHistory(false); }
        return true;
    case Key::K:
        if (demo_) return false;
        openSettings("tools");
        return true;
    case Key::Number0:
    case Key::S:
    case Key::E:
    case Key::T:
        if (demo_ || (!album && !activePlayer())) return false;
        if (key==Key::Number0) {
            if (RateOptions().IsOpen()) RateOptions().Hide();
            else openRates(!album);
        } else if (key==Key::S) {
            if (SkipOptions().IsOpen()) SkipOptions().Hide();
            else if (album) presentRule(rule_,0);
            else readPlayingSkip();
        } else if (key==Key::E) openSound(!album);
        else if (!activePlayer()) return false;
        else if (SleepOptions().IsOpen()) SleepOptions().Hide();
        else SleepOptions().ShowAt(album && follows_ ? SleepButton():toolAnchor(NowTimer()));
        return true;
    case Key::Number1:
    case Key::Number2:
        if (demo_ || (!album && !activePlayer())) return false;
        stepRate(key==Key::Number1 ? -5 : 5,!album);
        return true;
    case Key::B:
        if (compact_ || demo_) return false;
        requestPanel(album && Bookmarks().Visibility()==Visibility::Visible ? "marks" : "notebook");
        return true;
    case Key::J:
        if (!album || !JumpTime().IsEnabled()) return false;
        if (room_) {
            finishRoomScrub(false);
            finishRoomPull(true);
            if (!JumpOptions().IsOpen()) JumpOptions().ShowAt(RoomJump());
            return true;
        }
        if (CaptionPanel().Visibility()==Visibility::Visible) closeCaptions();
        if (readingNotes_) albumPage(false);
        JumpTime().UpdateLayout();
        JumpOptions().ShowAt(JumpTime());
        return true;
    case Key::V:
        if (album) VolumeOptions().ShowAt(VolumeButton());
        else if (activePlayer()) VolumeOptions().ShowAt(toolAnchor(NowVolume()));
        else return false;
        return true;
    case Key::L:
        if (album && room_) { followRoom(); return true; }
        break;
    case Key::P:
        if (album && room_) { toggleAlbumAudio(); return true; }
        if (activePlayer()) audio(Action::Control,audio_.state==3 ? 2 : 1);
        else if (album && playable()) audio(Action::Play,0,-1);
        else return false;
        return true;
    default: break;
    }
    if (!activePlayer()) return false;
    switch (key) {
    case Key::Left: skipSeconds(-1); break;
    case Key::Right: skipSeconds(1); break;
    case Key::Up: audio(Action::Control,4); break;
    case Key::Down: audio(Action::Control,5); break;
    case Key::M: setCompact(!compact_); break;
    case Key::L:
        if (!album) { openDirectory(); break; }
        if (!album || !follows_) return false;
        if (CaptionPanel().Visibility() == Visibility::Visible) followCues();
        else { if (readingNotes_) albumPage(false); showChapter(highlighted_,true); }
        break;
    case Key::R:
        if (!album || !follows_) return false;
        RepeatOptions().ShowAt(RepeatButton());
        break;
    default: return false;
    }
    return true;
}

MainWindow::SeekSpan MainWindow::seekSpan(bool dock) const {
    const auto& book=dock ? playing_:album_;
    const bool playing=(dock || follows_) && activePlayer();
    if (playing && queue_.track && repeat_.upper>repeat_.lower)
        return {transportStart(),transportEnd(),SeekScope::Episode};
    if (playing && timeMode_==1) {
        const auto pos=audio_.position;
        auto next=std::upper_bound(book.chapters.begin(),book.chapters.end(),pos,
            [](int64_t at,Chapter const& chapter){ return at<chapter.offset; });
        if (next!=book.chapters.begin()) {
            const auto& c=*(next-1);
            if (c.offset>=0 && pos<c.end && c.end<=book.duration)
                return {c.offset,c.end,SeekScope::Chapter};
        }
    }
    return {0,book.duration,SeekScope::Book};
}

bool MainWindow::scrubCurrent(bool dock) {
    if (scrubSpan_!=seekSpan(dock)) return false;
    if (dock)
        return activePlayer() && TransportBar().Visibility()==Visibility::Visible && playing_.key==scrubKey_;
    return !compact_ && AlbumView().Visibility()==Visibility::Visible && album_.key==scrubKey_;
}

// Keep the native slider in book milliseconds. Only its visible interval
// changes. Media keys, skip buttons and system transport remain book-based.
void MainWindow::updateTimeline(bool dock,int64_t position) {
    if ((dock ? previewBar_:previewAlbum_) && !scrubCurrent(dock)) clearPreview();
    if (scrub_.IsRunning() || (fine_.held && fine_.dock==dock)) return;
    const auto slider=dock ? NowSeek():SeekBar();
    const auto span=seekSpan(dock);
    const auto maximum=std::max(int64_t{1},span.end);
    moving_=true;
    if (slider.Minimum()!=span.start || slider.Maximum()!=maximum) {
        slider.Minimum(0);
        slider.Maximum(static_cast<double>(maximum));
        slider.Minimum(static_cast<double>(span.start));
    }
    const auto target=std::clamp(position,span.start,maximum);
    if (slider.Value()!=target) slider.Value(static_cast<double>(target));
    moving_=false;
    const hstring label(std::wstring(span.scope==SeekScope::Book ? L"全书":span.label())+L"播放位置");
    if (Automation::AutomationProperties::GetName(slider)!=label)
        Automation::AutomationProperties::SetName(slider,label);
    drawTrack(dock ? 1:0);
}

void MainWindow::advanceClock(bool dock) {
    const bool twoModes=seekSpan(dock).scope==SeekScope::Episode || (!dock && (!follows_ || !activePlayer()));
    timeMode_=twoModes ? (timeMode_==2 ? 0u:2u) : (timeMode_+1)%3;
    style_.clock=timeMode_;
    rememberDisplay(0,timeMode_);
    if (dock) renderTransport();
    else renderStatus(follows_ ? audio_:AudStatus{});
}

void MainWindow::beginFine(bool dock,double x) {
    const auto span=seekSpan(dock);
    const auto start=span.start,end=span.end;
    auto slider=dock ? NowSeek():SeekBar();
    if (end<=start || !slider.IsEnabled() || busy_) return;
    scrub_.Stop();
    scrubKey_=dock ? playing_.key:album_.key;
    scrubSpan_=span;
    scrubbingBar_=dock;
    previewBar_=dock;
    previewAlbum_=!dock;
    const auto origin=std::clamp(dock || follows_ ? audio_.position:start,start,end-1);
    fine_={true,false,dock,x,origin,origin};
    moveFine(x);
}

void MainWindow::moveFine(double x) {
    if (!fine_.held) return;
    const auto dock=fine_.dock;
    if (!scrubCurrent(dock)) { clearPreview(); return; }
    const auto start=scrubSpan_.start;
    fine_.target=start+aud_fine_position(scrubSpan_.end-start,fine_.origin-start,x-fine_.x);
    const auto slider=dock ? NowSeek():SeekBar();
    moving_=true;
    slider.Value(static_cast<double>(fine_.target));
    moving_=false;
    scrubPreview(dock,fine_.target);
}

void MainWindow::finishFine(bool commit) {
    if (!fine_.held) return;
    const auto dock=fine_.dock;
    const auto target=fine_.target;
    const bool valid=scrubCurrent(dock);
    const bool seek=valid && commit && !busy_ && target!=fine_.origin;
    clearPreview(true);
    if (!valid) return;
    if (seek) {
        if (dock) seekNow(target);
        else jump(target);
    } else if (dock) renderTransport();
    else renderStatus(follows_ ? audio_:AudStatus{});
}

void MainWindow::clearPreview(bool animate) {
    if (fine_.held) {
        fine_.held=false;
        fine_.suppress=seekPressed_;
    }
    previewAlbum_=previewBar_=false;
    trackPreview(false,-1);
    trackPreview(true,-1);
    if (compact_) lightMiniRim();
    if ((!showingSkip_ && !showingRate_) || !animate) hideReadout(animate);
}

// A deferred appearance change can arrive after the pointer has already
// reached the rail. Keep the readout and marker on the same time and surface.
void MainWindow::realignReadout() {
    if (showingRate_ || showingSkip_ || (!previewAlbum_ && !previewBar_ && !fine_.held &&
        (!scrub_ || !scrub_.IsRunning()))) return;
    const bool valid=scrubCurrent(scrubDock_);
    if (valid) scrubPreview(scrubDock_,scrubAt_);
    else clearPreview();
}

void MainWindow::scrubPreview(bool dock, int64_t position) {
    const auto& book=dock ? playing_ : album_;
    const auto span=seekSpan(dock);
    const auto start=span.start,end=span.end;
    const auto slider=dock ? NowSeek() : SeekBar();
    if (end<=start || slider.ActualWidth()<=20 || !slider.IsLoaded()) return;
    scrubKey_=book.key;
    scrubSpan_=span;
    auto time=(std::clamp)(position,start,end-1);
    scrubDock_=dock;
    scrubAt_=time;
    auto next=std::upper_bound(book.chapters.begin(),book.chapters.end(),time,
        [](int64_t p, Chapter const& c){ return p<c.offset; });
    const bool shortClip=end-start<60000;
    auto decimal=[](int64_t t) { return L"."+std::to_wstring(1000+t%1000).substr(1); };
    auto previewTime=[&](int64_t t) {
        return shortClip ? displayTime(t).substr(3)+decimal(t):displayTime(t);
    };
    auto clock=previewTime(time-start);
    auto name=winrt::to_hstring(book.title);
    auto detail=clock;
    auto offset=start, limit=end;
    if (span.scope!=SeekScope::Episode && next!=book.chapters.begin() && time<(next-1)->end) {
        const auto& chapter=*(next-1);
        offset=(std::max)(chapter.offset,start);
        limit=(std::min)(chapter.end,end);
        name=hstring(std::to_wstring(next-book.chapters.begin())+L"   ")+winrt::to_hstring(chapter.name);
        detail+=L" · 本章 "+previewTime(time-offset);
    }
    const bool local=span.scope!=SeekScope::Book;
    if (local) {
        const auto cuts=aud_skip_window(end-start,toolIndicators_.intro,toolIndicators_.outro);
        detail=std::wstring(span.label())+L" "+clock+L" / "+previewTime(end-start);
        if (cuts.state==1 && (time-start<cuts.start || time-start>=cuts.end))
            detail=(time-start<cuts.start ? L"片头 ":L"片尾 ")+clock+L" · 可手动收听";
    }
    const auto location=(local ? std::wstring(span.label())+L" · ":L"")+L"定位到 "+clock;
    if (dock && compact_ && singleLine_)
        NowTime().Text((local ? std::wstring(span.label())+L" ":L"定位 ")+clock);
    else if (dock) NowTime().Text(location);
    else Elapsed().Text(location);
    const auto fraction=static_cast<double>(time-start)/(end-start);
    trackPreview(dock,static_cast<float>(fraction));
    if (compact_ && dock) lightMiniRim();
    Windows::Foundation::Point origin{static_cast<float>(9.0+fraction*(slider.ActualWidth()-18.0)),0};
    const auto point=slider.TransformToVisual(Root()).TransformPoint(origin);
    const auto delta=time-((dock || follows_) ? audio_.position : 0);
    const auto seconds=std::abs(delta)/1000;
    auto amount=seconds<60 ? std::to_wstring(seconds)+L" 秒" : displayTime(std::abs(delta));
    if (fine_.held) {
        const auto diff=time-fine_.origin;
        const auto ms=std::abs(diff);
        const auto precise=std::to_wstring(ms/1000)+decimal(ms)+L" 秒";
        SeekDelta().Text(diff==0 ? L"当前位置":(diff<0 ? L"−":L"+")+precise);
        detail=L"精调  "+displayTime(time-start)+decimal(time-start)+L"    Esc 取消";
        showRuler(end-start,time-start,fine_.origin-start);
    } else {
        if (shortClip && std::abs(delta)%1000) amount=std::to_wstring(seconds)+decimal(std::abs(delta))+L" 秒";
        else if (!seconds) amount=L"不足 1 秒";
        SeekDelta().Text(delta==0 ? L"当前位置":(delta<0 ? L"−":L"+")+amount);
    }
    SeekRuler().Visibility(fine_.held ? Visibility::Visible:Visibility::Collapsed);
    SeekLine().Visibility(fine_.held ? Visibility::Collapsed:Visibility::Visible);
    FinePrompt().Visibility(SeekLine().Visibility());
    int64_t closest=-1;
    if ((dock || follows_) && activePlayer()) {
        const auto reach=std::clamp<int64_t>((end-start)/100,1000,6000);
        for (auto at:bookmarkTimes_) {
            if (at>=end || at>time+reach) break;
            if (at>=start && std::abs(at-time)<=reach && (closest<0 || std::abs(at-time)<std::abs(closest-time)))
                closest=at;
        }
    }
    if (closest>=0) name=hstring(L"书签 "+previewTime(closest-start)+L" · ")+name;
    SeekBookmark().Visibility(closest>=0 ? Visibility::Visible:Visibility::Collapsed);
    SeekAudio().Visibility(closest<0 ? Visibility::Visible:Visibility::Collapsed);
    SeekHeading().Text(name);
    SeekPosition().Text(detail);
    SeekProgress().Width(256.0*static_cast<double>(time-offset)/(limit-offset));
    placeReadout(dock,point.X,point.Y);

}

void MainWindow::setupTimeline(Slider const& slider, bool dock) {
    // The native Slider owns pointer capture. Respect its pressed state
    // without replacing its normal thumb tracking, keyboard, or touch input.
    auto watch=[slider](RoutedEvent const& event,Input::PointerEventHandler const& handler) {
        slider.AddHandler(event,box_value(handler),true);
    };
    Automation::AutomationProperties::SetHelpText(slider,L"按住 Shift 拖动可从当前时间精调，松开鼠标定位，Esc 取消");
    watch(UIElement::PointerPressedEvent(),[this,dock](auto&& sender,auto&& args) {
        fine_.suppress=false;
        seekPressed_=true;
        if ((::GetKeyState(VK_SHIFT)&0x8000)==0 || busy_) return;
        const auto point=args.GetCurrentPoint(sender.template as<Slider>());
        if (point.Properties().IsLeftButtonPressed()) beginFine(dock,point.Position().X);
    });
    // Observe handled Thumb events too. Native capture, focus, touch and
    // keyboard remain on the Slider. Only a Shift-drag changes its mapping.
    watch(UIElement::PointerMovedEvent(),[this,dock](auto&& sender,auto&& args) {
        if (!fine_.held || fine_.dock!=dock) return;
        moveFine(args.GetCurrentPoint(sender.template as<Slider>()).Position().X);
    });
    auto cancel=[this,dock] {
        seekPressed_=false;
        if (scrubbingBar_==dock) scrub_.Stop();
        fine_.suppress=false;
        clearPreview();
        if (busy_) return;
        if (dock) renderTransport();
        else if (AlbumView().Visibility()==Visibility::Visible) renderStatus(follows_ ? audio_ : AudStatus{});
    };
    watch(UIElement::PointerCanceledEvent(),[cancel](auto&&,auto&&) { cancel(); });
    watch(UIElement::PointerCaptureLostEvent(),[this,dock,cancel](auto&&,auto&& args) {
        if (seekPressed_ && args.Pointer().IsInContact()) cancel();
        seekPressed_=false;
        fine_.suppress=false;
        if (fine_.held && fine_.dock==dock) {
            // Thumb can release capture before PointerReleased bubbles up.
            // A genuine loss without release must not commit a preview.
            Root().DispatcherQueue().TryEnqueue([weak=get_weak(),dock] {
                if (auto self=weak.get(); self && !self->seekPressed_ && self->fine_.held && self->fine_.dock==dock)
                    self->finishFine(false);
            });
        }
    });
    watch(UIElement::PointerReleasedEvent(),[this,dock](auto&& sender,auto&& args) {
        seekPressed_=false;
        if (fine_.suppress) { fine_.suppress=false; return; }
        if (fine_.held && fine_.dock==dock) {
            moveFine(args.GetCurrentPoint(sender.template as<Slider>()).Position().X);
            finishFine(true);
            return;
        }
        if (scrubbingBar_!=dock || !scrub_.IsRunning()) return;
        // Let Slider finish its release event. Keyboard repeats keep the
        // original debounce even when they immediately follow a drag.
        scrub_.Stop();
        scrub_.Interval(std::chrono::milliseconds(16));
        scrub_.Start();
    });
    slider.PointerMoved([this,dock](auto&& object, auto&& args) {
        if (busy_ || moving_ || seekPressed_ || fine_.held || scrub_.IsRunning()) return;
        auto view = object.template as<Slider>();
        const auto w = view.ActualWidth() - 18;
        if (!view.IsEnabled() || w < 1) return;
        const double x = args.GetCurrentPoint(view).Position().X - 9;
        auto value = view.Minimum() + (view.Maximum()-view.Minimum())*(std::clamp)(x/w,0.0,1.0);
        if (dock) previewBar_ = true;
        else previewAlbum_ = true;
        scrubPreview(dock, static_cast<int64_t>(value));
    });
    slider.PointerExited([this,dock](auto&&,auto&&) {
        if (fine_.held && fine_.dock==dock) return;
        if (dock) previewBar_ = false;
        else previewAlbum_ = false;
        if (scrub_.IsRunning()) return;
        clearPreview(true);
        if (busy_) return;
        if (dock) renderTransport();
        else if (AlbumView().Visibility()==Visibility::Visible) renderStatus(follows_ ? audio_ : AudStatus{});
    });
    slider.ValueChanged([this,dock](auto&& sender,auto&& event) {
        if (moving_ || busy_) return;
        if ((fine_.held || fine_.suppress) && fine_.dock==dock) {
            moving_=true;
            const auto value=fine_.held ? fine_.target:(dock || follows_ ? audio_.position:0);
            sender.template as<Slider>().Value(static_cast<double>(value));
            moving_=false;
            return;
        }
        if (dock ? (!activePlayer() || TransportBar().Visibility()!=Visibility::Visible) :
                   AlbumView().Visibility()!=Visibility::Visible) return;
        scrubbingBar_ = dock;
        scrubKey_ = dock ? playing_.key : album_.key;
        scrubSpan_ = seekSpan(dock);
        scrubPreview(dock, static_cast<int64_t>(event.NewValue()));
        scrub_.Stop();
        scrub_.Interval(std::chrono::milliseconds(220));
        scrub_.Start();
    });
}

void MainWindow::setupTransport() {
    setupDirectory();
    setupMiniTools();
    setupRates();
    setupTimeline(NowSeek(),true);
    setupTimeline(SeekBar(),false);
    Root().PreviewKeyDown([weak=get_weak()](auto&&,auto&& event) {
        if (event.Key()!=Windows::System::VirtualKey::Escape) return;
        if (auto self=weak.get();self && self->fine_.held) {
            self->finishFine(false);
            event.Handled(true);
        }
    });
    NowToggle().Click([this](auto&&,auto&&) { audio(Action::Control, audio_.state == 3 ? 2 : 1); });
    TransportBar().SizeChanged([this](auto&&,auto&&) { layoutTransport(); });
    NowPrevious().Click([this](auto&&,auto&&) { audio(Action::Control,4); });
    NowNext().Click([this](auto&&,auto&&) { audio(Action::Control,5); });
    if (offlineSmoke_ && (miniTime(4000,16000)!=L"00:04 / 00:16" ||
        miniTime(360000000,720000000)!=L"100:00:00 · 50%")) ExitProcess(155);
    NowClock().Click([this](auto&&,auto&&) {
        advanceClock(true);
    });
    NowRewind().Click([this](auto&&,auto&&) { skipSeconds(-1); });
    NowForward().Click([this](auto&&,auto&&) { skipSeconds(1); });
    NowStop().Click([this](auto&&,auto&&) { audio(Action::Control, 0); });
    NowMini().Click([this](auto&&,auto&&) { setCompact(true); });
    MiniButton().Click([this](auto&&,auto&&) { setCompact(true); });
    PinMini().Click([this](auto&&,auto&&) {
        pinned_ = PinMini().IsChecked().Value();
        rememberDisplay(4,pinned_ ? 1u:0u);
        auto pin=PinMini().Content().as<BitmapIcon>();
        pin.UriSource(desk::symbol(pinned_ ? L"pin-fill":L"pin"));
        desk::tip(PinMini(),pinned_ ? L"取消置顶":L"窗口置顶");
        AppWindow().Presenter().as<OverlappedPresenter>().IsAlwaysOnTop(pinned_);
    });
    FoldMini().Click([this](auto&&,auto&&) { toggleMiniLine(); });
    ExpandPlayer().Click([this](auto&&,auto&&) { expandPlayer(); });
    NowTitle().Tapped([this](auto&&,auto&&) { expandPlayer(); });
    NowFrame().Tapped([this](auto&&,auto&&) { expandPlayer(); });
    AppWindow().Closing([weak = get_weak()](auto&&,auto&& args) {
        if (auto self = weak.get(); self && self->activePlayer() && !self->compact_ && !self->leavingTest_) {
            args.Cancel(true);
            if (self->LibraryOverlay().Visibility()==Visibility::Visible) {
                if (self->busy_ || self->batchActive_) return;
                self->closeLibrary();
            }
            self->setCompact(true);
        }
    });
}

// The mini player uses the same window, worker and transport controls. Switching
// presenters must never create another device, output stream or playback branch.
void MainWindow::layoutTransport() {
    const auto width = TransportBar().ActualWidth();
    const bool tight = !compact_ && width > 0 && width < 860;
    const bool stacked = compact_ || (width > 0 && width < 700);
    const bool split = stacked || width < 985;
    TransportTrailing().Width(!stacked && width < 1200 ?
        GridLength{1, GridUnitType::Auto}:GridLength{1, GridUnitType::Star});
    Grid::SetRow(DockTuning(),split ? 1 : 0);
    Grid::SetColumn(DockWindow(),split ? 0 : 1);
    DockEnd().ColumnSpacing(split ? 0 : 6);
    DockEnd().RowSpacing(split ? 2 : 0);
    Grid::SetRow(NowDetails(),stacked ? 0 : 1);
    Grid::SetColumnSpan(NowDetails(),stacked ? 3 : 1);
    NowDetails().Margin(stacked ? Thickness{0,0,209,0} : Thickness{0,0,12,0});
    NowFrame().Width(stacked ? 64 : 53);
    NowFrame().Height(stacked ? 80 : 66);
    NowTitle().FontSize(stacked ? 18 : 16);
    Grid::SetRow(NowSeekFrame(),stacked ? 1 : 0);
    NowSeekFrame().Margin(stacked ? Thickness{0,5,0,4} : Thickness{-7,-3,-7,0});
    Grid::SetRow(TransportActions(),stacked ? 2 : 1);
    Grid::SetRow(DockTransportLens(),stacked ? 2 : 1);
    Grid::SetRow(DockKeyLight(),stacked ? 2 : 1);
    DockTransportLens().Height(stacked ? 54 : 58);
    DockTransportLens().Margin(stacked ? Thickness{-8,-3,-8,-3}:Thickness{-8,-5,tight ? 1.0:7.0,-5});
    TransportActions().Spacing(stacked ? 7 : tight ? 4 : 11);
    TransportActions().Margin(stacked ? Thickness{}:Thickness{0,0,tight ? 9.0:15.0,0});
    DockKeyLight().Margin(TransportActions().Margin());
    Grid::SetColumn(DockTools(),stacked ? 0 : 2);
    Grid::SetColumnSpan(DockTools(),stacked ? 3 : 1);
    Grid::SetRow(DockTools(),stacked ? 0 : 1);
    Grid::SetRowSpan(DockTools(),stacked ? 3 : 1);
    DockTools().HorizontalAlignment(stacked ? HorizontalAlignment::Stretch : HorizontalAlignment::Right);
    DockTools().VerticalAlignment(stacked ? VerticalAlignment::Stretch : VerticalAlignment::Center);
    Grid::SetRow(DockRate(),stacked ? 2 : 0);
    Grid::SetRow(DockSound(),stacked ? 2 : 0);
    Grid::SetColumn(DockSound(),stacked ? 2 : 1);
    DockSound().HorizontalAlignment(HorizontalAlignment::Right);
    ExpandPlayer().Visibility(stacked ? Visibility::Visible : Visibility::Collapsed);
    DockWindow().Margin(stacked ? Thickness{0,-3,-3,0} : Thickness{1,0,0,0});
    DockWindow().Padding(compact_ ? Thickness{6,4,6,4} : Thickness{});
    if (!compact_) DockWindow().Background(nullptr);
    for (auto control : {NowStop(),NowVolume(),NowLike(),NowMark(),NowMini(),NowDirectoryButton(),ExpandPlayer()}) {
        control.Width(compact_ ? 32 : tight ? 28 : 35);
        control.Height(compact_ ? 32 : 35);
    }
    PinMini().Width(32);
    PinMini().Height(32);
    PinMini().Padding({0,0,0,0});
    NowTimer().Width(compact_ ? 86 : tight ? 28 : 35);
    NowTimer().Height(compact_ ? 32:35);
    MiniCountdown().Visibility(compact_ ? Visibility::Visible:Visibility::Collapsed);
    if (glassLayout()) {
        TransportGrid().Padding(stacked ? Thickness{22,16,22,16} : tight ? Thickness{19,7,19,15} : Thickness{26,7,26,15});
        if (!stacked) NowSeekFrame().Margin(Thickness{0,-2,0,0});
    } else {
        TransportGrid().Padding(stacked ? Thickness{20,14,20,14} : tight ? Thickness{13,0,13,11} : Thickness{22,0,22,11});
    }
    layoutMiniKeys();
    TransportGrid().Background(compact_ && !usesGlass() ? desk::color(playing_.tint,24) : desk::color(0,0));
}

void MainWindow::setCompact(bool value) {
    if (value == compact_ || (value && !activePlayer())) return;
    auto window = AppWindow();
    auto presenter = window.Presenter().as<OverlappedPresenter>();
    clearPreview();
    clearDirectory();
    dismissMiniTools();
    VolumeOptions().Hide();
    SleepOptions().Hide();
    SkipOptions().Hide();
    RateOptions().Hide();
    dismissSound();
    stopCoverMove();
    compact_ = value;
    showTimerOptions(timerOptions_);
    if (value) {
        maximized_ = presenter.State() == OverlappedPresenterState::Maximized;
        if (presenter.State() != OverlappedPresenterState::Restored) presenter.Restore();
        auto point = window.Position();
        auto size = window.Size();
        normalBounds_ = {point.X, point.Y, size.Width, size.Height};
        // The settings sheet temporarily restores the main window. Keep
        // the mini player's monitor and nearest edge if its layout changed
        // while the sheet was open. Clamp if a monitor was disconnected.
        const auto& last=miniBounds_;
        const bool placed=last.Width>0 && last.Height>0;
        const Windows::Graphics::PointInt32 center{last.X+last.Width/2,last.Y+last.Height/2};
        const auto display=DisplayArea::GetFromWindowId(window.Id(),DisplayAreaFallback::Primary);
        const auto target=placed ? DisplayArea::GetFromPoint(center,DisplayAreaFallback::Nearest):display;
        const auto area=target.WorkArea();
        double scale=Root().XamlRoot().RasterizationScale();
        if (placed && display!=target && last.Width>=552) scale=last.Width/552.;
        const int w=std::min(area.Width,static_cast<int32_t>(std::round(552*scale)));
        const int h=std::min(area.Height,static_cast<int32_t>(std::round((singleLine_ ? 149:244)*scale)));
        auto x=placed ? last.X:area.X+area.Width-w-18;
        auto y=placed ? last.Y+(center.Y>=area.Y+area.Height/2 ? last.Height-h:0):area.Y+area.Height-h-18;
        x = (std::clamp)(x, area.X, area.X + area.Width - w);
        y = (std::clamp)(y, area.Y, area.Y + area.Height - h);
        Workspace().Visibility(Visibility::Collapsed);
        Grid::SetRow(TransportBar(), 0);
        Grid::SetRow(SolidPlayer(), 0);
        layoutTransport();
        NowMini().Visibility(Visibility::Collapsed);
        PinMini().Visibility(Visibility::Visible);
        PinMini().IsChecked(pinned_);
        PinMini().Content().as<BitmapIcon>().UriSource(desk::symbol(pinned_ ? L"pin-fill":L"pin"));
        desk::tip(PinMini(),pinned_ ? L"取消置顶":L"窗口置顶");
        presenter.IsMaximizable(false);
        window.MoveAndResize({x,y,w,h});
        presenter.IsResizable(false);
        presenter.IsAlwaysOnTop(pinned_);
        Title(L"Audnext  ·  迷你播放器");
        animateMini();
    } else {
        if (presenter.State() != OverlappedPresenterState::Minimized) {
            const auto point=window.Position();
            const auto size=window.Size();
            miniBounds_={point.X,point.Y,size.Width,size.Height};
        }
        presenter.IsAlwaysOnTop(false);
        presenter.IsResizable(true);
        presenter.IsMaximizable(true);
        window.MoveAndResize(normalBounds_);
        if (maximized_) presenter.Maximize();
        Workspace().Visibility(Visibility::Visible);
        Grid::SetRow(TransportBar(), 1);
        Grid::SetRow(SolidPlayer(), 1);
        layoutTransport();
        NowMini().Visibility(Visibility::Visible);
        PinMini().Visibility(Visibility::Collapsed);
        Title(L"Audnext");
        animateMini();
    }
    renderTransport();
}

void MainWindow::expandPlayer() {
    if (busy_ || !activePlayer()) return;
    if (compact_) setCompact(false);
    if (follows_ && AlbumView().Visibility() == Visibility::Visible) return;
    Request job;
    job.action = Action::Reopen;
    job.operation="cover.dock";
    busy_ = true;
    enqueue(std::move(job));
}

int64_t MainWindow::transportStart() const {
    return queue_.track && repeat_.upper > repeat_.lower ? repeat_.lower : 0;
}
int64_t MainWindow::transportEnd() const {
    return queue_.track && repeat_.upper > repeat_.lower ? repeat_.upper : audio_.duration;
}

void MainWindow::seekNow(int64_t at) {
    if (!activePlayer() || audio_.duration < 1) return;
    audio(Action::Control, 3, (std::clamp)(at,transportStart(),transportEnd()-1));
}

void MainWindow::skipSeconds(int direction) {
    if (!activePlayer() || busy_ || transportEnd()<=transportStart()) return;
    auto target=audio_.position+int64_t{1000}*jumpSeconds_*direction;
    audio(Action::Control,3,std::clamp(target,transportStart(),transportEnd()-1),direction);
}

void MainWindow::acknowledgeSkip(int direction,int64_t before,int64_t after) {
    const bool dock=TransportBar().Visibility()==Visibility::Visible;
    const auto slider=dock ? NowSeek():SeekBar();
    if (!slider.IsLoaded() || slider.ActualWidth()<80 || (!dock && !follows_)) return;
    const auto moved=std::max(int64_t{0},(after-before)*direction);
    const auto sign=direction<0 ? L"−":L"+";
    const auto count=(moved+500)/1000;
    const auto label=moved==0 ? std::wstring(direction<0 ? L"已到开头":L"已到末尾"):
        std::wstring(sign)+(count ? std::to_wstring(count)+L" 秒":L"不足 1 秒");
    SkipAmount().Text(label);
    const auto symbol=desk::symbol(direction<0 ? L"chevron-left":L"chevron-right");
    SkipChevronA().UriSource(symbol);
    SkipChevronB().UriSource(symbol);
    SkipChevronA().Opacity(direction<0 ? 1.0:0.52);
    SkipChevronB().Opacity(direction<0 ? 0.52:1.0);
    const auto center=static_cast<float>(slider.ActualWidth()/2+direction*54);
    auto point=slider.TransformToVisual(Root()).TransformPoint({center,0});
    placeReadout(dock,point.X,point.Y,direction);
}

void MainWindow::showPlayingArtwork() {
    discardTransportGlass();
    NowCover().Source(nullptr);
    NowFallback().Visibility(playing_.artwork.empty() ? Visibility::Visible : Visibility::Collapsed);
    if (!playing_.artwork.empty()) showImage(NowCover(),playing_.artwork);
    queueGlass();
}

void MainWindow::clearTransport() {
    bookmarkTimes_.clear();
    ++bookmarkRevision_;
    SleepOptions().Hide();
    dismissSound();
    if (skipToken_) SkipOptions().Hide();
    clearDirectory();
    if (compact_) setCompact(false);
    timer_.Stop();
    scrub_.Stop();
    audio_ = {};
    levels_ = 0;
    showLevels(true,0);
    queue_ = {};
    sleep_ = {};
    heart_ = {};
    updateHeart();
    releaseMediaKeys();
    playing_ = {};
    discardTransportGlass();
    clearPreview();
    seekPressed_=false;
    tintedKey_.clear();
    updateBookActions();
    markUntil_=0;
    markResult_=L"";
    follows_ = false;
    NowCover().Source(nullptr);
    NowTitle().Text(L"");
    NowChapter().Text(L"");
    ToolTipService::SetToolTip(NowTitle(),nullptr);
    ToolTipService::SetToolTip(NowFrame(),nullptr);
    ToolTipService::SetToolTip(NowChapter(),nullptr);
    NowTime().Text(L"");
    refreshPlayingSettings();
    TransportBar().Visibility(Visibility::Collapsed);
}

void MainWindow::refreshPlayingSettings() {
    auto& panel=nowSettings_;
    if (!panel.play) return;
    auto set=[](TextBlock const& field,hstring const& text) {
        if (field.Text()==text) return;
        field.Text(text);
        ToolTipService::SetToolTip(field,box_value(text));
    };
    if (!activePlayer() || !transportRate_.token || panel.token!=std::to_string(transportRate_.token)) {
        if (panel.play.IsEnabled()) {
            panel.play.IsEnabled(false);
            panel.state=-1;
            desk::tip(panel.play,L"播放内容已变化");
            panel.artwork.Source(nullptr);
            panel.motion.Source(nullptr);
            panel.motion.Visibility(Visibility::Collapsed);
            panel.icon.Visibility(Visibility::Visible);
            panel.icon.UriSource(desk::symbol(L"play-fill"));
            set(panel.title,L"播放内容已变化");
            set(panel.chapter,L"重新打开“我的收听”查看当前播放");
            set(panel.clock,L"");
            panel.progress.Value(0);
        }
        return;
    }
    if (panel.state!=audio_.state) {
        panel.state=audio_.state;
        panel.play.IsEnabled(true);
        panel.icon.UriSource(desk::symbol(audio_.state==3 ? L"play-fill":L"pause-fill"));
        desk::tip(panel.play,audio_.state==3 ? L"继续播放":L"暂停");
    }
    // Share the active disc's foreground and its finite compositor
    // animation. The settings window does not start its own timer.
    const auto disc=TransportBar().Visibility()==Visibility::Visible ? NowPlayMotion():AlbumPlayMotion();
    const bool mirror=glassLayout() && disc.Visibility()==Visibility::Visible && disc.Source();
    const auto pixels=mirror ? disc.Source():nullptr;
    if (panel.motion.Source()!=pixels) panel.motion.Source(pixels);
    if (mirror!=(panel.motion.Visibility()==Visibility::Visible)) {
        panel.motion.Visibility(mirror ? Visibility::Visible:Visibility::Collapsed);
        panel.icon.Visibility(mirror ? Visibility::Collapsed:Visibility::Visible);
    }
    if (panel.artwork.Source()!=NowCover().Source()) panel.artwork.Source(NowCover().Source());
    set(panel.title,winrt::to_hstring(playing_.title));
    const auto start=transportStart(),end=transportEnd();
    const auto duration=std::max(int64_t{1},end-start);
    const auto elapsed=std::clamp(audio_.position-start,int64_t{0},duration);
    auto next=std::upper_bound(playing_.chapters.begin(),playing_.chapters.end(),start+elapsed,
        [](int64_t pos,Chapter const& row) { return pos<row.offset; });
    hstring caption(audio_.state==3 ? L"已暂停":audio_.state==1 ? L"缓冲中":L"正在播放");
    if (next!=playing_.chapters.begin()) caption=caption+L" · "+winrt::to_hstring((next-1)->name);
    set(panel.chapter,caption);
    set(panel.clock,hstring(displayTime(elapsed)+L" / "+displayTime(duration)));
    const auto fraction=static_cast<double>(elapsed)/duration;
    if (fraction!=panel.progress.Value()) panel.progress.Value(fraction);
}

void MainWindow::renderTransport() {
    refreshPlayingSettings();
    auto active = activePlayer();
    if (!active && SleepOptions().IsOpen()) SleepOptions().Hide();
    updateMediaKeys();
    if (!active && compact_) { setCompact(false); return; }
    auto show = active && (compact_ || !follows_ || AlbumView().Visibility() != Visibility::Visible);
    if (previewBar_ && (!show || !scrubCurrent(true)))
        clearPreview();
    TransportBar().Visibility(show ? Visibility::Visible : Visibility::Collapsed);
    playbackIcon(true,show ? audio_.state:-1);
    showLevels(true,show ? audio_.state:0);
    updateBookmarkButton(true,show);
    updateBookActions();
    NowSkip().IsEnabled(show && transportRate_.token!=0);
    if (skipToken_ && (!show || transportRate_.token!=skipToken_)) SkipOptions().Hide();
    updateDirectory(show);
    if (MiniTools().IsOpen()) updateMiniTools();
    if (active && !timer_.IsRunning()) timer_.Start();
    else if (!active) timer_.Stop();
    if (!show) return;
    const hstring label(audio_.state == 3 ? L"已暂停" : audio_.state == 1 ? L"缓冲中" : L"");
    const auto playingTitle=winrt::to_hstring(playing_.title);
    if (tintedKey_ != playing_.key || NowTitle().Text()!=playingTitle) {
        tintedKey_ = playing_.key;
        NowTitle().Text(playingTitle);
        auto hint=box_value(hstring(L"打开《")+NowTitle().Text()+L"》");
        ToolTipService::SetToolTip(NowTitle(),hint);
        ToolTipService::SetToolTip(NowFrame(),hint);
        layoutTransport();
    }
    const auto start = transportStart(), end = transportEnd();
    const auto pos = (std::clamp)(audio_.position,start,(std::max)(start,end-1));
    auto next = std::upper_bound(playing_.chapters.begin(), playing_.chapters.end(), pos,
        [](int64_t pos, Chapter const& chapter) { return pos < chapter.offset; });
    const bool line=compact_ && singleLine_;
    const auto chapter=next==playing_.chapters.begin() ? hstring{}:winrt::to_hstring((next-1)->name);
    const auto timer=sleep_.mode && (!compact_ || singleLine_) ? sleepLabel():hstring{};
    const auto loop=repeat_.current ? repeatLabel():hstring{};
    const hstring output(substituted_ ? L"已转本机":L"");
    const hstring mute(line && (volume_.muted || !volume_.percent) ? L"已静音":L"");
    const hstring notice=GetTickCount64()<markUntil_ ? markResult_:hstring{};
    const hstring device(volume_.disconnected ? L"音频设备已断开，请选择输出设备":L"");
    hstring caption=chapter.empty() ? (label.empty() ? hstring(L"正在播放"):label) :
        (label.empty() ? label:label+L"  ·  ")+chapter;
    if (queue_.total) caption=hstring(L"队列 "+std::to_wstring(queue_.number)+L"/"+
        std::to_wstring(queue_.total))+L"  ·  "+caption;
    for (auto const& info:{timer,loop,output})
        if (!info.empty()) caption=info+L"  ·  "+caption;
    auto tip=caption;
    for (auto const& info:{mute,notice,device})
        if (!info.empty()) tip=info+L"  ·  "+tip;
    if (!device.empty()) caption=line ? hstring(L"设备已断开"):device;
    else if (!notice.empty()) caption=notice;
    else if (line) {
        caption=chapter.empty() ? hstring(L"正在播放"):chapter;
        for (auto const& status:{label,mute,output,timer,loop}) {
            if (status.empty()) continue;
            caption=chapter.empty() ? status:status+L" · "+chapter;
            break;
        }
    }
    if (caption!=NowChapter().Text()) NowChapter().Text(caption);
    if (unbox_value_or<hstring>(ToolTipService::GetToolTip(NowChapter()),hstring{})!=tip)
        ToolTipService::SetToolTip(NowChapter(),box_value(tip));
    const bool single = queue_.track != 0;
    NowNext().IsEnabled(single ? queue_.number < queue_.total : next != playing_.chapters.end());
    if (trackButtons_!=single) {
        trackButtons_=single;
        const hstring before(single ? L"队列上一项" : L"上一章"), after(single ? L"队列下一项" : L"下一章");
        ToolTipService::SetToolTip(NowPrevious(),box_value(before));
        ToolTipService::SetToolTip(NowNext(),box_value(after));
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(NowPrevious(),before);
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(NowNext(),after);
    }
    if (!previewBar_ && !(scrubbingBar_ && scrub_.IsRunning())) {
        const auto span=seekSpan(true);
        const auto prefix=span.scope==SeekScope::Book ? L"":std::wstring(span.label())+L" ";
        const auto pair=prefix+displayTime(pos-span.start)+L" / "+displayTime(span.end-span.start);
        const auto speed=transportRate_.percent ? transportRate_.percent : 100u;
        const auto clock=timeMode_==2 ? (line ? L"剩余 ":L"预计剩余 ")+displayTime((end-pos)*100/speed) :
            !line ? pair:prefix.empty() ? miniTime(pos-span.start,span.end-span.start) :
            span.end-span.start>=3600000 ? prefix+displayTime(pos-span.start) :
            prefix+displayTime(pos-span.start).substr(3)+L"/"+displayTime(span.end-span.start).substr(3);
        if (NowTime().Text()!=clock) {
            NowTime().Text(clock);
            ToolTipService::SetToolTip(NowClock(),box_value(hstring(line ? pair+L"\n"+clockTip:std::wstring(clockTip))));
        }
    }
    if (lastToggle_ != audio_.state) {
        lastToggle_ = audio_.state;
        NowToggleGlyph().UriSource(desk::symbol(audio_.state == 3 ? L"play-fill" : L"pause-fill"));
        desk::tip(NowToggle(),audio_.state == 3 ? L"继续播放" : L"暂停");
    }
    updateTimeline(true,pos);
}

void MainWindow::remote(Windows::Media::SystemMediaTransportControlsButton button) {
    using Button = Windows::Media::SystemMediaTransportControlsButton;
    if (!activePlayer() || busy_) return;
    switch (button) {
    case Button::Play:
        if (audio_.state == 3) audio(Action::Control, 2);
        break;
    case Button::Pause:
        if (audio_.state != 3) audio(Action::Control, 1);
        break;
    case Button::Stop: audio(Action::Control, 0); break;
    case Button::Previous: audio(Action::Control, 4); break;
    case Button::Next: audio(Action::Control, 5); break;
    case Button::Rewind: skipSeconds(-1); break;
    case Button::FastForward: skipSeconds(1); break;
    default: break;
    }
}

void MainWindow::releaseMediaKeys() {
    ++seekVersion_;
    if (mediaKeys_) {
        if (seekToken_.value) {
            try { mediaKeys_.PlaybackPositionChangeRequested(seekToken_); } catch (hresult_error const&) {}
            seekToken_={};
        }
        try {
            mediaKeys_.ButtonPressed(mediaToken_);
            mediaKeys_.PlaybackStatus(Windows::Media::MediaPlaybackStatus::Stopped);
            mediaKeys_.IsEnabled(false);
        } catch (winrt::hresult_error const&) {}
        mediaKeys_ = nullptr;
    }
    mediaSecond_=mediaStart_=mediaEnd_=-1;
    mediaSpeed_=0;
    timelineKey_.clear();
    mediaState_ = 0;
    mediaChapter_ = -2;
    mediaAlbum_.clear();
    ++metadataVersion_;
}

winrt::fire_and_forget MainWindow::publishArtwork(std::vector<uint8_t> data, uint64_t version) {
    auto lifetime=get_strong();
    try {
        using namespace Windows::Storage::Streams;
        InMemoryRandomAccessStream memory;
        DataWriter writer{memory};
        writer.WriteBytes(data);
        co_await writer.StoreAsync();
        writer.DetachStream();
        memory.Seek(0);
        if (!mediaKeys_ || !publicMetadata_ || version != metadataVersion_) co_return;
        auto display=mediaKeys_.DisplayUpdater();
        display.Thumbnail(RandomAccessStreamReference::CreateFromStream(memory));
        display.Update();
    } catch (winrt::hresult_error const&) {}
}

// The OS scrubber uses the selected episode's coordinates. A delayed seek
// from a previous album, version or queue entry must never reach the new one.
void MainWindow::publishTimeline() {
    using namespace Windows::Media;
    if (!mediaKeys_ || audio_.duration < 1) return;
    const auto start=transportStart(), end=transportEnd();
    if (end<=start) return;
    const auto pos=(std::clamp)(audio_.position,start,end)-start;
    const auto rate=transportRate_.percent ? transportRate_.percent : 100u;
    const auto second=pos/1000;
    const bool changed=mediaStart_!=start || mediaEnd_!=end || timelineKey_!=playing_.key;
    if (!changed && mediaSecond_==second && mediaSpeed_==rate && mediaState_==audio_.state) return;
    try {
        if (changed) {
            auto version=++seekVersion_;
            if (seekToken_.value) {
                mediaKeys_.PlaybackPositionChangeRequested(seekToken_);
                seekToken_={};
            }
            auto dispatcher=Root().DispatcherQueue();
            seekToken_=mediaKeys_.PlaybackPositionChangeRequested([weak=get_weak(),dispatcher,version,start,end](auto&&,auto&& args) {
                auto at=std::chrono::duration_cast<std::chrono::milliseconds>(args.RequestedPlaybackPosition()).count();
                dispatcher.TryEnqueue([weak,version,start,end,at] {
                    if (auto self=weak.get(); self && self->seekVersion_==version && !self->busy_ &&
                        self->activePlayer() && self->transportStart()==start && self->transportEnd()==end) {
                        self->seekNow(start + (std::clamp)(static_cast<int64_t>(at),int64_t{0},end-start-1));
                    }
                });
            });
            timelineKey_=playing_.key;
            mediaStart_=start;
            mediaEnd_=end;
        }
        SystemMediaTransportControlsTimelineProperties view;
        view.StartTime(std::chrono::milliseconds(0));
        view.EndTime(std::chrono::milliseconds(end-start));
        view.MinSeekTime(std::chrono::milliseconds(0));
        view.MaxSeekTime(std::chrono::milliseconds(end-start));
        view.Position(std::chrono::milliseconds(pos));
        mediaKeys_.PlaybackRate(static_cast<double>(rate)/100.0);
        mediaKeys_.UpdateTimelineProperties(view);
        mediaSecond_=second;
        mediaSpeed_=rate;
    } catch (hresult_error const&) {
        // Some endpoints support hardware buttons without timeline updates.
    }
}

void MainWindow::updateMediaKeys() {
    using namespace Windows::Media;
    if (!activePlayer()) { releaseMediaKeys(); return; }
    int chapter=-1;
    const auto& identity=playing_.key.empty() ? playing_.title : playing_.key;
    if (publicMetadata_) {
        const auto at=(std::min)(audio_.position,(std::max)(int64_t{0},transportEnd()-1));
        auto next=std::upper_bound(playing_.chapters.begin(),playing_.chapters.end(),at,
            [](int64_t at, Chapter const& c){ return at<c.offset; });
        chapter=static_cast<int>(next-playing_.chapters.begin())-1;
    }
    if (mediaState_ == -1) return;
    if (mediaState_ == audio_.state && mediaChapter_ == chapter && mediaAlbum_ == identity) {
        publishTimeline();
        return;
    }
    try {
        if (!mediaKeys_) {
            HWND handle{};
            auto native = get_strong().as<::IWindowNative>();
            winrt::check_hresult(native->get_WindowHandle(&handle));
            auto interop = winrt::get_activation_factory<SystemMediaTransportControls, ::ISystemMediaTransportControlsInterop>();
            winrt::check_hresult(interop->GetForWindow(handle, winrt::guid_of<SystemMediaTransportControls>(),
                                                       winrt::put_abi(mediaKeys_)));
            auto queue = Root().DispatcherQueue();
            mediaToken_ = mediaKeys_.ButtonPressed([weak = get_weak(), queue](auto&&, auto&& args) {
                queue.TryEnqueue([weak, key = args.Button()] {
                    if (auto self = weak.get()) self->remote(key);
                });
            });
            mediaKeys_.IsPlayEnabled(true);
            mediaKeys_.IsPauseEnabled(true);
            mediaKeys_.IsStopEnabled(true);
            mediaKeys_.IsPreviousEnabled(true);
            mediaKeys_.IsNextEnabled(true);
            mediaKeys_.IsRewindEnabled(true);
            mediaKeys_.IsFastForwardEnabled(true);
            mediaKeys_.IsEnabled(true);
        }
        if (mediaChapter_ != chapter || mediaAlbum_ != identity) {
            auto display = mediaKeys_.DisplayUpdater();
            bool changed = mediaAlbum_ != identity || mediaChapter_ == -2;
            if (changed) { ++metadataVersion_; display.ClearAll(); }
            display.Type(MediaPlaybackType::Music);
            auto music=display.MusicProperties();
            if (publicMetadata_) {
                music.Title(winrt::to_hstring(chapter >= 0 ? playing_.chapters[chapter].name : playing_.title));
                music.AlbumTitle(winrt::to_hstring(playing_.title));
                music.Artist(winrt::to_hstring(playing_.credits));
            } else music.Title(L"Audnext");
            display.Update();
            if (changed && publicMetadata_ && !playing_.artwork.empty()) publishArtwork(playing_.artwork, metadataVersion_);
            mediaChapter_=chapter;
            mediaAlbum_=identity;
        }
        mediaKeys_.PlaybackStatus(audio_.state == 3 ? MediaPlaybackStatus::Paused :
            audio_.state == 1 ? MediaPlaybackStatus::Changing : MediaPlaybackStatus::Playing);
        publishTimeline();
        mediaState_ = audio_.state;
    } catch (winrt::hresult_error const&) {
        // Some remote desktops have no transport control service.
        releaseMediaKeys();
        mediaState_ = -1;
    }
}
}
