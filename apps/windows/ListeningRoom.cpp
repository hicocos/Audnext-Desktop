#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Input.h>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
constexpr int lineCount = 5;
hstring positionLabel(int64_t ms) {
    auto seconds = ms/1000;
    wchar_t label[42]{};
    swprintf_s(label,L"从 %02lld:%02lld:%02lld 听",seconds/3600,seconds/60%60,seconds%60);
    return hstring(label);
}
}

void MainWindow::setupRoom() {
    FocusButton().Click([this](auto&&,auto&&){ toggleRoom(); });
    RoomEdit().Click([this](auto&&,auto&&){ if (!busy_ && activePlayer() && follows_) exitRoom(true); });
    RoomSource().Click([this](auto&&,auto&&){
        if (busy_) return;
        roomText_=!roomText_;
        followRoom();
    });
    RoomHeading().Click([this](auto&&,auto&&){ followRoom(); });
    RoomLocate().Click([this](auto&&,auto&&){ followRoom(); });
    RoomBody().SizeChanged([this](auto&&,auto&&){ sizeRoom(); });
    RoomContext().PointerWheelChanged([this](auto&&,auto&& args){
        if (!room_ || busy_ || roomCount_<2) return;
        args.Handled(true);
        wheel_ += args.GetCurrentPoint(RoomContext()).Properties().MouseWheelDelta();
        if (std::abs(wheel_)<WHEEL_DELTA) return;
        const auto row=roomManual_ >= 0 ? roomManual_ : roomAnchor_;
        roomManual_=(std::clamp)(row+(wheel_>0?-1:1),0,roomCount_-1);
        wheel_=0;
        renderRoom(true);
    });
    for (size_t i=0;i<lineCount;++i) {
        auto& row=roomLines_.emplace_back();
        row.button.Style(desk::style(L"Quiet"));
        row.button.HorizontalAlignment(HorizontalAlignment::Stretch);
        row.button.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        row.button.CornerRadius({12,12,12,12});
        row.button.Padding({12,2,12,2});
        row.text.MaxLines(2);
        row.text.TextWrapping(TextWrapping::Wrap);
        row.text.TextTrimming(TextTrimming::CharacterEllipsis);
        row.button.Content(row.text);
        row.button.Click([weak=get_weak(),i](auto&&,auto&&) { if (auto self=weak.get()) self->hearLine(i); });
        RoomLines().Children().Append(row.button);
    }
}

void MainWindow::toggleRoom() {
    if (busy_ || compact_ || AlbumView().Visibility()!=Visibility::Visible) return;
    if (room_) { exitRoom(roomEditor_); return; }
    if (!playable()) return;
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
    renderRoom(true);
}

void MainWindow::hideRoom() {
    room_=roomRequested_=roomEditor_=false;
    roomManual_=-1;
    wheel_=0;
    RoomBody().Visibility(Visibility::Collapsed);
    RoomField().Visibility(Visibility::Collapsed);
    RoomCover().Source(nullptr);
    RoomImage().Source(nullptr);
    RoomTitle().Text(L"");
    RoomCredits().Text(L"");
    ToolTipService::SetToolTip(RoomTitle(),nullptr);
    ToolTipService::SetToolTip(RoomCredits(),nullptr);
    for (auto& row : roomLines_) {
        row.time=-1;
        row.text.Text(L"");
        ToolTipService::SetToolTip(row.button,nullptr);
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(row.button,L"");
    }
    FocusTitle().Text(L"专注收听");
    desk::tip(FocusButton(),L"专注收听 (Ctrl+I)");
    AlbumBody().Visibility(Visibility::Visible);
    showTimerOptions(timerOptions_);
}

void MainWindow::exitRoom(bool editor) {
    if (!room_) return;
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
    }
}

void MainWindow::hearLine(size_t row) {
    if (busy_ || loadingCues_ || !room_ || !playable() || row>=roomLines_.size()) return;
    const auto start=roomLines_[row].time;
    if (start<0) return;
    roomManual_=-1;
    if (roomReading_) {
        if (captions_ && !captions_->preview && follows_ && activePlayer()) audio(Action::Control,6,start);
    } else audio(Action::Chapter,0,start);
}

void MainWindow::followRoom() {
    roomManual_=-1;
    wheel_=0;
    renderRoom(true);
}

