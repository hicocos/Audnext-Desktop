#include "pch.h"
#include "MainWindow.xaml.h"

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

void MainWindow::jumpToTime() {
    auto value = aud_parse_timestamp(winrt::to_string(JumpTarget().Text()).c_str());
    if (value < 0 || value >= album_.duration) {
        JumpHint().Text(L"请输入 0 至 " + chapterTime(album_.duration) + L" 之间的时间，不含终点。");
        return;
    }
    JumpOptions().Hide();
    if (!followChapter_) findChapters(true);
    highlighted_ = -1;
    jump(value);
}

void MainWindow::setupChapters() {
    ChapterQuery().TextChanging([this](auto&&,auto&&) {
        if (!arrangingChapters_) findChapters();
    });
    ChapterQuery().KeyDown([this](auto&&,auto&& args) {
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
        JumpTarget().Text(chapterTime(follows_ ? audio_.position : 0));
        JumpHint().Text(L"输入秒数、分:秒或时:分:秒，可精确到毫秒。全长 " + chapterTime(album_.duration));
        JumpTarget().SelectAll();
    });
    ApplyJump().Click([this](auto&&,auto&&){jumpToTime();});
    JumpTarget().KeyDown([this](auto&&,auto&& args) {
        if (args.Key() == Windows::System::VirtualKey::Enter) { args.Handled(true); jumpToTime(); }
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
    if (total == 0) ChapterHeading().Text(query.empty() ? L"暂无章节" : L"没有匹配章节");
    else ChapterHeading().Text((query.empty() ? L"目录  ·  " : L"匹配  ·  ") + std::to_wstring(total) + L" 章");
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
        ColumnDefinition nameColumn, timeColumn;
        timeColumn.Width({1,GridUnitType::Auto});
        line.ColumnDefinitions().Append(nameColumn);
        line.ColumnDefinitions().Append(timeColumn);
        TextBlock name,time;
        auto prefix = sounding_ == original ? std::wstring(L"▶  ") : std::to_wstring(original+1)+L"   ";
        name.FontSize(readingSize(15));
        name.Text(hstring(prefix)+winrt::to_hstring(chapter.name));
        name.TextTrimming(TextTrimming::CharacterEllipsis);
        chapterLabels_.push_back(name);
        time.Text(chapterTime(chapter.offset)+L"   ·   "+chapterTime(chapter.end-chapter.offset));
        time.Opacity(0.72);
        time.FontSize(readingSize(13));
        time.Margin({12,0,0,0});
        Grid::SetColumn(time,1);
        line.Children().Append(name);
        line.Children().Append(time);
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

void MainWindow::markChapter(int32_t original, bool playing) {
    if (original<0) return;
    for (size_t i=0;i<chapterLabels_.size();++i) {
        if (chapterMatches_[chapterPage_*chapterGroupSize+i]!=original) continue;
        auto prefix=playing ? std::wstring(L"▶  ") : std::to_wstring(original+1)+L"   ";
        chapterLabels_[i].Text(hstring(prefix)+winrt::to_hstring(album_.chapters[original].name));
        break;
    }
}
}
