#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

// Borrow the transport's cover and existing playback updates. A queue
// change invalidates the whole set of actions, including this play key.
void MainWindow::attachPlayingSettings(StackPanel const& body,std::string const& token) {
    auto& panel=nowSettings_;
    panel.token=token;
    Border card;
    card.Style(desk::style(usesGlass() ? L"GlassCard":L"PanelCard"));
    card.Padding({16,15,16,15});
    settingCards_.push_back(card);
    Grid row;
    row.ColumnSpacing(14);
    ColumnDefinition art,copy,tail;
    art.Width({64,GridUnitType::Pixel});
    tail.Width({46,GridUnitType::Pixel});
    row.ColumnDefinitions().Append(art);
    row.ColumnDefinitions().Append(copy);
    row.ColumnDefinitions().Append(tail);
    Border mount;
    mount.CornerRadius({9,9,9,9});
    mount.Background(desk::color(playing_.tint,80));
    mount.Height(80);
    mount.VerticalAlignment(VerticalAlignment::Center);
    panel.artwork=Image();
    panel.artwork.Stretch(Media::Stretch::UniformToFill);
    mount.Child(panel.artwork);
    row.Children().Append(mount);
    StackPanel labels;
    labels.Spacing(4);
    labels.VerticalAlignment(VerticalAlignment::Center);
    panel.title=TextBlock();
    panel.title.FontSize(readingSize(17));
    panel.title.FontWeight({600});
    panel.chapter=TextBlock();
    panel.clock=TextBlock();
    panel.clock.FontSize(12);
    panel.clock.FontFamily(NowTime().FontFamily());
    for (auto key:{panel.title,panel.chapter,panel.clock}) {
        if (key!=panel.title) key.Style(desk::style(L"Note"));
        key.TextTrimming(TextTrimming::CharacterEllipsis);
        labels.Children().Append(key);
    }
    panel.progress=ProgressBar();
    panel.progress.Maximum(1);
    panel.progress.Height(4);
    panel.progress.Margin({0,2,0,0});
    Automation::AutomationProperties::SetName(panel.progress,L"当前播放进度");
    labels.Children().Append(panel.progress);
    Grid::SetColumn(labels,1);
    row.Children().Append(labels);
    panel.play=Button();
    panel.play.Style(desk::style(L"PlayDisc"));
    panel.play.Width(46);
    panel.play.Height(46);
    panel.play.VerticalAlignment(VerticalAlignment::Center);
    Grid face;
    face.Width(46);
    face.Height(46);
    face.IsHitTestVisible(false);
    panel.icon=desk::icon(L"play-fill",21);
    face.Children().Append(panel.icon);
    panel.motion=Image();
    panel.motion.Stretch(Media::Stretch::Fill);
    panel.motion.Visibility(Visibility::Collapsed);
    face.Children().Append(panel.motion);
    panel.play.Content(face);
    panel.play.Click([weak=get_weak(),token](auto&& sender,auto&&) {
        if (auto self=weak.get(); self && !self->busy_ && self->activePlayer() &&
            self->nowSettings_.play==sender && token==std::to_string(self->transportRate_.token))
            self->audio(Action::Control,self->audio_.state==3 ? 2:1);
    });
    Grid::SetColumn(panel.play,2);
    row.Children().Append(panel.play);
    card.Child(row);
    body.Children().Append(card);
    refreshPlayingSettings();
}

void MainWindow::arrangePlayingSettings(ToolGroup& group) {
    auto const& grid=group.grid;
    if (!grid) return;
    // A narrow window and filtered matches follow the single-column
    // navigation used everywhere else in the settings panel.
    auto query=ToolFilter().Text();
    const bool searching=std::wstring_view(query).find_first_not_of(L" \r\n\t")!=std::wstring_view::npos;
    group.pairs=!searching && (grid.ActualWidth()==0 || grid.ActualWidth()>=400);
    const int columns=group.pairs ? 2:1;
    int index=0;
    for (auto const& entry:group.commands) {
        if (entry.button.Visibility()!=Visibility::Visible) continue;
        Grid::SetColumn(entry.button,index%columns);
        Grid::SetColumnSpan(entry.button,group.pairs ? 1:2);
        Grid::SetRow(entry.button,index/columns);
        ++index;
    }
    auto rows=grid.RowDefinitions();
    const auto count=static_cast<uint32_t>((index+columns-1)/columns);
    while (rows.Size()>count) rows.RemoveAtEnd();
    while (rows.Size()<count) {
        RowDefinition line;
        line.Height({1,GridUnitType::Auto});
        rows.Append(line);
    }
    paintLibrary();
}
}