void MainWindow::sizeRoom() {
    if (!room_) return;
    const double w=RoomBody().ActualWidth(),h=RoomBody().ActualHeight();
    if (w<1 || h<1) return;
    const bool tight=w<815 || h<401;
    const auto cover=std::round((std::clamp)((std::min)(h-103,w*0.357),80.0,455.0));
    RoomBook().Width((std::max)(cover*0.8, w*0.284));
    RoomFrame().Height(cover);
    RoomFrame().Width(std::round(cover*0.8));
    RoomTitle().FontSize(tight?20:24);
    const int n=(std::clamp)(roomCount_,1,lineCount);
    const auto stride=(std::clamp)(((std::min)(552.0,h)-82)/n,32.0,tight ? 77.0 : 96.0);
    for (auto const& row : roomLines_) {
        row.button.Height(stride-2);
        const bool active=row.text.FontWeight().Weight>600;
        auto preferred=readingSize(active ? (tight?23:29) : (tight?17:21));
        row.text.FontSize((std::min)(preferred,(std::max)(14.0,(stride-7)/2.65)));
    }
}

// Only bind the five visible lines. No new page or media request is made by
// browsing, returning to the playhead or changing the text/chapter source.
void MainWindow::renderRoom(bool force) {
    if (!room_) return;
    const bool playing=follows_ && activePlayer();
    RoomEdit().IsEnabled(playing);
    if (playing && !roomRequested_ && !album_.key.empty() && !busy_) {
        roomRequested_=true;
        loadCaptions(0,-1);
    }
    const bool hasText=playing && captions_ && !captions_->preview && !captions_->lines.empty();
    const bool text=hasText && roomText_;
    const int count=static_cast<int>(text ? captions_->lines.size() : album_.chapters.size());
    auto start=[&](int i){return text?captions_->lines[i].start:album_.chapters[i].offset;};
    auto end=[&](int i){return text?captions_->lines[i].end:album_.chapters[i].end;};
    const auto at=playing ? (std::min)(audio_.position,transportEnd()-1) : int64_t{0};
    int low=0,high=count;
    while (low<high) {
        const auto i=low+(high-low)/2;
        if (start(i)<=at) low=i+1;
        else high=i;
    }
    const int anchor=(std::max)(0,low-1);
    const int current=low==0 || at>=end(anchor) ? -1 : anchor;
    if (!force && count==roomCount_ && current==roomCurrent_ && anchor==roomAnchor_ && text==roomReading_) return;
    if (count!=roomCount_ || text!=roomReading_) roomManual_=-1;
    roomCurrent_=current;
    roomAnchor_=anchor;
    roomCount_=count;
    roomReading_=text;
    const int focus=roomManual_>=0 ? roomManual_ : anchor;
    const int first=(std::max)(0,(std::min)(focus-2,count-lineCount));
    const std::wstring title=text?L"字幕跟读":L"章节";
    RoomLabel().Text(count ? hstring(title+L"   "+std::to_wstring(focus+1)+L" / "+std::to_wstring(count)) : hstring(L"专注收听"));
    RoomSource().Content(box_value(hstring(text?L"看章节":L"看字幕")));
    RoomSource().Visibility(hasText?Visibility::Visible:Visibility::Collapsed);
    RoomEditLabel().Text(hasText || (captions_ && captions_->preview)?L"管理字幕":L"导入字幕");
    RoomLocate().Visibility(roomManual_>=0?Visibility::Visible:Visibility::Collapsed);
    for (int i=0; i<lineCount; ++i) {
        auto& row=roomLines_[i];
        int index=first+i;
        row.time=-1;
        bool visible=index<(std::max)(1,count);
        row.button.Visibility(visible?Visibility::Visible:Visibility::Collapsed);
        if (!visible) continue;
        const bool selected=index==current || !count;
        auto titleText=!count ? AlbumTitle().Text() : winrt::to_hstring(text?captions_->lines[index].text:album_.chapters[index].name);
        if (count) row.time=start(index);
        row.text.Text(titleText);
        row.text.FontWeight({static_cast<uint16_t>(selected ? 700 : 500)});
        row.text.Foreground(desk::color(selected?0x97EBD7:0xFFFFFF,selected?255:std::abs(index-focus)<=1?187:144));
        row.button.IsTabStop(count!=0);
        row.button.IsHitTestVisible(count!=0);
        desk::tip(row.button,count?positionLabel(row.time)+L" · "+titleText:titleText);
    }
    sizeRoom();
}
}
