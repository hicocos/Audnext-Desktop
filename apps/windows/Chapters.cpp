#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
std::wstring chapterTime(int64_t at) {
    auto s = at/1000;
    wchar_t text[40]{};
    if (s >= 3600) swprintf_s(text,L"%02lld:%02lld:%02lld",s/3600,s/60%60,s%60);
    else swprintf_s(text,L"%02lld:%02lld",s/60,s%60);
    return text;
}

std::wstring jumpClock(int64_t at) {
    auto label=chapterTime(at);
    if (at%1000) {
        wchar_t fraction[8]{};
        swprintf_s(fraction,L".%03lld",at%1000);
        label+=fraction;
    }
    return label;
}
}

int32_t MainWindow::chosenChapter() {
    auto selected = Chapters().SelectedIndex();
    if (selected < 0) return -1;
    auto index = chapterPage_ * chapterGroupSize + static_cast<size_t>(selected);
    return index < chapterMatches_.size() ? chapterMatches_[index] : -1;
}

void MainWindow::refreshChapterAction() {
    const bool ok = playable() && chosenChapter() >= 0;
    PlayChapter().IsEnabled(ok);
    ChapterActions().IsEnabled(ok && !album_.key.empty());
}

// The selected offset is always absolute. Only the editor and slider
// use time relative to the chosen chapter. Changing scope never seeks.
void MainWindow::openJumpAt(Button const& anchor,int32_t chapter) {
    if (busy_ || !playable() || chapter<0 || static_cast<size_t>(chapter)>=album_.chapters.size() ||
        JumpOptions().IsOpen() || !anchor.IsLoaded()) return;
    jumpChapter_=chapter;
    JumpOptions().ShowAt(anchor);
}

int32_t MainWindow::jumpChapterAt(int64_t at) const {
    const auto& chapters=album_.chapters;
    const auto next=std::upper_bound(chapters.begin(),chapters.end(),at,
        [](int64_t position,Chapter const& c){return position<c.offset;});
    if (next==chapters.begin()) return -1;
    const auto& c=*(next-1);
    return c.offset>=0 && at<c.end && c.end<=album_.duration ? static_cast<int32_t>(next-chapters.begin())-1:-1;
}

void MainWindow::adjacentJump(int step) {
    auto& j=locator_;
    if (!j.showing || j.changing || j.key!=album_.key || j.index<0 || busy_) return;
    const auto index=j.index+step;
    if (index<0 || static_cast<size_t>(index)>=album_.chapters.size()) return;
    const auto& next=album_.chapters[index];
    if (next.offset<0 || next.end<=next.offset || next.end>album_.duration) return;
    j.index=index;
    j.at=next.offset;
    setJumpMode(j.mode==1);
    if (glassMoves()) {
        auto title=JumpTitle();
        title.TranslationTransition(nullptr);
        title.Translation({12.f*step,0,0});
        Vector3Transition slide;
        slide.Duration(std::chrono::milliseconds(225));
        title.TranslationTransition(slide);
        title.Translation({0,0,0});
    }
}

void MainWindow::setJumpMode(bool local) {
    auto& j=locator_;
    if (!j.showing || j.key!=album_.key || album_.duration<=0) return;
    const bool valid=j.index>=0 && static_cast<size_t>(j.index)<album_.chapters.size() &&
        album_.chapters[j.index].offset>=0 && album_.chapters[j.index].end>album_.chapters[j.index].offset &&
        album_.chapters[j.index].end<=album_.duration;
    local=local && valid;
    j.changing=true;
    JumpModes().Visibility(valid ? Visibility::Visible:Visibility::Collapsed);
    JumpBook().IsChecked(!local);
    JumpChapter().IsChecked(local);
    const int previous=j.mode;
    j.mode=local ? 1:0;
    movePreset(JumpModeRing(),2,previous,j.mode);
    j.start=local ? album_.chapters[j.index].offset:0;
    j.length=local ? album_.chapters[j.index].end-j.start:album_.duration;
    JumpLength().Text(L" / "+jumpClock(j.length));
    JumpSlider().Maximum(static_cast<double>(std::max(int64_t{1},j.length-1)));
    JumpSlider().IsEnabled(j.length>1);
    JumpSlider().SmallChange(j.length<60000 ? 100.:1000.);
    JumpSlider().LargeChange(std::max(1.,j.length/10.));
    Automation::AutomationProperties::SetName(JumpSlider(),local ? L"章内收听位置":L"全书收听位置");
    Automation::AutomationProperties::SetName(JumpTarget(),local ? L"章内时间":L"全书时间");
    j.changing=false;
    const auto time=j.at-j.start;
    previewJump(time>=0 && time<j.length ? time:0);
}

