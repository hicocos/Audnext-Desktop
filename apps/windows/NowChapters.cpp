#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Key = Windows::System::VirtualKey;

namespace {
constexpr size_t directoryPageSize=6;
hstring durationText(int64_t at) {
    const auto seconds=(std::max)(int64_t{0},at)/1000;
    wchar_t value[40]{};
    swprintf_s(value,L"%02lld:%02lld:%02lld",seconds/3600,seconds/60%60,seconds%60);
    return hstring(value);
}
}

void MainWindow::setupDirectory() {
    NowDirectoryButton().Click([this](auto&&,auto&&){ openDirectory(); });
    NowDirectory().Opened([this](auto&&,auto&&){ DirectorySearch().Focus(FocusState::Programmatic); });
    NowDirectory().Closed([this](auto&&,auto&&){ if (!NowDirectory().IsOpen()) clearDirectory(); });
    DirectoryLocate().Click([this](auto&&,auto&&){
        if (DirectorySearch().Text().empty()) filterDirectory();
        else DirectorySearch().Text(L"");
    });
    watchSearch(DirectorySearch(),[this]{ filterDirectory(); });
    DirectorySearch().KeyDown([this](auto&&,auto&& event) {
        if (composing_) return;
        if (event.Key()==Key::Down) {
            event.Handled(true);
            moveDirectoryFocus(static_cast<int>(directoryPage_*directoryPageSize));
        } else if (event.Key()==Key::Enter) {
            event.Handled(true);
            auto pos=directoryPage_*directoryPageSize;
            if (pos<directoryMatches_.size()) chooseDirectoryChapter(directoryMatches_[pos]);
        }
    });
    DirectoryPrevious().Click([this](auto&&,auto&&){
        if (directoryPage_==0) return;
        directoryFollowing_=false;
        --directoryPage_;
        renderDirectory();
    });
    DirectoryNext().Click([this](auto&&,auto&&){
        if ((directoryPage_+1)*directoryPageSize>=directoryMatches_.size()) return;
        directoryFollowing_=false;
        ++directoryPage_;
        renderDirectory();
    });
}

void MainWindow::openDirectory() {
    if (NowDirectory().IsOpen()) { NowDirectory().Hide(); return; }
    if (busy_ || compact_ || !activePlayer() || TransportBar().Visibility()!=Visibility::Visible) return;
    if (queue_.total) { requestPanel("order.current"); return; }
    if (playing_.key.empty() || playing_.chapters.empty()) return;
    directoryKey_=playing_.key;
    DirectoryPanel().RequestedTheme(Root().ActualTheme());
    DirectoryCover().Source(NowCover().Source());
    DirectoryTitle().Text(winrt::to_hstring(playing_.title));
    ToolTipService::SetToolTip(DirectoryTitle(),box_value(DirectoryTitle().Text()));
    DirectoryResults().MinHeight(static_cast<double>((std::min)(playing_.chapters.size(),directoryPageSize)*43-3));
    directoryFollowing_=true;
    updateDirectory(true);
    filterDirectory();
    NowDirectory().ShowAt(NowDirectoryButton());
}

void MainWindow::clearDirectory() {
    if (NowDirectory().IsOpen()) NowDirectory().Hide();
    directoryKey_.clear();
    directoryMatches_.clear();
    directoryChapter_=-1;
    DirectoryCover().Source(nullptr);
    DirectoryTitle().Text(L"");
    ToolTipService::SetToolTip(DirectoryTitle(),nullptr);
    DirectoryStatus().Text(L"");
    DirectoryCount().Text(L"");
    DirectorySearch().Text(L"");
    DirectoryResults().Children().Clear();
}

void MainWindow::updateDirectory(bool visible) {
    const bool show=visible && (queue_.total || !playing_.chapters.empty());
    const auto target=show ? Visibility::Visible : Visibility::Collapsed;
    if (NowDirectoryButton().Visibility()!=target) NowDirectoryButton().Visibility(target);
    if (queueShortcut_!=(queue_.total!=0)) {
        queueShortcut_=queue_.total!=0;
        desk::tip(NowDirectoryButton(),queueShortcut_ ? L"播放队列 (Ctrl+L)" : L"正在收听的目录 (Ctrl+L)");
    }
    if (directoryKey_.empty()) return;
    if (!show || queue_.total || directoryKey_!=playing_.key) { clearDirectory(); return; }
    const auto& chapters=playing_.chapters;
    const auto it=std::upper_bound(chapters.begin(),chapters.end(),audio_.position,
        [](int64_t time,Chapter const& chapter){ return time<chapter.offset; });
    const int current=static_cast<int>(it-chapters.begin())-1;
    if (current==directoryChapter_) return;
    directoryChapter_=current;
    if (directoryFollowing_) directoryPage_=static_cast<size_t>((std::max)(0,current))/directoryPageSize;
    if (NowDirectory().IsOpen()) renderDirectory();
}

void MainWindow::filterDirectory() {
    if (directoryKey_.empty() || playing_.key!=directoryKey_) return;
    const auto query=winrt::to_string(DirectorySearch().Text());
    directoryMatches_.clear();
    for (size_t i=0;i<playing_.chapters.size();++i)
        if (query.empty() || aud_chapter_matches(static_cast<uint32_t>(i+1),playing_.chapters[i].name.c_str(),query.c_str()))
            directoryMatches_.push_back(i);
    directoryFollowing_=query.empty();
    directoryPage_=directoryFollowing_ ? static_cast<size_t>((std::max)(0,directoryChapter_))/directoryPageSize : 0;
    renderDirectory();
}