void MainWindow::previewJump(int64_t time,bool typing) {
    auto& j=locator_;
    if (j.changing || !j.showing || j.key!=album_.key) return;
    j.changing=true;
    const bool valid=time>=0 && time<j.length;
    ApplyJump().IsEnabled(valid);
    if (valid) {
        j.at=j.start+time;
        if (!typing) JumpTarget().Text(jumpClock(time));
        if (JumpSlider().Value()!=static_cast<double>(time)) JumpSlider().Value(static_cast<double>(time));
        // Bind the next scope switch to the displayed chapter, even when
        // the book-wide thumb has moved far from the original selection.
        if (j.mode==0) j.index=jumpChapterAt(j.at);
        const auto index=j.index;
        const bool chapter=index>=0 && static_cast<size_t>(index)<album_.chapters.size();
        JumpModes().Visibility(chapter ? Visibility::Visible:Visibility::Collapsed);
        JumpChapters().Visibility(chapter && album_.chapters.size()>1 ? Visibility::Visible:Visibility::Collapsed);
        JumpPrevious().IsEnabled(chapter && index>0);
        JumpNext().IsEnabled(chapter && static_cast<size_t>(index+1)<album_.chapters.size());
        if (chapter) {
            auto const& c=album_.chapters[index];
            JumpTitle().Text(hstring(L"第 "+std::to_wstring(index+1)+L" 章  ·  ")+winrt::to_hstring(c.name));
            const auto clock=j.mode==1 ? L"全书位置  "+jumpClock(j.at):L"章内位置  "+jumpClock(j.at-c.offset);
            JumpHint().Text(clock+L"  ·  距章末  "+jumpClock(c.end-j.at));
        } else {
            JumpTitle().Text(AlbumTitle().Text());
            JumpHint().Text(L"可输入秒数、分:秒或时:分:秒，精确到毫秒");
        }
        ToolTipService::SetToolTip(JumpTitle(),box_value(JumpTitle().Text()));
        JumpHint().ClearValue(TextBlock::ForegroundProperty());
        JumpHint().Opacity(0.8);
    } else {
        JumpHint().Text(L"请输入 0 至 "+jumpClock(j.length)+L" 之间的时间，不含终点。");
        JumpHint().Foreground(desk::color(JumpContent().ActualTheme()==ElementTheme::Dark ? 0xFFB4A6:0x982635));
        JumpHint().Opacity(1);
    }
    ToolTipService::SetToolTip(JumpHint(),box_value(JumpHint().Text()));
    int selected=-1;
    int i=0;
    for (auto const& key:{JumpStart(),JumpQuarter(),JumpHalf(),JumpThreeQuarters()}) {
        const bool on=valid && selected<0 && j.length*i/4==time;
        key.IsChecked(on);
        if (on) selected=i;
        ++i;
    }
    if (j.preset!=selected) movePreset(JumpPointRing(),4,j.preset,selected);
    j.preset=selected;
    j.changing=false;
}

void MainWindow::jumpToTime() {
    if (busy_ || composing_ || !playable() || !locator_.showing || locator_.key!=album_.key ||
        AlbumView().Visibility()!=Visibility::Visible || room_!=locator_.room || (!room_ && readingNotes_)) return;
    const auto value=aud_parse_timestamp(winrt::to_string(JumpTarget().Text()).c_str());
    if (value<0 || value>=locator_.length) {
        previewJump(value,true);
        JumpTarget().SelectAll();
        return;
    }
    const auto at=locator_.start+value;
    const bool local=locator_.mode==1;
    JumpOptions().Hide();
    if (room_) followRoom();
    else if (!local) {
        if (!followChapter_) findChapters(true);
        highlighted_=-1;
    } else followChapter_=ChapterQuery().Text().empty();
    jump(at);
}

void MainWindow::setupChapters() {
    watchSearch(ChapterQuery(),[this] {
        if (!arrangingChapters_) findChapters();
    });
    ChapterQuery().KeyDown([this](auto&&,auto&& args) {
        if (composing_) return;
        if (args.Key() == Windows::System::VirtualKey::Enter && Chapters().Items().Size()) {
            args.Handled(true);
            Chapters().SelectedIndex(0);
            Chapters().Focus(FocusState::Keyboard);
        } else if (args.Key() == Windows::System::VirtualKey::Escape) {
            args.Handled(true);
            ChapterQuery().Text(L"");
        }
    });
    ChapterReverse().Click([this](auto&&,auto&&){ findChapters(); });
    ChapterGroup().SelectionChanged([this](auto&&,auto&&) {
        auto group = ChapterGroup().SelectedIndex();
        if (arrangingChapters_ || group<0) return;
        followChapter_ = false;
        renderChapters(static_cast<size_t>(group));
    });
    LocateChapter().Click([this](auto&&,auto&&){ showChapter(highlighted_,true); });
    Chapters().SelectionChanged([this](auto&&,auto&&){ refreshChapterAction(); });
    auto play = [this] {
        auto index = chosenChapter();
        if (index >= 0 && playable()) {
            followChapter_ = ChapterQuery().Text().empty();
            audio(Action::Chapter,0,album_.chapters[index].offset);
        }
    };
    PlayChapter().Click([play](auto&&,auto&&){ play(); });
    Chapters().DoubleTapped([play](auto&&,auto&&){ play(); });
    Chapters().KeyDown([play](auto&&,auto&& args){
        if (args.Key() == Windows::System::VirtualKey::Enter) { args.Handled(true); play(); }
    });
    ChapterActions().Click([this](auto&&,auto&&) {
        auto index = chosenChapter();
        if (index>=0) requestPanel("chapter.tools",album_.key,{},album_.chapters[index].offset);
    });
    JumpOptions().Opening([this](auto&&,auto&&){
        const bool local=room_ ? roomManual_>=0:jumpChapter_>=0;
        locator_={};
        locator_.room=room_;
        locator_.key=album_.key;
        locator_.index=room_ ? -1:local ? jumpChapter_:chosenChapter();
        jumpChapter_=-1;
        locator_.at=follows_ ? std::clamp(audio_.position,int64_t{0},std::max(int64_t{0},album_.duration-1)):0;
        if (room_ && local && roomManual_<roomCount_) {
            if (roomReading_ && captions_ && static_cast<size_t>(roomManual_)<captions_->lines.size())
                locator_.at=captions_->lines[roomManual_].start;
            else if (!roomReading_ && static_cast<size_t>(roomManual_)<album_.chapters.size())
                locator_.at=album_.chapters[roomManual_].offset;
        }
        if (locator_.index<0) locator_.index=jumpChapterAt(locator_.at);
        JumpContent().RequestedTheme(room_ ? ElementTheme::Dark : AlbumView().RequestedTheme());
        for (auto const& key:{JumpBook(),JumpChapter(),JumpStart(),JumpQuarter(),JumpHalf(),JumpThreeQuarters()})
            key.Style(desk::style(glassLayout() ? L"GlassPreset":L"ShelfChoice"));
        locator_.showing=true;
        setJumpMode(local);
    });
    JumpOptions().Opened([this](auto&&,auto&&){
        JumpTarget().Focus(FocusState::Programmatic);
        JumpTarget().SelectAll();
    });
    JumpOptions().Closed([this](auto&&,auto&&){
        locator_={};
        JumpTarget().Text(L"");
        JumpTitle().Text(L"");
        JumpLength().Text(L"");
        JumpHint().Text(L"");
        ToolTipService::SetToolTip(JumpTitle(),nullptr);
        ToolTipService::SetToolTip(JumpHint(),nullptr);
        movePreset(JumpPointRing(),4,-1,-1);
        movePreset(JumpModeRing(),2,-1,-1);
    });
    JumpPrevious().Click([this](auto&&,auto&&){ adjacentJump(-1); });
    JumpNext().Click([this](auto&&,auto&&){ adjacentJump(1); });
    JumpBook().Click([this](auto&&,auto&&){ setJumpMode(false); });
    JumpChapter().Click([this](auto&&,auto&&){ setJumpMode(true); });
    int position=0;
    for (auto const& key:{JumpStart(),JumpQuarter(),JumpHalf(),JumpThreeQuarters()}) {
        key.Click([this,position](auto&&,auto&&){ previewJump(locator_.length*position/4); });
        ++position;
    }
    JumpTarget().TextChanged([this](auto&&,auto&&) {
        if (locator_.showing && !locator_.changing && !composing_)
            previewJump(aud_parse_timestamp(winrt::to_string(JumpTarget().Text()).c_str()),true);
    });
    JumpSlider().ValueChanged([this](auto&&,auto&&) {
        if (locator_.showing && !locator_.changing) previewJump(static_cast<int64_t>(JumpSlider().Value()));
    });
    ApplyJump().Click([this](auto&&,auto&&){ jumpToTime(); });
    CancelJump().Click([this](auto&&,auto&&){ JumpOptions().Hide(); });
    JumpTarget().KeyDown([this](auto&&,auto&& args) {
        if (!composing_ && args.Key()==Windows::System::VirtualKey::Enter) { args.Handled(true); jumpToTime(); }
    });
}