void MainWindow::moveDirectoryFocus(int index) {
    if (index<0) { DirectorySearch().Focus(FocusState::Keyboard); return; }
    const auto i=static_cast<size_t>(index);
    if (i>=directoryMatches_.size()) return;
    directoryFollowing_=false;
    if (i/directoryPageSize!=directoryPage_) {
        directoryPage_=i/directoryPageSize;
        renderDirectory();
    }
    auto children=DirectoryResults().Children();
    auto row=static_cast<uint32_t>(i%directoryPageSize);
    if (row<children.Size()) children.GetAt(row).as<Button>().Focus(FocusState::Keyboard);
}

void MainWindow::renderDirectory() {
    if (directoryKey_.empty() || directoryKey_!=playing_.key) return;
    DirectoryStatus().Text(L"章节目录   ·   "+std::to_wstring((std::max)(1,directoryChapter_+1))+
        L" / "+std::to_wstring(playing_.chapters.size())+L" 章");
    auto count=directoryMatches_.size();
    auto pages=(count+directoryPageSize-1)/directoryPageSize;
    DirectoryPrevious().IsEnabled(directoryPage_>0);
    DirectoryNext().IsEnabled(directoryPage_+1<pages);
    DirectoryPrevious().Visibility(pages>1 ? Visibility::Visible : Visibility::Collapsed);
    DirectoryNext().Visibility(pages>1 ? Visibility::Visible : Visibility::Collapsed);
    DirectoryEmpty().Visibility(count ? Visibility::Collapsed : Visibility::Visible);
    if (pages>1) DirectoryCount().Text(L"匹配 "+std::to_wstring(count)+L" 章   ·   "+
        std::to_wstring(directoryPage_+1)+L" / "+std::to_wstring(pages)+L" 页");
    else DirectoryCount().Text(audio_.state==3 ? L"选章后保持暂停" : L"点选章节直接定位");
    auto items=DirectoryResults().Children();
    items.Clear();
    const auto first=directoryPage_*directoryPageSize;
    for (auto pos=first;pos<(std::min)(first+directoryPageSize,count);++pos) {
        const auto index=directoryMatches_[pos];
        const auto& chapter=playing_.chapters[index];
        const bool selected=static_cast<int>(index)==directoryChapter_;
        Button row;
        row.Style(desk::style(selected ? L"NavSelected" : L"NavAction"));
        row.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        row.Height(40);
        row.Padding({10,0,10,0});
        Grid line;
        ColumnDefinition mark,body,time;
        mark.Width({35,GridUnitType::Pixel});
        time.Width({1,GridUnitType::Auto});
        line.ColumnDefinitions().Append(mark);
        line.ColumnDefinitions().Append(body);
        line.ColumnDefinitions().Append(time);
        if (selected) {
            auto icon=desk::icon(L"audio-lines",16);
            icon.HorizontalAlignment(HorizontalAlignment::Left);
            line.Children().Append(icon);
        } else {
            TextBlock number;
            number.Style(desk::style(L"Note"));
            number.VerticalAlignment(VerticalAlignment::Center);
            number.Text(std::to_wstring(index+1));
            line.Children().Append(number);
        }
        TextBlock name,duration;
        name.Text(winrt::to_hstring(chapter.name));
        name.VerticalAlignment(VerticalAlignment::Center);
        name.TextTrimming(TextTrimming::CharacterEllipsis);
        duration.Style(desk::style(L"Note"));
        duration.Margin({8,0,0,0});
        duration.VerticalAlignment(VerticalAlignment::Center);
        duration.Text(durationText(chapter.end-chapter.offset));
        Grid::SetColumn(name,1);
        Grid::SetColumn(duration,2);
        line.Children().Append(name);
        line.Children().Append(duration);
        row.Content(line);
        desk::tip(row,name.Text()+L"   ·   时长 "+duration.Text());
        row.Click([weak=get_weak(),index,key=directoryKey_](auto&&,auto&&){
            if (auto self=weak.get(); self && self->directoryKey_==key) self->chooseDirectoryChapter(index);
        });
        row.KeyDown([weak=get_weak(),pos](auto&&,auto&& event){
            if (event.Key()!=Key::Up && event.Key()!=Key::Down) return;
            event.Handled(true);
            if (auto self=weak.get()) self->moveDirectoryFocus(static_cast<int>(pos)+(event.Key()==Key::Up?-1:1));
        });
        items.Append(row);
    }
}

void MainWindow::chooseDirectoryChapter(size_t index) {
    if (busy_ || !activePlayer() || directoryKey_!=playing_.key || queue_.total || index>=playing_.chapters.size()) return;
    Request job;
    job.action=Action::Control;
    job.operation="playing.chapter";
    job.item=directoryKey_;
    job.index=static_cast<uint32_t>(index);
    NowDirectory().Hide();
    clearPreview();
    scrub_.Stop();
    busy_=true;
    enqueue(std::move(job));
}
}