void MainWindow::findChapters(bool reset) {
    arrangingChapters_ = true;
    if (reset) {
        ChapterQuery().Text(L"");
        ChapterReverse().IsChecked(false);
    }
    auto query = winrt::to_string(ChapterQuery().Text());
    followChapter_ = query.empty();
    chapterMatches_.clear();
    for (size_t i=0;i<album_.chapters.size();++i) {
        if (query.empty() || aud_chapter_matches(static_cast<uint32_t>(i+1),album_.chapters[i].name.c_str(),query.c_str()))
            chapterMatches_.push_back(static_cast<int32_t>(i));
    }
    if (ChapterReverse().IsChecked().Value()) std::reverse(chapterMatches_.begin(),chapterMatches_.end());
    auto total = chapterMatches_.size();
    auto groups = ChapterGroup().Items();
    groups.Clear();
    ChapterGroup().Visibility(total>chapterGroupSize ? Visibility::Visible : Visibility::Collapsed);
    if (total>chapterGroupSize) {
        for (size_t i=0; i<total; i+=chapterGroupSize) {
            auto end = (std::min)(i+chapterGroupSize,total) - 1;
            auto title = std::to_wstring(chapterMatches_[i]+1) + L" – " + std::to_wstring(chapterMatches_[end]+1);
            groups.Append(box_value(hstring(title)));
        }
    }
    NoChapter().Visibility(total == 0 ? Visibility::Visible : Visibility::Collapsed);
    NoChapter().Text(query.empty() ? L"这本书没有分章，可直接播放" : L"没有匹配的章节，试试章名或序号");
    std::wstring label=total ? (query.empty() ? L"共 " : L"匹配 ") + std::to_wstring(total) + L" 章" :
        query.empty() ? L"未分章":L"没有匹配章节";
    if (query.empty() && album_.duration>0) label+=L"  ·  "+chapterTime(album_.duration);
    ChapterHeading().Text(label);
    ToolTipService::SetToolTip(ChapterHeading(),box_value(hstring(label)));
    auto select = followChapter_ ? highlighted_ : -1;
    auto position = std::find(chapterMatches_.begin(),chapterMatches_.end(),select);
    auto group = position == chapterMatches_.end() ? size_t{0} :
        static_cast<size_t>(position-chapterMatches_.begin()) / chapterGroupSize;
    renderChapters(group,select);
}

// Only materialize one group of native rows, even for books with thousands
// of chapters. Selection and playback always refer to original book indices.
void MainWindow::renderChapters(size_t group, int32_t select) {
    arrangingChapters_=true;
    chapterPage_=group;
    if (ChapterGroup().Items().Size()>group) ChapterGroup().SelectedIndex(static_cast<int32_t>(group));
    chapterLabels_.clear();
    auto rows=winrt::single_threaded_observable_vector<Windows::Foundation::IInspectable>();
    int selected = -1;
    size_t start = group*chapterGroupSize;
    for (size_t i=start; i<(std::min)(start+chapterGroupSize,chapterMatches_.size());++i) {
        auto original = chapterMatches_[i];
        auto const& chapter=album_.chapters[original];
        if (original==select) selected=static_cast<int>(i-start);
        Grid line;
        const size_t visible = i-start;
        line.ColumnSpacing(10);
        line.MinHeight(52);
        ColumnDefinition number, nameColumn, timeColumn, options;
        number.Width({44,GridUnitType::Pixel});
        timeColumn.Width({1,GridUnitType::Auto});
        options.Width({36,GridUnitType::Pixel});
        line.ColumnDefinitions().Append(number);
        line.ColumnDefinitions().Append(nameColumn);
        line.ColumnDefinitions().Append(timeColumn);
        line.ColumnDefinitions().Append(options);
        Button go, extra;
        auto title = winrt::to_hstring(chapter.name);
        go.Style(desk::style(L"IconAction"));
        go.Width(42);
        go.FontSize(13);
        go.IsEnabled(playable());
        go.IsTabStop(false);
        desk::tip(go,L"从章首播放 · " + title);
        extra.Style(desk::style(L"IconAction"));
        extra.Content(desk::icon(L"more-horizontal",17));
        extra.Visibility(playable() && !album_.key.empty() ? Visibility::Visible : Visibility::Collapsed);
        desk::tip(extra,L"章节操作 · " + title);
        auto invoke = [weak=get_weak(),visible,original,source=winrt::make_weak(go)](bool tools) {
            if (auto self=weak.get(); self && visible<self->chapterLabels_.size() &&
                self->chapterLabels_[visible].number==source.get()) self->invokeChapter(visible,original,tools);
        };
        go.Click([invoke](auto&&,auto&&) { invoke(false); });
        extra.Click([invoke](auto&&,auto&&) { invoke(true); });
        auto consume = [](auto&&,auto&& args){ args.Handled(true); };
        go.DoubleTapped(consume);
        extra.DoubleTapped(consume);
        line.Background(desk::color(0,0));
        line.PointerEntered([weak=get_weak(),visible](auto&&,auto&&){
            if (auto self=weak.get()) self->chapterHover(visible,true);
        });
        line.PointerExited([weak=get_weak(),visible](auto&&,auto&&){
            if (auto self=weak.get()) self->chapterHover(visible,false);
        });
        TextBlock name,clockText;
        Button time;
        auto clockIcon=desk::icon(L"clock",13);
        name.FontSize(readingSize(15));
        name.Text(title);
        name.TextTrimming(TextTrimming::CharacterEllipsis);
        ProgressBar meter;
        meter.Maximum(static_cast<double>((std::max)(int64_t{1},chapter.end-chapter.offset)));
        meter.Height(3);
        meter.Margin({0,4,0,0});
        chapterLabels_.push_back({original,go,name,meter,time,clockIcon});
        markChapter(original,sounding_==original);
        StackPanel label;
        label.VerticalAlignment(VerticalAlignment::Center);
        label.Children().Append(name);
        label.Children().Append(meter);
        const auto length=chapter.end-chapter.offset;
        StackPanel clock;
        clock.Orientation(Orientation::Horizontal);
        clock.Spacing(4);
        clockIcon.Visibility(Visibility::Collapsed);
        clockText.Text(chapterTime(length));
        clockText.FontSize(readingSize(12));
        clock.Children().Append(clockIcon);
        clock.Children().Append(clockText);
        time.Content(clock);
        time.Width(std::clamp(readingSize(length<3600000 ? 80.:97.),70.,132.));
        time.Height(30);
        time.CornerRadius({15,15,15,15});
        time.Padding({5,0,5,0});
        time.Style(desk::style(L"Quiet"));
        time.VerticalAlignment(VerticalAlignment::Center);
        time.IsEnabled(playable() && length>0);
        desk::tip(time,hstring(L"章内定位  ·  起点 "+jumpClock(chapter.offset)+L"  ·  时长 "+jumpClock(length)));
        time.DoubleTapped(consume);
        time.Click([weak=get_weak(),visible,original,source=winrt::make_weak(time)](auto&&,auto&&) {
            if (auto self=weak.get();self && visible<self->chapterLabels_.size() &&
                self->chapterLabels_[visible].clock==source.get()) {
                self->Chapters().SelectedIndex(static_cast<int32_t>(visible));
                self->openJumpAt(self->chapterLabels_[visible].clock,original);
            }
        });
        Grid::SetColumn(label,1);
        Grid::SetColumn(time,2);
        Grid::SetColumn(extra,3);
        line.Children().Append(go);
        line.Children().Append(label);
        line.Children().Append(time);
        line.Children().Append(extra);
        ListViewItem row;
        row.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        row.Content(line);
        ToolTipService::SetToolTip(row,box_value(winrt::to_hstring(chapter.name)+L"   ·   时长 "+hstring(chapterTime(chapter.end-chapter.offset))));
        rows.Append(row);
    }
    Chapters().ItemsSource(rows);
    Chapters().SelectedIndex(selected);
    if (rows.Size()) Chapters().ScrollIntoView(rows.GetAt(selected<0 ? 0 : selected));
    arrangingChapters_=false;
    refreshChapterAction();
}

void MainWindow::showChapter(int32_t original, bool force) {
    if (original < 0) return;
    if (force) {
        followChapter_ = true;
        if (!ChapterQuery().Text().empty()) {
            ChapterQuery().Text(L"");
            return;
        }
    }
    auto it=std::find(chapterMatches_.begin(),chapterMatches_.end(),original);
    if (it==chapterMatches_.end()) return;
    auto row=static_cast<size_t>(it-chapterMatches_.begin());
    auto group=row/chapterGroupSize;
    if (group!=chapterPage_) {
        renderChapters(group,original);
        return;
    }
    int32_t selected=static_cast<int32_t>(row%chapterGroupSize);
    Chapters().SelectedIndex(selected);
    Chapters().ScrollIntoView(Chapters().Items().GetAt(selected));
}

void MainWindow::invokeChapter(size_t row, int32_t index, bool tools) {
    if (busy_ || !playable() || AlbumView().Visibility()!=Visibility::Visible || row>=chapterLabels_.size() ||
        chapterLabels_[row].index != index || index < 0 || static_cast<size_t>(index)>=album_.chapters.size()) return;
    Chapters().SelectedIndex(static_cast<int32_t>(row));
    if (tools) requestPanel("chapter.tools",album_.key,{},album_.chapters[index].offset);
    else {
        followChapter_=ChapterQuery().Text().empty();
        audio(Action::Chapter,0,album_.chapters[index].offset);
    }
}

void MainWindow::chapterHover(size_t index, bool inside) {
    if (index>=chapterLabels_.size()) return;
    auto& row=chapterLabels_[index];
    row.hover=inside;
    const bool reveal=inside && playable() && row.clock.IsEnabled();
    row.clock.Style(desk::style(reveal ? (usesGlass() ? L"GlassChoice":L"SoftAction"):L"Quiet"));
    row.clockIcon.Visibility(reveal ? Visibility::Visible:Visibility::Collapsed);
    markChapter(row.index, row.index==sounding_);
}

void MainWindow::markChapter(int32_t original, bool playing) {
    if (original<0) return;
    for (auto const& row : chapterLabels_) {
        if (row.index!=original) continue;
        const auto hover=row.hover && playable();
        if (playing || hover) {
            auto glyph=desk::icon(hover ? L"play-fill" : L"audio-lines",17);
            glyph.Foreground(desk::color(0x16AC92));
            row.number.Content(glyph);
        } else row.number.Content(box_value(hstring(std::to_wstring(original+1))));
        row.title.FontWeight({static_cast<uint16_t>(playing ? 600 : 400)});
        row.progress.Visibility(playing ? Visibility::Visible : Visibility::Collapsed);
        break;
    }
}
}
